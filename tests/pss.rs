#![cfg(target_os = "linux")]

use std::{fs, process::Command};

#[test]
fn pss_sort_uses_exact_column_and_preserves_missing_values() {
    let root = std::env::temp_dir().join(format!("procs-pss-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for (pid, data) in [
        (101, Some("Pss: 10 kB\nSwapPss: 0 kB\n")),
        (102, Some("Pss: 2 kB\nSwapPss: 3 kB\n")),
        (103, None),
    ] {
        let dir = root.join(pid.to_string());
        fs::create_dir(&dir).unwrap();
        let stat = format!("{pid} (fixture) S {}\n", "0 ".repeat(49));
        fs::write(dir.join("stat"), stat).unwrap();
        if let Some(data) = data {
            fs::write(dir.join("smaps_rollup"), data).unwrap();
        }
    }
    let config = root.join("config.toml");
    fs::write(
        &config,
        r#"
[[columns]]
kind = "MultiSlot"
"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_procs"))
        .arg("--load-config")
        .arg(config)
        .arg("--procfs")
        .arg(&root)
        .args([
            "--interval",
            "1",
            "-i",
            "psswp",
            "--sorta",
            "pss",
            "--only",
            "pss",
            "--json",
        ])
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        r#"[
{"PSSWP": null, "PSS": null},
{"PSSWP": 3072, "PSS": 2048},
{"PSSWP": 0, "PSS": 10240}
]"#
    );
}
