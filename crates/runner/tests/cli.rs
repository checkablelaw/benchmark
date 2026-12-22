mod common;
use checkable_benchmark::json::{self, Value};
use common::root;
use std::fs;
use std::path::{Path, PathBuf};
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

const BASE: [&str; 2] = ["--base", "base/synthetic.json"];

/// The badge of a run against the pinned base that must exit 1.
fn failing_badge(args: &[&str], dir: &Path) -> Value {
    let done = benchmark(&[args, &BASE, &["--out", dir.to_str().unwrap()]].concat());
    assert_eq!(done.status.code(), Some(1), "{}", String::from_utf8_lossy(&done.stderr));
    json::parse(&fs::read_to_string(dir.join("badge.json")).unwrap()).unwrap()
}

/// Runs a suite of these packs, given as absolute paths.
fn badge_of_packs(name: &str, packs: &[PathBuf]) -> Value {
    let dir = out(name);
    fs::create_dir_all(&dir).unwrap();
    let packs: Vec<Value> = packs.iter().map(|p| json::string(p.to_str().unwrap())).collect();
    let suite = json::object([
        ("contract", json::string("checkablelaw.benchmark-suite/0.1")),
        ("name", json::string("synthetic")),
        ("version", json::string("0.1.0")),
        ("packs", Value::Array(packs)),
    ]);
    let file = dir.join("suite.json");
    fs::write(&file, suite.pretty()).unwrap();
    let nl = format!("nl={}", root().join("fixtures/synthetic-nl/package").display());
    let args = ["run", "--suite", file.to_str().unwrap(), "--package", &nl];
    failing_badge(&[&args[..], &RUN[3..]].concat(), &dir)
}

fn number(badge: &Value, path: &[&str]) -> i64 {
    match badge.at(path) {
        Some(Value::Integer(n)) => *n,
        other => panic!("{path:?} is {other:?}"),
    }
}

#[test]
fn a_case_dropped_against_the_base_counts_as_missing_where_it_belonged() {
    let mut pack = json::parse(&fs::read_to_string(root().join("packs/synthetic-nl.json")).unwrap()).unwrap();
    let cases = pack.list("cases").iter();
    let kept = cases
        .filter(|c| c.text("id") != Some("citation-relabelled"))
        .cloned()
        .collect();
    pack.insert("cases", Value::Array(kept));
    let dir = out("dropped-case-pack");
    fs::create_dir_all(&dir).unwrap();
    let nl = dir.join("nl.json");
    fs::write(&nl, pack.pretty()).unwrap();
    let packs = root().join("packs");
    let badge = badge_of_packs(
        "dropped-case",
        &[nl, packs.join("synthetic-eu.json"), packs.join("synthetic-cross.json")],
    );
    assert_eq!(badge.text("conclusion"), Some("worse_than_base"));
    assert_eq!(number(&badge, &["counts", "missing"]), 6);
    assert_eq!(number(&badge, &["counts", "total"]), 108);
    for (layer, missing) in [
        ("source_conformance", 0),
        ("engine_retrieval", 2),
        ("exact_quotes", 3),
        ("editions", 1),
    ] {
        assert_eq!(
            number(&badge, &["layers", layer, "counts", "missing"]),
            missing,
            "{layer}"
        );
    }
    for dimension in ["text_integrity", "article_identity", "version_support"] {
        assert_eq!(
            number(&badge, &["citation_dimensions", dimension, "missing"]),
            1,
            "{dimension}"
        );
        assert_eq!(
            number(&badge, &["citation_dimensions", dimension, "total"]),
            6,
            "{dimension}"
        );
    }
}

fn in_base(wanted: impl Fn(&str) -> bool) -> i64 {
    let base = json::parse(&fs::read_to_string(root().join(BASE[1])).unwrap()).unwrap();
    base.list("checks")
        .iter()
        .filter(|c| wanted(c.text("id").unwrap()))
        .count() as i64
}

#[test]
fn a_pack_dropped_against_the_base_counts_as_missing() {
    let packs = root().join("packs");
    let badge = badge_of_packs(
        "dropped-pack",
        &[packs.join("synthetic-nl.json"), packs.join("synthetic-cross.json")],
    );
    assert_eq!(badge.text("conclusion"), Some("worse_than_base"));
    assert_eq!(
        number(&badge, &["counts", "missing"]),
        in_base(|id| id.starts_with("synthetic-eu/"))
    );
    assert_eq!(number(&badge, &["counts", "total"]), 108);
}

/// These checks are missing from the run and lost from the base at once.
#[test]
fn a_check_lost_because_its_package_is_absent_counts_once() {
    let badge = failing_badge(
        &[&RUN[..], &["--package", "eu=/nonexistent"]].concat(),
        &out("absent-package"),
    );
    assert_eq!(
        number(&badge, &["counts", "missing"]),
        in_base(|id| !id.starts_with("synthetic-nl/"))
    );
    assert_eq!(number(&badge, &["counts", "total"]), 108);
}

#[test]
fn a_source_whose_package_is_absent_loses_every_check_it_had() {
    let badge = failing_badge(
        &[&RUN[..], &["--source", "nl", "--package", "nl=/nonexistent"]].concat(),
        &out("absent-source"),
    );
    assert_eq!(badge.text("conclusion"), Some("worse_than_base"));
    let nl = in_base(|id| id.starts_with("synthetic-nl/"));
    assert_eq!(number(&badge, &["counts", "missing"]), nl);
    assert_eq!(number(&badge, &["counts", "total"]), nl);
}

#[test]
fn a_base_that_does_not_hold_outranks_known_failures_without_a_lost_check() {
    let dir = out("redefined");
    fs::create_dir_all(&dir).unwrap();
    let mut base = json::parse(&fs::read_to_string(root().join(BASE[1])).unwrap()).unwrap();
    let mut checks = base.list("checks").to_vec();
    checks[0].insert("case_sha256", json::string("0"));
    base.insert("checks", Value::Array(checks));
    let file = dir.join("base.json");
    fs::write(&file, base.pretty()).unwrap();
    let done = run(&["--json", "--base", file.to_str().unwrap()]);
    assert_eq!(done.status.code(), Some(1));
    let result = json::parse(std::str::from_utf8(&done.stdout).unwrap()).unwrap();
    assert_eq!(result.text("conclusion"), Some("worse_than_base"));
    assert_eq!(number(&result, &["counts", "missing"]), 0);
    let holding = json::parse(std::str::from_utf8(&run(&[&["--json"], &BASE[..]].concat()).stdout).unwrap()).unwrap();
    assert_eq!(holding.text("conclusion"), Some("known_failures"));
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
