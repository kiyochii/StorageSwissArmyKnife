use std::process::Command;

fn dswk() -> Command {
    Command::new(env!("CARGO_BIN_EXE_dswk"))
}

#[test]
fn help_lists_all_commands() {
    let output = dswk().arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for command in [
        "list",
        "info",
        "bench-io",
        "bench-small-files",
        "integrity",
        "bench-mount",
    ] {
        assert!(help.contains(command));
    }
}

#[test]
fn runtime_errors_are_machine_readable_and_preserve_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing-data");
    std::fs::write(&path, b"do not overwrite me").unwrap();
    for command in ["info", "bench-io"] {
        let output = dswk()
            .arg(command)
            .arg(&path)
            .arg("--json")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["schema_version"], 1);
        assert!(report["error"]["message"].is_string());
        assert_eq!(std::fs::read(&path).unwrap(), b"do not overwrite me");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn invalid_alignment_fails_without_creating_files() {
    let dir = tempfile::tempdir().unwrap();
    let output = dswk()
        .args([
            "bench-io",
            "--json",
            "--size",
            "1MiB",
            "--block-size",
            "5000",
        ])
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        report["error"]["message"]
            .as_str()
            .unwrap()
            .contains("alignment")
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn refuses_raw_device_paths_for_writes() {
    let output = dswk()
        .args(["integrity", "/dev/null", "--size", "1MiB", "--json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        report["error"]["message"]
            .as_str()
            .unwrap()
            .contains("directory")
    );
}

/// Requires a filesystem supporting O_DIRECT; explicitly opted in to avoid
/// writing benchmark data during an ordinary cargo test run.
#[test]
#[ignore = "requires DSWK_TEST_DIRECTORY on a disk filesystem supporting O_DIRECT"]
fn direct_io_roundtrip_and_cleanup() {
    let root = std::env::var_os("DSWK_TEST_DIRECTORY").expect("set DSWK_TEST_DIRECTORY");
    let dir = tempfile::tempdir_in(std::fs::canonicalize(root).unwrap()).unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let sentinel = dir.path().join("sentinel");
    std::fs::write(&sentinel, b"unchanged").unwrap();
    for (index, args) in [
        vec!["bench-io", "--size", "1MiB", "--pattern", "sequential"],
        vec!["bench-io", "--size", "1MiB", "--pattern", "random"],
        vec!["integrity", "--size", "2MiB"],
        vec!["bench-small-files", "--file-size", "64KiB", "--files", "3"],
    ]
    .into_iter()
    .enumerate()
    {
        let output = dswk()
            .current_dir(cwd.path())
            .args(&args)
            .arg(dir.path())
            .arg("--json")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let reports = cwd
            .path()
            .join("results")
            .join(format!("test{}", index + 1));
        assert_eq!(
            std::fs::read(reports.join("report.json")).unwrap(),
            output.stdout
        );
        assert_eq!(report["schema_version"], 1);
        assert_eq!(report["result"]["direct_io"], true);
        match args[0] {
            "integrity" => assert_eq!(report["result"]["verified"], true),
            "bench-small-files" => {
                assert_eq!(report["result"]["total_bytes"], 3 * 64 * 1024);
                let samples = report["result"]["samples"].as_array().unwrap();
                assert_eq!(samples.len(), 3);
                let mut last_elapsed = 0.;
                for (index, sample) in samples.iter().enumerate() {
                    assert_eq!(sample["file_index"], index + 1);
                    let elapsed = sample["elapsed_seconds"].as_f64().unwrap();
                    assert!(elapsed > last_elapsed);
                    assert!(sample["megabytes_per_second"].as_f64().unwrap() > 0.);
                    last_elapsed = elapsed;
                }
                let chart = std::fs::read_to_string(reports.join("small-files.svg")).unwrap();
                assert!(chart.contains("<polyline"));
                assert!(chart.contains("MB/s"));
            }
            _ => {
                assert_eq!(report["result"]["write"]["bytes"], 1024 * 1024);
                assert!(
                    report["result"]["read"]["megabytes_per_second"]
                        .as_f64()
                        .unwrap()
                        > 0.0
                );
            }
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"unchanged");
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn default_batch_output_does_not_overwrite_existing_results() {
    let cwd = tempfile::tempdir().unwrap();
    let results = cwd.path().join("results");
    std::fs::create_dir(&results).unwrap();
    std::fs::write(results.join("test1"), b"existing").unwrap();
    for index in 2..=3 {
        let output = dswk()
            .current_dir(cwd.path())
            .args([
                "batch",
                "/dev/null",
                "--filesystem",
                "ext4",
                "--low",
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let directory = results.join(format!("test{index}"));
        assert_eq!(report["result"]["directory"], directory.to_str().unwrap());
        assert!(directory.join("summary.json").is_file());
    }
    assert_eq!(std::fs::read(results.join("test1")).unwrap(), b"existing");
}

#[test]
fn batch_requires_one_level_and_preserves_failure_report() {
    let output = tempfile::tempdir().unwrap();
    for flags in [vec![], vec!["--low", "--medium"], vec!["--high"]] {
        let result = dswk()
            .args([
                "--json",
                "batch",
                "/dev/null",
                "--filesystem",
                "ext4",
                "--output",
            ])
            .arg(output.path())
            .args(&flags)
            .output()
            .unwrap();
        assert!(!result.status.success());
        if flags.len() != 1 {
            assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 0);
            continue;
        }
        let response: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        let path = std::path::Path::new(response["result"]["directory"].as_str().unwrap());
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path.join("summary.json")).unwrap()).unwrap();
        assert_eq!(report["profile"], "high");
        assert!(report["error"].is_string());
        assert!(path.join("timings.svg").is_file());
    }
}
