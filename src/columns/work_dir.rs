use crate::process::ProcessInfo;
use crate::util::sanitize_control_chars;
use crate::{column_default, Column};
use std::cmp;
use std::collections::HashMap;
use std::path::PathBuf;

#[cfg(target_os = "windows")]
use windows_sys::Win32::Foundation::HANDLE;

pub struct WorkDir {
    header: String,
    unit: String,
    fmt_contents: HashMap<i32, String>,
    raw_contents: HashMap<i32, String>,
    width: usize,
    #[allow(dead_code)]
    procfs: Option<PathBuf>,
}

impl WorkDir {
    pub fn new(header: Option<String>, procfs: Option<PathBuf>) -> Self {
        let header = header.unwrap_or_else(|| String::from("WorkDir"));
        let unit = String::new();
        Self {
            fmt_contents: HashMap::new(),
            raw_contents: HashMap::new(),
            width: 0,
            header,
            unit,
            procfs,
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl Column for WorkDir {
    fn add(&mut self, proc: &ProcessInfo) {
        let fmt_content = if let Ok(proc) = crate::util::process_new(proc.pid, &self.procfs) {
            if let Ok(path) = proc.cwd() {
                path.to_string_lossy().to_string()
            } else {
                String::from("")
            }
        } else {
            String::from("")
        };
        let fmt_content = sanitize_control_chars(&fmt_content);
        let raw_content = fmt_content.clone();

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

#[cfg(target_os = "windows")]
impl Column for WorkDir {
    fn add(&mut self, proc: &ProcessInfo) {
        let fmt_content = work_dir_of(proc.pid).unwrap_or_default();
        let fmt_content = sanitize_control_chars(&fmt_content);
        let raw_content = fmt_content.clone();

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

/// Reads the current working directory of `pid` from its PEB.
///
/// The PEB address comes from `NtQueryInformationProcess` with
/// `ProcessBasicInformation`; the PEB and the process parameters it points at
/// are then read with `ReadProcessMemory`. Needs
/// `PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ`, so protected
/// processes (e.g. PPL) yield `None`.
#[cfg(target_os = "windows")]
fn work_dir_of(pid: i32) -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, FALSE, HANDLE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };

    // 0 is the idle process and has no PEB; negative pids are not real.
    if pid <= 0 {
        return None;
    }

    // SAFETY: `pid` is only handed to `OpenProcess`, and the handle it returns
    // is closed before this function returns.
    let handle: HANDLE = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            FALSE,
            pid as u32,
        )
    };
    if handle.is_null() {
        return None;
    }

    let dir = read_work_dir(handle);
    unsafe { CloseHandle(handle) };
    dir
}

/// Reads the working directory out of the PEB of `handle`.
#[cfg(target_os = "windows")]
fn read_work_dir(handle: HANDLE) -> Option<String> {
    use windows_sys::Win32::Foundation::UNICODE_STRING;
    use crate::process::{
        process_peb_address, read_process_memory, PEB_PREFIX,
        RTL_USER_PROCESS_PARAMETERS_PREFIX,
    };
    use std::mem::{offset_of, size_of};
    use std::ptr;

    // The PEB address lives in the target's address space.
    let peb = process_peb_address(handle)?;

    // Read the leading PEB fields. `ProcessParameters` sits within the first
    // page, so a single read covers it.
    let mut peb_buf = [0u64; 0x100 / size_of::<u64>()];
    read_process_memory(handle, peb, &mut peb_buf)?;

    // SAFETY: `peb_buf` is 8-byte aligned and `ProcessParameters` is a
    // pointer-sized field at a pointer-aligned offset, so the read is aligned.
    let params_addr = unsafe {
        peb_buf
            .as_ptr()
            .cast::<u8>()
            .add(offset_of!(PEB_PREFIX, ProcessParameters))
            .cast::<usize>()
            .read()
    };
    // A 32-bit address from a 64-bit reader means a WOW64 process, whose
    // process parameters use the 32-bit layout; refuse rather than misparse.
    if params_addr == 0 || (size_of::<usize>() == 8 && params_addr >> 32 == 0) {
        return None;
    }

    // Read the leading process-parameters fields; `CurrentDirectory` sits
    // within the first page.
    let mut params_buf = [0u64; 0x100 / size_of::<u64>()];
    read_process_memory(handle, params_addr, &mut params_buf)?;

    // SAFETY: `params_buf` is 8-byte aligned and `CurrentDirectory` is at an
    // 8-byte-aligned offset, so the `UNICODE_STRING` read is aligned.
    let dos_path: UNICODE_STRING = unsafe {
        ptr::read(
            params_buf
                .as_ptr()
                .cast::<u8>()
                .add(offset_of!(RTL_USER_PROCESS_PARAMETERS_PREFIX, CurrentDirectory))
                .cast::<UNICODE_STRING>(),
        )
    };
    if dos_path.Buffer.is_null() || dos_path.Length == 0 {
        return None;
    }

    let bytes = dos_path.Length as usize;
    if bytes > MAX_WORK_DIR_BYTES {
        return None;
    }

    // The string lives in the target's address space, so it needs its own read.
    let mut chars = vec![0u16; bytes / 2];
    read_process_memory(handle, dos_path.Buffer as usize, &mut chars)?;

    Some(
        String::from_utf16_lossy(&chars)
            .trim_end_matches('\0')
            .to_owned(),
    )
}

/// Guard against a nonsensical `UNICODE_STRING::Length` turning into a huge
/// allocation. Real working directories are capped well below this.
#[cfg(target_os = "windows")]
const MAX_WORK_DIR_BYTES: usize = 64 * 1024;

#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "android"))]
mod tests {
    use super::*;
    use crate::process::ProcessTask;
    use procfs::process::Process;
    use std::time::Duration;

    #[test]
    fn test_work_dir_sanitizes_control_chars() {
        // Fake procfs: <root>/4242/cwd -> a path containing an escape sequence.
        let root = std::env::temp_dir().join(format!("procs-workdir-test-{}", std::process::id()));
        let dir = root.join("4242");
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("/tmp/a\u{1b}b", dir.join("cwd")).unwrap();

        let proc = ProcessInfo {
            pid: 4242,
            ppid: 0,
            curr_proc: ProcessTask::Process {
                stat: Process::myself().unwrap().stat().unwrap(),
                proc: Process::myself().unwrap(),
                owner: Process::myself().unwrap().uid().unwrap(),
            },
            prev_stat: Process::myself().unwrap().stat().unwrap(),
            curr_io: None,
            prev_io: None,
            curr_status: None,
            interval: Duration::new(0, 0),
        };

        let mut work_dir = WorkDir::new(None, Some(root.clone()));
        work_dir.add(&proc);
        let content = work_dir.fmt_contents.get(&4242).unwrap();
        assert_eq!(content, "/tmp/a b");
        std::fs::remove_dir_all(&root).ok();
    }
}
