mod common;
use checkable_benchmark::json::{self, Value};
use common::root;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn benchmark(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_checkable-benchmark"))
        .current_dir(root())
        .args(args)
        .output()
        .unwrap()
}

fn out(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("benchmark-cli-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

const RUN: [&str; 5] = [
    "run",
    "--suite",
    "suite.json",
    "--recording",
    "recordings/engine-728f1f8.json",
];

fn run(extra: &[&str]) -> Output {
    benchmark(&[&RUN[..], extra].concat())
}

#[test]
fn two_runs_write_the_same_bytes_apart_from_the_date() {
    let dirs = [out("first"), out("second")];
    for (dir, date) in dirs.iter().zip(["2026-12-22", "2026-12-23"]) {
        let done = run(&["--out", dir.to_str().unwrap(), "--date", date]);
        assert_eq!(done.status.code(), Some(0), "{}", String::from_utf8_lossy(&done.stderr));
    }
    for file in ["result.json", "badge.json", "summary.md"] {
        let read = |dir: &PathBuf| fs::read_to_string(dir.join(file)).unwrap();
        let (first, second) = (read(&dirs[0]), read(&dirs[1]));
        assert_eq!(
            first.replace("2026-12-22", "DATE"),
            second.replace("2026-12-23", "DATE"),
            "{file}"
        );
        assert!(first.contains("synthetic") || first.contains("SYNTHETIC"), "{file}");
        assert!(
            !first.contains(env!("CARGO_MANIFEST_DIR")) && !first.contains(std::env::temp_dir().to_str().unwrap()),
            "{file} names a local path"
        );
    }
}

#[test]
fn the_badge_counts_every_outcome_and_dimension_apart() {
    let dir = out("badge");
    run(&["--out", dir.to_str().unwrap()]);
    let badge = json::parse(&fs::read_to_string(dir.join("badge.json")).unwrap()).unwrap();
    let count = |path: &[&str]| match badge.at(path) {
        Some(Value::Integer(n)) => *n,
        other => panic!("{path:?} is {other:?}"),
    };
    let parts: i64 = ["passed", "failed", "refused", "unsupported", "skipped"]
        .iter()
        .map(|k| count(&["counts", k]))
        .sum();
    assert_eq!(parts, count(&["counts", "total"]) - count(&["counts", "missing"]));
    assert_eq!(count(&["counts", "failed"]), 2);
    assert_eq!(count(&["counts", "known_failures"]), 2);
    // nl: five cases. eu: one, for which there is no annex.
    let dimension =
        |d: &str| ["passed", "refused", "unsupported", "failed"].map(|k| count(&["citation_dimensions", d, k]));
    assert_eq!(dimension("text_integrity"), [3, 1, 2, 0]);
    assert_eq!(dimension("article_identity"), [1, 3, 2, 0]);
    assert_eq!(dimension("version_support"), [4, 0, 2, 0]);
}

#[test]
fn a_base_with_a_check_this_run_lost_exits_1() {
    let dir = out("base");
    fs::create_dir_all(&dir).unwrap();
    let whole = run(&["--json"]);
    let base = dir.join("base.json");
    fs::write(&base, &whole.stdout).unwrap();
    let base = base.to_str().unwrap();
    assert_eq!(run(&["--base", base]).status.code(), Some(0));
    let renamed = String::from_utf8(whole.stdout)
        .unwrap()
        .replace("synthetic-nl/install/", "synthetic-nl/older/");
    let lost = dir.join("lost.json");
    fs::write(&lost, renamed).unwrap();
    let done = run(&["--base", lost.to_str().unwrap()]);
    assert_eq!(done.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&done.stdout).contains("synthetic-nl/older/"));
    assert_eq!(
        run(&["--base", base, "--base-sha256", &"0".repeat(64)]).status.code(),
        Some(2)
    );
}

#[test]
fn what_it_cannot_run_exits_2() {
    for args in [
        &["run"][..],
        &["run", "--suite", "suite.json"],
        &[
            "run",
            "--suite",
            "nowhere.json",
            "--recording",
            "recordings/engine-728f1f8.json",
        ],
        &["run", "--suite", "suite.json", "--engine", "/nonexistent/checkable"],
        &["fly"],
    ] {
        assert_eq!(benchmark(args).status.code(), Some(2), "{args:?}");
    }
    assert_eq!(run(&["--date", "tomorrow"]).status.code(), Some(2));
}

/// The documented adapter, spoken by this binary itself in front of the engine.
#[test]
#[ignore = "set CHECKABLE_ENGINE to an engine built at 728f1f8"]
fn the_adapter_protocol_gives_the_same_outcomes_as_the_engine() {
    let engine = std::env::var("CHECKABLE_ENGINE").unwrap();
    let dir = out("adapter");
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("adapter");
    let runner = env!("CARGO_BIN_EXE_checkable-benchmark");
    fs::write(
        &script,
        format!("#!/bin/sh\nexec '{runner}' adapter --engine '{engine}'\n"),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let digest = |args: &[&str]| {
        let done = benchmark(&[&["run", "--suite", "suite.json", "--json"], args].concat());
        let result = json::parse(std::str::from_utf8(&done.stdout).unwrap()).unwrap();
        result.text("outcomes_sha256").unwrap().to_string()
    };
    assert_eq!(
        digest(&["--adapter", script.to_str().unwrap()]),
        digest(&["--engine", &engine])
    );
}
