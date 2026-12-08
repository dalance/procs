use crate::process::ProcessInfo;
use crate::util::sanitize_control_chars;
use crate::{column_default, Column};
use std::cmp;
use std::collections::HashMap;

pub struct Command {
    header: String,
    unit: String,
    fmt_contents: HashMap<i32, String>,
    raw_contents: HashMap<i32, String>,
    width: usize,
    abbr_nix_store: bool,
}

impl Command {
    pub fn new(header: Option<String>, abbr_nix_store: bool) -> Self {
        let header = header.unwrap_or_else(|| String::from("Command"));
        let unit = String::new();
        Self {
            fmt_contents: HashMap::new(),
            raw_contents: HashMap::new(),
            width: 0,
            header,
            unit,
            abbr_nix_store,
        }
    }
}

fn abbreviate_nix_store_command(command: &str) -> String {
    let (program, arguments) = match command.split_once(' ') {
        Some((program, arguments)) => (program, Some(arguments)),
        None => (command, None),
    };
    let Some(rest) = program.strip_prefix("/nix/store/") else {
        return command.to_string();
    };
    let Some((hash_and_name, tail)) = rest.split_once('/') else {
        return command.to_string();
    };
    let Some((hash, _name)) = hash_and_name.split_once('-') else {
        return command.to_string();
    };
    if hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return command.to_string();
    }

    match arguments {
        Some(arguments) => format!("{tail} {arguments}"),
        None => tail.to_string(),
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl Column for Command {
    fn add(&mut self, proc: &ProcessInfo) {
        let fmt_content = if let Ok(cmd) = &proc.curr_proc.cmdline() {
            if !cmd.is_empty() {
                let mut cmd = cmd
                    .iter()
                    .cloned()
                    .map(|mut x| {
                        x.push(' ');
                        x
                    })
                    .collect::<String>();
                cmd.pop();
                cmd
            } else {
                format!("[{}]", proc.curr_proc.stat().comm)
            }
        } else {
            proc.curr_proc.stat().comm.clone()
        };
        let raw_content = sanitize_control_chars(&fmt_content);
        let fmt_content = if self.abbr_nix_store {
            abbreviate_nix_store_command(&raw_content)
        } else {
            raw_content.clone()
        };

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

#[cfg(target_os = "macos")]
impl Column for Command {
    fn add(&mut self, proc: &ProcessInfo) {
        let fmt_content = if let Some(path) = &proc.curr_path {
            if !path.cmd.is_empty() {
                let mut cmd = path
                    .cmd
                    .iter()
                    .cloned()
                    .map(|mut x| {
                        x.push(' ');
                        x
                    })
                    .collect::<String>();
                cmd.pop();
                cmd
            } else {
                String::from("")
            }
        } else {
            String::from("")
        };
        let raw_content = sanitize_control_chars(&fmt_content);
        let fmt_content = if self.abbr_nix_store {
            abbreviate_nix_store_command(&raw_content)
        } else {
            raw_content.clone()
        };

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

#[cfg(target_os = "windows")]
impl Column for Command {
    fn add(&mut self, proc: &ProcessInfo) {
        // Show the command line when present, otherwise fall back to the image
        // name (e.g. System, Idle, or protected processes with no command line).
        let fmt_content = proc
            .command
            .as_ref()
            .filter(|c| !c.is_empty())
            .cloned()
            .unwrap_or_else(|| proc.file_name.clone());
        let raw_content = sanitize_control_chars(&fmt_content);
        let fmt_content = if self.abbr_nix_store {
            abbreviate_nix_store_command(&raw_content)
        } else {
            raw_content.clone()
        };

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

#[cfg(target_os = "freebsd")]
impl Column for Command {
    fn add(&mut self, proc: &ProcessInfo) {
        let command = if proc.curr_proc.arg.is_empty() {
            let comm = crate::util::ptr_to_cstr(proc.curr_proc.info.comm.as_ref());
            if let Ok(comm) = comm {
                format!("[{}]", comm.to_string_lossy())
            } else {
                String::from("")
            }
        } else {
            let mut x = String::from("");
            for arg in &proc.curr_proc.arg {
                x.push_str(&arg);
                x.push_str(" ");
            }
            x
        };
        let raw_content = sanitize_control_chars(&command);
        let fmt_content = if self.abbr_nix_store {
            abbreviate_nix_store_command(&raw_content)
        } else {
            raw_content.clone()
        };

        self.fmt_contents.insert(proc.pid, fmt_content);
        self.raw_contents.insert(proc.pid, raw_content);
    }

    column_default!(String, false);
}

#[cfg(test)]
mod tests {
    use super::abbreviate_nix_store_command;

    #[test]
    fn abbreviates_nix_store_paths() {
        assert_eq!(
            abbreviate_nix_store_command(
                "/nix/store/3wb0055984n2whn449hywsl4ag9gcjir-python3-3.11.9/bin/python3.11 -c pass"
            ),
            "bin/python3.11 -c pass"
        );
        assert_eq!(
            abbreviate_nix_store_command(
                "/nix/store/3wb0055984n2whn449hywsl4ag9gcjir-python3-3.11.9/bin/python3.11"
            ),
            "bin/python3.11"
        );
    }

    #[test]
    fn leaves_other_commands_unchanged() {
        assert_eq!(abbreviate_nix_store_command("python3 -c pass"), "python3 -c pass");
        assert_eq!(
            abbreviate_nix_store_command("/nix/store/short-python/bin/python3"),
            "/nix/store/short-python/bin/python3"
        );
        assert_eq!(
            abbreviate_nix_store_command("/usr/bin/python3 -c pass"),
            "/usr/bin/python3 -c pass"
        );
    }
}
