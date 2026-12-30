#![cfg(target_os = "linux")]

use std::{fs, process::Command};

const SLOT: &str = r#"
[[columns]]
kind = "MultiSlot"
"#;

const CUSTOM: &str = r#"
[[columns]]
kind = "Pid"
[[columns]]
kind = "PSS"
nonnumeric_search = true
[[columns]]
kind = "PSSWP"
numeric_search = true
[[columns]]
kind = "MultiSlot"
"#;

fn run(config: &str, args: &[&str]) -> String {
    let root = std::env::temp_dir().join(format!(
        "procs-pss-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&root).unwrap();
    for (pid, data) in [
        (101, Some("Pss: 10 kB\nSwapPss: 0 kB\n")),
        (102, Some("Pss: 2 kB\nSwapPss: 3 kB\n")),
        (103, None),
    ] {
        let dir = root.join(pid.to_string());
        fs::create_dir(&dir).unwrap();
        // Reverse the PID order when sorting by parent.
        let stat = format!("{pid} (fixture) S {} {}\n", 308 - pid, "0 ".repeat(48));
        fs::write(dir.join("stat"), stat).unwrap();
        if let Some(data) = data {
            fs::write(dir.join("smaps_rollup"), data).unwrap();
        }
    }
    let path = root.join("config.toml");
    fs::write(&path, format!("[display]\nshow_self = true\n{config}")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_procs"))
        .arg("--load-config")
        .arg(path)
        .arg("--procfs")
        .arg(&root)
        .args(["--interval", "1", "--json"])
        .args(args)
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn pss_sort_uses_exact_column_and_preserves_missing_values() {
    assert_eq!(
        run(SLOT, &["-i", "psswp", "--sorta", "pss", "--only", "pss"]),
        r#"[
{"PSSWP": null, "PSS": null},
{"PSSWP": 3072, "PSS": 2048},
{"PSSWP": 0, "PSS": 10240}
]"#
    );
}

#[test]
fn only_falls_back_to_first_column_when_sort_does_not_match() {
    let config = format!("[sort]\ncolumn = 1\n{SLOT}");
    assert_eq!(
        run(&config, &["-i", "pid", "--only", "pid", "--sorta", "bogus"]),
        run(SLOT, &["-i", "pid"])
    );
}

#[test]
fn existing_columns_keep_first_match_and_only_ordering() {
    let by_parent = run(SLOT, &["-i", "ppid", "--sorta", "pid"]);
    assert!(by_parent.lines().nth(1).unwrap().contains(r#""PID": 103"#));
    let by_pid = run(SLOT, &["-i", "pid", "--sorta", "ppid", "--only", "pid"]);
    assert!(by_pid.lines().nth(1).unwrap().contains(r#""PID": 101"#));
    assert!(run(SLOT, &["-i", "ss"]).contains(r#""Processor":"#));
}

#[test]
fn rollup_sort_does_not_insert_duplicate_keys() {
    let inserted = run(SLOT, &["-i", "pss", "--sortd", "PSS"]);
    assert_eq!(inserted.matches(r#""PSS":"#).count(), 3);
    let configured = run(CUSTOM, &["--sortd", "psswp"]);
    assert_eq!(configured.matches(r#""PSSWP":"#).count(), 3);
}

#[test]
fn hidden_rollups_can_sort_and_filter() {
    let sorted = run(CUSTOM, &["--only", "pid", "--sorta", "pss"]);
    assert_eq!(
        sorted,
        r#"[
{"PID": 103},
{"PID": 102},
{"PID": 101}
]"#
    );
    for keyword in ["10.000K", "0"] {
        assert_eq!(
            run(CUSTOM, &["--only", "pid", keyword]),
            "[\n{\"PID\": 101}\n]"
        );
    }
    assert_eq!(
        run(CUSTOM, &["--only", "pid", "--regex", "3072"]),
        "[\n{\"PID\": 102}\n]"
    );
}
