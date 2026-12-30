use procfs::ProcError;
use procfs::ProcessCGroup;
use procfs::process::{FDInfo, Io, Process, Stat, StatFlags, Status, TasksIter};
use std::collections::HashMap;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

pub enum ProcessTask {
    Process {
        stat: Stat,
        owner: u32,
        proc: Process,
    },
    Task {
        stat: Stat,
        owner: u32,
    },
}

impl ProcessTask {
    pub fn stat(&self) -> &Stat {
        match self {
            ProcessTask::Process { stat: x, .. } => x,
            ProcessTask::Task { stat: x, .. } => x,
        }
    }

    pub fn cmdline(&self) -> Result<Vec<String>, ProcError> {
        match self {
            ProcessTask::Process { proc: x, .. } => x.cmdline(),
            _ => Err(ProcError::Other("not supported".to_string())),
        }
    }

    pub fn cgroups(&self) -> Result<Vec<ProcessCGroup>, ProcError> {
        match self {
            ProcessTask::Process { proc: x, .. } => x.cgroups().map(|x| x.0),
            _ => Err(ProcError::Other("not supported".to_string())),
        }
    }

    pub fn fd(&self) -> Result<Vec<FDInfo>, ProcError> {
        match self {
            ProcessTask::Process { proc: x, .. } => x.fd()?.collect(),
            _ => Err(ProcError::Other("not supported".to_string())),
        }
    }

    pub fn loginuid(&self) -> Result<u32, ProcError> {
        match self {
            ProcessTask::Process { proc: x, .. } => x.loginuid(),
            _ => Err(ProcError::Other("not supported".to_string())),
        }
    }

    pub fn owner(&self) -> u32 {
        match self {
            ProcessTask::Process { owner: x, .. } => *x,
            ProcessTask::Task { owner: x, .. } => *x,
        }
    }

    pub fn wchan(&self) -> Result<String, ProcError> {
        match self {
            ProcessTask::Process { proc: x, .. } => x.wchan(),
            _ => Err(ProcError::Other("not supported".to_string())),
        }
    }
}

pub struct ProcessInfo {
    pub pid: i32,
    pub ppid: i32,
    pub curr_proc: ProcessTask,
    pub prev_stat: Stat,
    pub curr_io: Option<Io>,
    pub prev_io: Option<Io>,
    pub curr_status: Option<Status>,
    #[cfg(target_os = "linux")]
    pub(crate) rollup: std::sync::OnceLock<Rollup>,
    pub interval: Duration,
}

#[cfg(target_os = "linux")]
impl ProcessInfo {
    pub fn rollup(&self) -> &Rollup {
        self.rollup
            .get_or_init(|| Rollup::read(&self.curr_proc).unwrap_or_default())
    }
}

#[cfg(target_os = "linux")]
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Rollup {
    pub pss: Option<u64>,
    pub swap_pss: Option<u64>,
}

#[cfg(target_os = "linux")]
impl Rollup {
    fn read(task: &ProcessTask) -> Option<Self> {
        use std::io::Read;
        let ProcessTask::Process { proc, .. } = task else {
            return None;
        };
        let mut data = String::new();
        proc.open_relative("smaps_rollup")
            .ok()?
            .read_to_string(&mut data)
            .ok()?;
        Some(Self::parse(&data))
    }

    fn parse(data: &str) -> Self {
        let mut result = Self::default();
        for line in data.lines() {
            let mut fields = line.split_ascii_whitespace();
            let value = match fields.next() {
                Some("Pss:") => &mut result.pss,
                Some("SwapPss:") => &mut result.swap_pss,
                _ => continue,
            };
            if let (Some(n), Some("kB"), None) = (fields.next(), fields.next(), fields.next()) {
                *value = n.parse::<u64>().ok().and_then(|n| n.checked_mul(1024));
            }
        }
        result
    }
}

