use crate::process::ProcessInfo;
use crate::util::sanitize_control_chars;
use crate::{column_default, Column};
use std::cmp;
use std::collections::HashMap;

pub struct FileName {
    header: String,
    unit: String,
    fmt_contents: HashMap<i32, String>,
    raw_contents: HashMap<i32, String>,
    width: usize,
}

impl FileName {
    pub fn new(header: Option<String>) -> Self {
        let header = header.unwrap_or_else(|| String::from("FileName"));
        let unit = String::new();
        Self {
            fmt_contents: HashMap::new(),
            raw_contents: HashMap::new(),
            width: 0,
            header,
            unit,
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl Column for FileName {
    fn add(&mut self, proc: &ProcessInfo) {
        let fmt_content = sanitize_control_chars(&proc.curr_proc.stat().comm);
        let raw_content = fmt_content.clone();

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

#[cfg(target_os = "windows")]
impl Column for FileName {
    fn add(&mut self, proc: &ProcessInfo) {
        let fmt_content = sanitize_control_chars(&proc.file_name);
        let raw_content = fmt_content.clone();

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

#[cfg(target_os = "freebsd")]
impl Column for FileName {
    fn add(&mut self, proc: &ProcessInfo) {
        let comm = crate::util::ptr_to_cstr(proc.curr_proc.info.comm.as_ref());
        let comm = if let Ok(comm) = comm {
            comm.to_string_lossy().into_owned()
        } else {
            String::from("")
        };
        let fmt_content = sanitize_control_chars(&comm);
        let raw_content = fmt_content.clone();

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "android"))]
mod tests {
    use super::*;
    use crate::process::ProcessTask;
    use procfs::process::Process;
    use std::time::Duration;

    #[test]
    fn test_file_name_sanitizes_control_chars() {
        let mut stat = Process::myself().unwrap().stat().unwrap();
        stat.comm = "evil\u{1b}[2Jname".to_string();
        let proc = ProcessInfo {
            pid: 4242,
            ppid: 0,
            curr_proc: ProcessTask::Process {
                stat,
                proc: Process::myself().unwrap(),
                owner: Process::myself().unwrap().uid().unwrap(),
            },
            prev_stat: Process::myself().unwrap().stat().unwrap(),
            curr_io: None,
            prev_io: None,
            curr_status: None,
            interval: Duration::new(0, 0),
        };

        let mut file_name = FileName::new(None);
        file_name.add(&proc);
        let content = file_name.fmt_contents.get(&4242).unwrap();
        assert_eq!(content, "evil [2Jname");
    }
}
