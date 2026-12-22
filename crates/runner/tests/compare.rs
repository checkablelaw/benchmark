mod common;
use checkable_benchmark::compare::compare;
use checkable_benchmark::json::{self, Value};
use checkable_benchmark::run;
use checkable_benchmark::suite::Suite;
use common::*;

fn result() -> Value {
    run::run(&suite(), &recorded(), &[]).unwrap().to_json("2026-12-22")
}

fn checks(result: &mut Value) -> &mut Vec<Value> {
    let Value::Object(map) = result else { unreachable!() };
    let Some(Value::Array(rows)) = map.get_mut("checks") else {
        unreachable!()
    };
    rows
}

fn change(result: &mut Value, id: &str, key: &str, to: &str) {
    let row = checks(result).iter_mut().find(|r| r.text("id") == Some(id)).unwrap();
    set(row, &[key], Value::String(to.into()));
}

const CITED: &str = "synthetic-nl/citation-original/text-integrity";
const FOUND: &str = "synthetic-nl/lookup-first-edition/outcome";

#[test]
fn the_same_result_holds() {
    let c = compare(&result(), &result(), &[]).unwrap();
    assert!(c.holds());
    assert_eq!(c.held, checks(&mut result()).len());
}

#[test]
fn a_citation_regression_fails_although_retrieval_improves() {
    let (mut base, mut head) = (result(), result());
    for id in [
        FOUND,
        "synthetic-nl/lookup-second-edition/outcome",
        "synthetic-eu/lookup-first-edition/outcome",
    ] {
        change(&mut base, id, "outcome", "failed");
    }
    change(&mut head, CITED, "outcome", "failed");
    let c = compare(&base, &head, &[]).unwrap();
    assert_eq!(c.improved.len(), 3);
    assert_eq!(c.regressed, [CITED]);
    assert!(!c.holds());
}

#[test]
fn a_success_that_turns_unsupported_or_skipped_regressed() {
    for outcome in ["unsupported", "skipped", "failed", "expected_refusal"] {
        let mut head = result();
        change(&mut head, CITED, "outcome", outcome);
        assert_eq!(compare(&result(), &head, &[]).unwrap().regressed, [CITED], "{outcome}");
    }
}

#[test]
fn a_suite_change_cannot_hide_a_lost_case() {
    let mut head = result();
    checks(&mut head).retain(|r| r.text("id") != Some(CITED));
    set(&mut head, &["suite", "version"], Value::String("9.0.0".into()));
    let c = compare(&result(), &head, &[]).unwrap();
    assert_eq!(c.lost, [CITED]);
    assert!(!c.holds());
}

#[test]
fn a_case_that_now_asks_something_else_does_not_count_as_kept() {
    let mut head = result();
    change(&mut head, CITED, "case_sha256", "0");
    let c = compare(&result(), &head, &[]).unwrap();
    assert_eq!(c.redefined, [CITED]);
    assert!(!c.holds());
}

#[test]
fn one_source_is_compared_alone() {
    let mut head = result();
    change(&mut head, CITED, "outcome", "failed");
    assert!(compare(&result(), &head, &["eu".into()]).unwrap().holds());
    assert!(!compare(&result(), &head, &["nl".into()]).unwrap().holds());
    assert!(compare(&result(), &head, &["fr".into()]).is_err());
}

#[test]
fn a_result_with_a_repeated_or_unknown_row_is_refused() {
    let mut twice = result();
    let row = checks(&mut twice)[0].clone();
    checks(&mut twice).push(row);
    assert!(compare(&twice, &result(), &[]).is_err());
    let mut unknown = result();
    change(&mut unknown, CITED, "outcome", "passed");
    assert!(compare(&result(), &unknown, &[]).is_err());
    assert!(compare(&json::parse("{}").unwrap(), &result(), &[]).is_err());
}

/// Its missing checks are in no row, so nothing would notice that they stay lost.
#[test]
fn a_base_with_missing_checks_is_refused() {
    let absent = Suite::load(&root().join("suite.json"), &[("eu".into(), "/nonexistent".into())]).unwrap();
    let base = run::run(&absent, &recorded(), &[]).unwrap().to_json("2026-12-22");
    for sources in [&[][..], &["nl".to_string()]] {
        let error = compare(&base, &result(), sources).unwrap_err();
        assert!(error.contains("missing"), "{error}");
    }
    let mut unstated = result();
    let Value::Object(map) = &mut unstated else {
        unreachable!()
    };
    map.remove("missing");
    assert!(compare(&unstated, &result(), &[]).is_err());
}

#[test]
fn a_result_without_any_row_lost_the_whole_base() {
    let mut head = result();
    let all = checks(&mut head).len();
    checks(&mut head).clear();
    assert_eq!(compare(&result(), &head, &[]).unwrap().lost.len(), all);
    assert!(compare(&head, &result(), &[]).is_err());
}

/// A new package under the same cases can be a normal update, so it's named and not failed.
#[test]
fn another_source_digest_than_the_base_is_named() {
    let mut base = result();
    set(
        &mut base,
        &["sources", "eu", "source_json_sha256"],
        Value::String("0".repeat(64)),
    );
    let c = compare(&base, &result(), &[]).unwrap();
    assert_eq!(c.sources_changed, ["eu"]);
    assert!(c.holds());
    assert!(
        compare(&base, &result(), &["nl".into()])
            .unwrap()
            .sources_changed
            .is_empty()
    );
}

#[test]
fn a_failure_that_turns_unsupported_is_no_improvement() {
    let (mut base, mut head) = (result(), result());
    change(&mut base, CITED, "outcome", "failed");
    change(&mut head, CITED, "outcome", "unsupported");
    let c = compare(&base, &head, &[]).unwrap();
    assert!(c.improved.is_empty());
    assert_eq!(c.changed, [CITED]);
}