pub fn collect_proc(
    interval: Duration,
    with_thread: bool,
    show_kthreads: bool,
    procfs_path: &Option<PathBuf>,
) -> Vec<ProcessInfo> {
    let mut base_procs = Vec::new();
    let mut base_tasks = HashMap::new();
    let mut ret = Vec::new();

    let all_proc = if let Some(x) = procfs_path {
        procfs::process::all_processes_with_root(x)
    } else {
        procfs::process::all_processes()
    };

    if let Ok(all_proc) = all_proc {
        for proc in all_proc.flatten() {
            if let Ok(stat) = proc.stat() {
                let io = proc.io().ok();
                let time = Instant::now();
                if with_thread && let Ok(iter) = proc.tasks() {
                    collect_task(iter, &mut base_tasks);
                }
                base_procs.push((proc.pid(), stat, io, time));
            }
        }
    }

    thread::sleep(interval);

    for (pid, prev_stat, prev_io, prev_time) in base_procs {
        let curr_proc = if let Ok(proc) = crate::util::process_new(pid, procfs_path) {
            proc
        } else {
            continue;
        };

        let curr_stat = if let Ok(stat) = curr_proc.stat() {
            stat
        } else {
            continue;
        };

        let curr_owner = if let Ok(owner) = curr_proc.uid() {
            owner
        } else {
            continue;
        };

        let curr_io = curr_proc.io().ok();
        let curr_status = curr_proc.status().ok();
        let curr_time = Instant::now();
        let interval = curr_time - prev_time;
        let ppid = curr_stat.ppid;

        if !show_kthreads
            && curr_stat
                .flags()
                .unwrap_or(StatFlags::empty())
                .contains(StatFlags::PF_KTHREAD)
        {
            continue;
        }

        let mut curr_tasks = HashMap::new();
        if with_thread && let Ok(iter) = curr_proc.tasks() {
            collect_task(iter, &mut curr_tasks);
        }

        let curr_proc = ProcessTask::Process {
            stat: curr_stat,
            owner: curr_owner,
            proc: curr_proc,
        };

        let proc = ProcessInfo {
            pid,
            ppid,
            curr_proc,
            prev_stat,
            curr_io,
            prev_io,
            curr_status,
            #[cfg(target_os = "linux")]
            rollup: Default::default(),
            interval,
        };

        ret.push(proc);

        for (tid, (pid, curr_stat, curr_status, curr_io)) in curr_tasks {
            if let Some((_, prev_stat, _, prev_io)) = base_tasks.remove(&tid) {
                let proc = ProcessInfo {
                    pid: tid,
                    ppid: pid,
                    curr_proc: ProcessTask::Task {
                        stat: curr_stat,
                        owner: curr_owner,
                    },
                    prev_stat,
                    curr_io,
                    prev_io,
                    curr_status,
                    #[cfg(target_os = "linux")]
                    rollup: Default::default(),
                    interval,
                };
                ret.push(proc);
            }
        }
    }

    ret
}

#[allow(clippy::type_complexity)]
fn collect_task(iter: TasksIter, map: &mut HashMap<i32, (i32, Stat, Option<Status>, Option<Io>)>) {
    for task in iter {
        let task = if let Ok(x) = task {
            x
        } else {
            continue;
        };
        if task.tid != task.pid {
            let stat = if let Ok(x) = task.stat() {
                x
            } else {
                continue;
            };
            let status = task.status().ok();
            let io = task.io().ok();
            map.insert(task.tid, (task.pid, stat, status, io));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn pss_rollup_fields_are_independent() {
        let sample = "Rss: 120 kB\nPss:  12 kB\nPss_Anon: 9 kB\nSwap: 4 kB\nSwapPss:\t0 kB\n";
        assert_eq!(
            Rollup::parse(sample),
            Rollup {
                pss: Some(12288),
                swap_pss: Some(0)
            }
        );
        assert_eq!(
            Rollup::parse("SwapPss: 2 kB"),
            Rollup {
                pss: None,
                swap_pss: Some(2048)
            }
        );
        assert_eq!(
            Rollup::parse("Pss: invalid kB\nSwapPss: 18446744073709551615 kB"),
            Rollup::default()
        );
    }
}
