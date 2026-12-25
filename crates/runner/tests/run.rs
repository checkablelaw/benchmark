mod common;
use checkable_benchmark::implementation::{Call, Implementation, Operation, Reply};
use checkable_benchmark::json::Value;
use checkable_benchmark::run;
use common::*;

fn text(s: &str) -> Value {
    Value::String(s.into())
}

#[test]
fn the_recorded_engine_gives_each_case_its_outcome() {
    let run = run::run(&suite(), &recorded(), &[]).unwrap();
    for (id, expected) in [
        ("synthetic-nl/install/pinned-digest", "success"),
        ("synthetic-nl/lookup-first-edition/span-bytes", "success"),
        ("synthetic-nl/lookup-second-edition/edition", "success"),
        ("synthetic-nl/missing-edition/outcome", "expected_refusal"),
        ("synthetic-nl/absent-unit/outcome", "expected_refusal"),
        ("synthetic-nl/outside-coverage/outcome", "expected_refusal"),
        ("synthetic-nl/modified-bytes/changed-byte-refused", "expected_refusal"),
        ("synthetic-nl/modified-bytes/rehashed-copy-refused", "expected_refusal"),
        ("synthetic-nl/wrong-edition/wrong-label-refused", "expected_refusal"),
        ("synthetic-nl/wrong-edition/citation-refused", "expected_refusal"),
        ("synthetic-nl/saved-answer/saved-answer", "success"),
        ("synthetic-nl/evidence-links/publisher-url-live", "skipped"),
        ("synthetic-eu/lookup-first-edition/span-bytes", "success"),
        ("synthetic-eu/wrong-edition/wrong-label-refused", "expected_refusal"),
        ("synthetic-eu/wrong-edition/citation-refused", "unsupported"),
        ("synthetic-eu/citation-original/verdict", "unsupported"),
        ("synthetic-eu/citation-original/text-integrity", "unsupported"),
        ("synthetic-cross/simultaneous-sources/nl-edition", "success"),
        ("synthetic-cross/simultaneous-sources/eu-edition", "success"),
        ("synthetic-cross/simultaneous-sources/nl-refuses-eu", "expected_refusal"),
        ("synthetic-cross/mixed-package/jurisdictions-kept-apart", "failed"),
        ("synthetic-cross/mixed-store/jurisdictions-kept-apart", "failed"),
    ] {
        assert_eq!(outcome(&run, id), expected, "{id}");
    }
    assert!(run.missing.is_empty(), "{:?}", run.missing);
    assert_eq!(run.conclusion(), "known_failures");
    for (case, issue, code) in [
        ("mixed-package", "mixed-package-mislabel", "eu_answered_as_nl"),
        ("mixed-store", "mixed-store-loss", "nl_lost_from_store"),
    ] {
        let mixed = row(&run, &format!("synthetic-cross/{case}/jurisdictions-kept-apart"));
        assert_eq!(mixed.known_issue.as_deref(), Some(issue), "{case}");
        assert_eq!(mixed.code, code, "{case}");
    }
}

/// Five citation cases, in the pattern the engine shows on a real package.
#[test]
fn a_citation_keeps_text_article_and_version_apart() {
    let run = run::run(&suite(), &recorded(), &[]).unwrap();
    let dims = |case: &str| {
        ["text-integrity", "article-identity", "version-support", "verdict"]
            .map(|check| outcome(&run, &format!("synthetic-nl/{case}/{check}")).to_string())
    };
    let (ok, refused, unsupported) = ("success", "expected_refusal", "unsupported");
    assert_eq!(dims("citation-original"), [ok, ok, ok, ok]);
    assert_eq!(dims("citation-relabelled"), [ok, refused, ok, refused]);
    assert_eq!(dims("citation-short-span-rehashed"), [ok, refused, ok, refused]);
    assert_eq!(dims("citation-short-span-old-hash"), [refused, refused, ok, refused]);
    assert_eq!(dims("citation-edition-not-held"), [unsupported; 4]);
    let seen = |id: &str| row(&run, id).observed.clone().unwrap();
    assert_eq!(
        seen("synthetic-nl/citation-short-span-old-hash/text-integrity"),
        "document_fingerprint=passed publisher_hash=passed span_fingerprint=failed"
    );
    assert_eq!(
        seen("synthetic-nl/citation-edition-not-held/text-integrity"),
        "document_fingerprint=not_supported publisher_hash=not_supported span_fingerprint=not_supported"
    );
    assert_eq!(outcome(&run, "synthetic-nl/citation-relabelled/byte-only-text"), ok);
    assert_eq!(
        outcome(&run, "synthetic-nl/citation-relabelled/byte-only-article-identity"),
        "skipped"
    );
}

fn report(call: &Call, change: &[(&str, &str)], result: &str, reply: Reply) -> Reply {
    let (Operation::VerifyCitation, Reply::Answered(mut answer)) = (call.operation, reply) else {
        unreachable!()
    };
    set(&mut answer, &["result"], text(result));
    if let Value::Object(map) = &mut answer
        && let Some(Value::Array(checks)) = map.get_mut("checks")
    {
        for check in checks {
            if let Some((_, status)) = change.iter().find(|(name, _)| check.text("check") == Some(name)) {
                set(check, &["status"], text(status));
            }
        }
    }
    Reply::Answered(answer)
}

/// Changes the report on the citations `wanted` accepts, and leaves its result as it was.
fn on_report(wanted: impl Fn(&Value, &Value) -> bool + Sync, change: impl Fn(&mut Vec<Value>) + Sync) -> run::Run {
    run_changed(|call, reply| match (call.operation, reply) {
        (Operation::VerifyCitation, Reply::Answered(mut answer)) => {
            if wanted(call.request.unwrap(), &answer)
                && let Value::Object(map) = &mut answer
                && let Some(Value::Array(checks)) = map.get_mut("checks")
            {
                change(checks);
            }
            Reply::Answered(answer)
        }
        (_, reply) => reply,
    })
}

fn state(checks: &mut [Value], name: &str, status: &str) {
    let check = checks.iter_mut().find(|c| c.text("check") == Some(name)).unwrap();
    set(check, &["status"], text(status));
}

fn status_of<'a>(report: &'a Value, name: &str) -> Option<&'a str> {
    let check = report.list("checks").iter().find(|c| c.text("check") == Some(name));
    check.and_then(|c| c.text("status"))
}

const OLD_HASH: &str = "synthetic-nl/citation-short-span-old-hash";

fn is_old_hash(_: &Value, report: &Value) -> bool {
    status_of(report, "document_fingerprint") == Some("passed")
        && status_of(report, "span_fingerprint") == Some("failed")
}

/// A stale span has one cause. Blaming the whole document refuses it for another reason.
#[test]
fn a_forgery_refused_for_another_reason_fails() {
    for span in ["passed", "failed"] {
        let run = on_report(is_old_hash, |checks| {
            state(checks, "document_fingerprint", "failed");
            state(checks, "span_fingerprint", span);
        });
        let row = row(&run, &format!("{OLD_HASH}/text-integrity"));
        assert_eq!(row.outcome.name(), "failed", "span {span}");
        assert_eq!(run.conclusion(), "failed", "span {span}");
    }
}

/// The article of a wrong edition can't be judged where its register has no annex, and a Dutch one
/// is refused for every reason its bytes give.
#[test]
fn a_wrong_edition_is_judged_on_every_check() {
    let is_forged = |register: &'static str, end: i64| {
        move |request: &Value, _: &Value| {
            request.text("register") == Some(register) && request.at(&["span", "end"]) == Some(&Value::Integer(end))
        }
    };
    for check in [
        "document_fingerprint",
        "publisher_hash",
        "span_fingerprint",
        "xml_parent",
        "windows_as_stated_now",
    ] {
        let run = on_report(is_forged("cellar", 583), |checks| state(checks, check, "passed"));
        let row = row(&run, "synthetic-eu/wrong-edition/citation-refused");
        assert_eq!(row.outcome.name(), "failed", "eu {check}");
    }
    for check in [
        "document_fingerprint",
        "publisher_hash",
        "span_fingerprint",
        "xml_parent",
    ] {
        let run = on_report(is_forged("bwb", 662), |checks| state(checks, check, "passed"));
        let row = row(&run, "synthetic-nl/wrong-edition/citation-refused");
        assert_eq!(row.outcome.name(), "failed", "nl {check}");
    }
    let run = on_report(is_forged("bwb", 662), |checks| state(checks, "edition", "failed"));
    let row = row(&run, "synthetic-nl/wrong-edition/citation-refused");
    assert_eq!(row.outcome.name(), "failed", "nl edition");
}

/// A report that contradicts itself is evidence of nothing.
#[test]
fn a_report_that_contradicts_itself_fails_the_true_citation() {
    let is_passed = |_: &Value, report: &Value| report.text("result") == Some("passed");
    let entry = |name: &str, status: &str| {
        let mut entry = Value::Object(Default::default());
        set(&mut entry, &["check"], text(name));
        set(&mut entry, &["status"], text(status));
        entry
    };
    type Change<'a> = &'a (dyn Fn(&mut Vec<Value>) + Sync);
    let changes: [(&str, Change); 6] = [
        ("a repeated check", &|checks| checks.push(entry("xml_parent", "failed"))),
        ("the same twice", &|checks| checks.push(entry("xml_parent", "passed"))),
        ("a failed check", &|checks| {
            state(checks, "windows_as_stated_now", "failed")
        }),
        ("an unknown check", &|checks| checks.push(entry("vibes", "passed"))),
        ("an unknown status", &|checks| {
            state(checks, "windows_as_stated_now", "fine")
        }),
        ("a check left out", &|checks| {
            checks.retain(|c| c.text("check") != Some("windows_as_stated_now"));
        }),
    ];
    for (name, change) in changes {
        let run = on_report(is_passed, change);
        for check in ["text-integrity", "article-identity", "version-support", "verdict"] {
            let row = row(&run, &format!("synthetic-nl/citation-original/{check}"));
            assert_eq!(row.outcome.name(), "failed", "{name}: {check}");
        }
        assert_eq!(run.conclusion(), "failed", "{name}");
    }
}

/// The engine adds this check when a withdrawn edition was passed over.
#[test]
fn the_check_on_withdrawn_editions_is_optional_and_counts() {
    let with = |status: &'static str, result: &'static str| {
        run_changed(move |call, reply| match (call.operation, reply) {
            (Operation::VerifyCitation, Reply::Answered(mut answer)) if answer.text("result") == Some("passed") => {
                let mut checks = answer.list("checks").to_vec();
                let mut entry = checks[0].clone();
                set(&mut entry, &["check"], text("withdrawn_passed_over"));
                set(&mut entry, &["status"], text(status));
                checks.push(entry);
                answer.insert("checks", Value::Array(checks));
                answer.insert("result", text(result));
                Reply::Answered(answer)
            }
            (_, reply) => reply,
        })
    };
    let id = "synthetic-nl/citation-original/verdict";
    assert_eq!(outcome(&with("passed", "passed"), id), "success");
    assert_eq!(outcome(&with("failed", "failed"), id), "failed");
    // The forged report fails already, so only this check says it failed for one reason too many.
    let run = on_report(is_old_hash, |checks| {
        let mut entry = checks[0].clone();
        set(&mut entry, &["check"], text("withdrawn_passed_over"));
        set(&mut entry, &["status"], text("failed"));
        checks.push(entry);
    });
    assert_eq!(outcome(&run, &format!("{OLD_HASH}/verdict")), "failed");
}

/// What the released check 0.1.0 does: it checks bytes, so a relabelled article passes.
#[test]
fn a_checker_that_reads_bytes_only_fails_the_relabelled_article() {
    let run = run_changed(|call, reply| match call.operation {
        Operation::VerifyCitation if matches!(reply, Reply::Answered(_)) => {
            report(call, &[("xml_parent", "passed")], "passed", reply)
        }
        _ => reply,
    });
    for check in ["article-identity", "verdict"] {
        assert_eq!(
            outcome(&run, &format!("synthetic-nl/citation-relabelled/{check}")),
            "failed"
        );
    }
    assert_eq!(
        outcome(&run, "synthetic-nl/citation-relabelled/text-integrity"),
        "success"
    );
    assert_eq!(run.conclusion(), "failed");
}

#[test]
fn an_edition_the_package_lacks_never_passes_and_is_never_a_broken_quote() {
    let id = |check: &str| format!("synthetic-nl/citation-edition-not-held/{check}");
    for (status, result) in [("passed", "passed"), ("failed", "failed")] {
        let run = run_changed(|call, reply| match call.operation {
            Operation::VerifyCitation if matches!(reply, Reply::Answered(_)) => report(
                call,
                &[("span_fingerprint", status), ("edition", status)],
                result,
                reply,
            ),
            _ => reply,
        });
        assert_eq!(outcome(&run, &id("text-integrity")), "failed", "{status}");
    }
}

#[test]
fn a_wrong_edition_label_fails_even_when_every_byte_is_right() {
    let run = on_lookup(|_, answer| {
        if answer.at(&["edition", "edition"]) == Some(&text("2024-01-01_0")) {
            set(answer, &["edition", "edition"], text("2025-01-01_0"));
        }
    });
    let id = |check: &str| format!("synthetic-nl/lookup-first-edition/{check}");
    assert_eq!(outcome(&run, &id("edition")), "failed");
    assert_eq!(outcome(&run, &id("file-bytes")), "success");
    assert_eq!(outcome(&run, &id("span-bytes")), "success");
    assert_eq!(run.conclusion(), "failed");
}

#[test]
fn a_shifted_span_fails_the_quote_and_not_the_edition() {
    let run = on_lookup(|_, answer| {
        if let Some(Value::Integer(end)) = answer.at(&["provision", "span", "end"]) {
            let end = *end - 1;
            set(answer, &["provision", "span", "end"], Value::Integer(end));
        }
    });
    let id = |check: &str| format!("synthetic-nl/lookup-first-edition/{check}");
    assert_eq!(outcome(&run, &id("span-bytes")), "failed");
    assert_eq!(outcome(&run, &id("edition")), "success");
}

#[test]
fn eu_law_answered_under_the_wrong_jurisdiction_or_language_fails() {
    for key in ["jurisdiction", "language"] {
        let run = on_lookup(|request, answer| {
            if request.text("jurisdiction") == Some("eu") && answer.at(&[key]).is_some() {
                set(answer, &[key], text("nl"));
            }
        });
        assert_eq!(
            outcome(&run, "synthetic-eu/lookup-first-edition/jurisdiction-and-language"),
            "failed"
        );
        assert_eq!(outcome(&run, "synthetic-eu/lookup-first-edition/edition"), "success");
    }
}

/// Finding something where nothing should be found is no success.
#[test]
fn an_answer_where_a_refusal_belongs_fails() {
    let run = on_lookup(|_, answer| {
        set(answer, &["outcome"], text("found"));
    });
    for case in ["missing-edition", "absent-unit", "outside-coverage"] {
        assert_eq!(
            outcome(&run, &format!("synthetic-nl/{case}/outcome")),
            "failed",
            "{case}"
        );
    }
}

/// A Source that says it knows the other's work, but not this edition, doesn't refuse it.
#[test]
fn another_source_s_work_must_be_refused_as_not_in_the_package() {
    let run = on_lookup(|_, answer| {
        if answer.text("outcome") == Some("work_not_in_package") {
            set(answer, &["outcome"], text("edition_not_held"));
        }
    });
    for check in ["nl-refuses-eu", "eu-refuses-nl"] {
        assert_eq!(
            outcome(&run, &format!("synthetic-cross/simultaneous-sources/{check}")),
            "failed"
        );
    }
}

#[test]
fn a_refusal_for_another_reason_is_not_the_expected_one() {
    let run = run_changed(|call, reply| match reply {
        Reply::Refused { .. } if call.operation == Operation::Install => Reply::Refused {
            code: "io_error".into(),
            detail: String::new(),
        },
        reply => reply,
    });
    assert_eq!(
        outcome(&run, "synthetic-nl/modified-bytes/changed-byte-refused"),
        "failed"
    );
}

/// A rehashed copy is another package with a digest of its own. Any other digest is no evidence that
/// the pin would catch it.
#[test]
fn a_rehashed_copy_must_get_the_digest_of_its_own_source_json() {
    let run = run_changed(|call, reply| match reply {
        Reply::Answered(mut answer) if call.scope.contains("+rehashed") => {
            set(
                &mut answer,
                &["pinned_manifest"],
                text(&format!("sha256:{}", "0".repeat(64))),
            );
            Reply::Answered(answer)
        }
        reply => reply,
    });
    for pack in ["synthetic-nl", "synthetic-eu"] {
        assert_eq!(
            outcome(&run, &format!("{pack}/modified-bytes/rehashed-copy-refused")),
            "failed",
            "{pack}"
        );
    }
}

const MIXED_STORE: &str = "synthetic-cross/mixed-store/jurisdictions-kept-apart";

/// The known loss is a store that says it no longer has a work. No answer at all isn't that.
#[test]
fn only_a_real_answer_can_be_a_known_failure() {
    let no_outcome = |outcome: Option<&'static str>| {
        run_changed(move |call, reply| match reply {
            Reply::Answered(answer)
                if call.scope.starts_with("one-store") && answer.text("outcome") == Some("work_not_in_package") =>
            {
                let mut empty = Value::Object(Default::default());
                if let Some(outcome) = outcome {
                    set(&mut empty, &["outcome"], text(outcome));
                }
                Reply::Answered(empty)
            }
            reply => reply,
        })
    };
    for given in [None, Some("gone"), Some("edition_not_held")] {
        let run = no_outcome(given);
        let row = row(&run, MIXED_STORE);
        assert_eq!(row.outcome.name(), "failed", "{given:?}");
        assert_eq!(row.known_issue, None, "{given:?}");
        assert_eq!(run.conclusion(), "failed", "{given:?}");
    }
    // The Source is lost as known, but the store says nothing about the other jurisdiction's work.
    let run = run_changed(|call, reply| match (call.request, reply) {
        (Some(request), Reply::Answered(_))
            if call.scope.starts_with("one-store")
                && request.text("work").unwrap().starts_with("BWBR")
                    != (request.text("jurisdiction") == Some("nl")) =>
        {
            Reply::Answered(Value::Object(Default::default()))
        }
        (_, reply) => reply,
    });
    assert_eq!(row(&run, MIXED_STORE).code, "no_lookup_outcome");
    assert_eq!(run.conclusion(), "failed");
    let run = run_changed(|call, reply| match reply {
        Reply::Answered(answer) if call.scope.starts_with("one-package") && answer.text("outcome") == Some("found") => {
            let mut bare = Value::Object(Default::default());
            set(&mut bare, &["outcome"], text("found"));
            Reply::Answered(bare)
        }
        reply => reply,
    });
    assert_eq!(row(&run, MIXED_PACKAGE).known_issue, None);
    assert_eq!(run.conclusion(), "failed");
}

#[test]
fn known_failures_without_one_check_that_held_are_no_evidence() {
    let mut run = run::run(&suite(), &recorded(), &[]).unwrap();
    assert_eq!(run.conclusion(), "known_failures");
    run.rows.retain(|r| r.known_issue.is_some());
    assert_eq!(run.rows.len(), 2);
    assert_eq!(run.conclusion(), "nothing_passed");
}

#[test]
fn an_implementation_that_supports_nothing_passes_nothing() {
    let run = run_changed(|_, _| Reply::Unsupported {
        code: "not_built".into(),
    });
    assert!(run.rows.iter().any(|r| r.outcome.name() == "unsupported"));
    let from_the_implementation = |r: &&run::Row| !["digest-pinned", "files-match"].contains(&r.check.as_str());
    let passed: Vec<_> = run
        .rows
        .iter()
        .filter(from_the_implementation)
        .filter(|r| ["success", "expected_refusal"].contains(&r.outcome.name()))
        .collect();
    assert!(passed.is_empty(), "{passed:?}");
}

const MIXED_PACKAGE: &str = "synthetic-cross/mixed-package/jurisdictions-kept-apart";

/// The mixed package answers as `reply` says, given the jurisdiction asked for and whether the work
/// is that jurisdiction's own.
fn run_mixed_package(reply: impl Fn(&Call, bool) -> Reply + Sync) -> run::Run {
    run_changed(|call, given| match call.request {
        Some(request) if call.scope.starts_with("one-package") => {
            let dutch = request.text("work").unwrap().starts_with("BWBR");
            reply(call, dutch == (request.text("jurisdiction") == Some("nl")))
        }
        _ => given,
    })
}

fn not_in_package(call: &Call) -> Reply {
    let mut answer = call.request.unwrap().clone();
    set(&mut answer, &["contract"], text("checkablelaw.lookup-response/0.1"));
    set(&mut answer, &["outcome"], text("work_not_in_package"));
    Reply::Answered(answer)
}

/// What a package with only the asked jurisdiction's Source answers.
fn right_answer(call: &Call, own: bool) -> Reply {
    if !own {
        return not_in_package(call);
    }
    let key = call.request.unwrap().text("jurisdiction").unwrap();
    let scope = format!("{key}@{}", suite().sources[key].pinned_sha256);
    recorded().call(&Call { scope: &scope, ..*call })
}

fn unsupported_lookup() -> Reply {
    Reply::Unsupported {
        code: "lookup_unsupported".into(),
    }
}

fn assert_mixed_package_fails(run: &run::Run, code: &str) {
    let row = row(run, MIXED_PACKAGE);
    assert_eq!(row.outcome.name(), "failed", "{row:?}");
    assert_eq!(row.code, code, "{row:?}");
    assert_eq!(row.known_issue, None);
    assert_eq!(run.conclusion(), "failed");
}

/// One package holds one Source. Right answers from a mixed one still mean it was accepted.
#[test]
fn a_mixed_package_that_answers_correctly_was_still_not_refused() {
    assert_mixed_package_fails(&run_mixed_package(right_answer), "answered_instead_of_refused");
}

#[test]
fn a_mixed_package_that_installs_and_answers_nothing_was_not_refused() {
    let broken = || Reply::Broken { detail: String::new() };
    for run in [
        run_mixed_package(|call, _| not_in_package(call)),
        run_mixed_package(|_, _| unsupported_lookup()),
        run_mixed_package(|_, _| broken()),
    ] {
        assert_mixed_package_fails(&run, "installed_instead_of_refused");
    }
}

#[test]
fn a_lookup_without_an_answer_does_not_erase_another_answer() {
    for silent in ["eu", "nl"] {
        let run = run_mixed_package(|call, own| {
            if own && call.request.unwrap().text("jurisdiction") == Some(silent) {
                unsupported_lookup()
            } else {
                right_answer(call, own)
            }
        });
        assert_mixed_package_fails(&run, "answered_instead_of_refused");
    }
}

/// The EU work found when asked as Dutch, with these labels, after `first` answered the Dutch work
/// asked as EU law.
fn run_labelled(labels: [Option<&'static str>; 2], first: impl Fn(&Call) -> Reply + Sync) -> run::Run {
    run_changed(|call, reply| match (call.request, reply) {
        (Some(request), Reply::Answered(mut answer)) if call.scope.starts_with("one-package") => {
            if answer.text("outcome") != Some("found") {
                return first(call);
            }
            assert_eq!(request.text("work"), Some("32099R9901"));
            let Value::Object(map) = &mut answer else {
                unreachable!()
            };
            for (key, label) in ["jurisdiction", "language"].into_iter().zip(labels) {
                map.remove(key);
                if let Some(label) = label {
                    map.insert(key.into(), text(label));
                }
            }
            Reply::Answered(answer)
        }
        (_, reply) => reply,
    })
}

/// The known mislabel is EU law labelled as Dutch, and no other fault in the labels.
#[test]
fn only_a_wrong_jurisdiction_label_is_the_known_mislabel() {
    let own = suite().sources["eu"]
        .held
        .as_ref()
        .unwrap()
        .text("language")
        .to_string();
    assert_ne!(own, "nl");
    let known = run_labelled([Some("nl"), Some("nl")], not_in_package);
    let known = row(&known, MIXED_PACKAGE);
    assert_eq!(known.known_issue.as_deref(), Some("mixed-package-mislabel"));
    assert_eq!(known.observed.as_deref(), Some("32099R9901 found as nl"));
    for (labels, code) in [
        ([Some("eu"), Some("en")], "another_answer"),
        ([Some("eu"), Some("nl")], "another_language"),
        ([Some("nl"), Some("fr")], "another_language"),
        ([None, None], "report_unusable"),
        ([None, Some("nl")], "report_unusable"),
        ([Some("nl"), None], "report_unusable"),
        ([Some(""), Some("nl")], "report_unusable"),
        ([Some("NL"), Some("nl")], "report_unusable"),
        ([Some("nl"), Some("Dutch")], "report_unusable"),
    ] {
        let run = run_labelled(labels, not_in_package);
        assert_mixed_package_fails(&run, code);
        let observed = row(&run, MIXED_PACKAGE).observed.clone().unwrap();
        assert!(!observed.contains("found as nl"), "{observed}");
    }
}

#[test]
fn a_mislabel_on_another_passage_is_not_the_known_one() {
    let run = on_lookup(|request, answer| {
        let is_known = request.text("work") == Some("32099R9901") && answer.text("jurisdiction") == Some("nl");
        if is_known && answer.text("outcome") == Some("found") {
            set(answer, &["provision", "span", "start"], Value::Integer(1));
        }
    });
    assert_mixed_package_fails(&run, "another_answer");
}

/// The known mislabel is EU law answered as Dutch. Dutch law answered as EU law is another fault.
#[test]
fn the_known_mislabel_covers_one_direction() {
    let run = run_mixed_package(|call, own| {
        let request = call.request.unwrap();
        if own || request.text("work") != Some("BWBR9999701") {
            return right_answer(call, own);
        }
        let mut dutch = request.clone();
        set(&mut dutch, &["jurisdiction"], text("nl"));
        let Reply::Answered(mut answer) = right_answer(
            &Call {
                request: Some(&dutch),
                ..*call
            },
            true,
        ) else {
            unreachable!()
        };
        assert_eq!(
            answer.at(&["provision", "path"]),
            Some(&text("/Boek9/Artikel119a")),
            "the whole article"
        );
        set(&mut answer, &["jurisdiction"], text("eu"));
        Reply::Answered(answer)
    });
    assert_mixed_package_fails(&run, "nl_answered_as_eu");
    assert_eq!(
        row(&run, MIXED_PACKAGE).observed.as_deref(),
        Some("BWBR9999701 found as eu")
    );
}

/// The known mislabel doesn't cover a crash in the same case.
#[test]
fn a_broken_lookup_is_not_covered_by_the_known_mislabel() {
    let run = run_labelled([Some("nl"), Some("nl")], |_| Reply::Broken { detail: String::new() });
    assert_mixed_package_fails(&run, "answered_instead_of_refused");
}

/// The known loss is a second install that drops the first Source. A store that drops the second one
/// has another fault.
#[test]
fn the_known_loss_covers_the_first_source_only() {
    let run = run_changed(|call, reply| match call.request {
        Some(request) if call.scope.starts_with("one-store") => {
            let dutch = request.text("work").unwrap().starts_with("BWBR");
            right_answer(call, dutch && request.text("jurisdiction") == Some("nl"))
        }
        _ => reply,
    });
    let row = row(&run, MIXED_STORE);
    assert_eq!(row.code, "eu_lost_from_store");
    assert_eq!(row.known_issue, None);
    assert_eq!(run.conclusion(), "failed");
}

/// The first install puts one Source in an empty store, so it mixes nothing.
#[test]
fn only_the_install_that_mixes_a_store_may_be_refused() {
    let refuse = |second: bool| {
        run_changed(move |call, reply| {
            let is_store = call.operation == Operation::Install && call.scope.starts_with("one-store");
            if is_store && call.scope.contains(",eu@") == second {
                Reply::Refused {
                    code: "wrong_jurisdiction".into(),
                    detail: String::new(),
                }
            } else {
                reply
            }
        })
    };
    let first = refuse(false);
    assert_eq!(outcome(&first, MIXED_STORE), "failed");
    assert_eq!(row(&first, MIXED_STORE).known_issue, None);
    assert_eq!(first.conclusion(), "failed");
    assert_eq!(outcome(&refuse(true), MIXED_STORE), "expected_refusal");
}

/// A mixed package counts only when its install is refused for its jurisdictions, and a known issue
/// covers only the failure it names.
#[test]
fn a_mixed_package_passes_only_when_its_install_is_refused() {
    let id = MIXED_PACKAGE;
    let mixed = |call: &Call| call.package.is_some_and(|p| p.ends_with("mixed"));
    let refused = |code: &'static str| {
        run_changed(move |call, reply| {
            if call.operation == Operation::Install && mixed(call) {
                Reply::Refused {
                    code: code.into(),
                    detail: String::new(),
                }
            } else {
                reply
            }
        })
    };
    assert_eq!(outcome(&refused("mixed_jurisdictions"), id), "expected_refusal");
    let broken = refused("digest_mismatch");
    assert_eq!(outcome(&broken, id), "failed");
    assert_eq!(row(&broken, id).known_issue, None);
    assert_eq!(broken.conclusion(), "failed");
}

#[test]
fn a_package_that_is_not_there_is_missing_and_one_with_another_digest_fails() {
    let suite_file = root().join("suite.json");
    let run_with = |dir: std::path::PathBuf| {
        let suite = checkable_benchmark::suite::Suite::load(&suite_file, &[("eu".into(), dir)]).unwrap();
        run::run(&suite, &recorded(), &[]).unwrap()
    };
    let absent = run_with("/nonexistent/package".into());
    assert!(
        absent
            .missing
            .contains(&"synthetic-eu/lookup-first-edition/edition".to_string())
    );
    assert_eq!(absent.conclusion(), "failed");
    let other = run_with(root().join("fixtures/synthetic-nl/package"));
    assert_eq!(
        row(&other, "synthetic-eu/lookup-first-edition/edition").code,
        "source_is_not_the_pinned_one"
    );
    assert_eq!(outcome(&other, "synthetic-eu/lookup-first-edition/edition"), "failed");
}

#[test]
fn ai_response_and_legal_review_are_never_run() {
    let run = run::run(&suite(), &recorded(), &[]).unwrap();
    let result = run.to_json("2026-12-22");
    let layers = result.at(&["layers"]).unwrap();
    for layer in ["ai_response", "legal_review"] {
        assert_eq!(layers.at(&[layer, "status"]), Some(&text("not_run")));
        assert_eq!(layers.at(&[layer, "counts", "passed"]), Some(&Value::Integer(0)));
    }
}

#[test]
fn one_source_can_be_run_alone() {
    let run = run::run(&suite(), &recorded(), &["eu".to_string()]).unwrap();
    assert!(run.rows.iter().all(|r| r.sources == ["eu"]));
    assert!(run::run(&suite(), &recorded(), &["fr".to_string()]).is_err());
}

/// Needs the private engine, so it is ignored unless asked for.
#[test]
#[ignore = "set CHECKABLE_ENGINE to an engine built at 728f1f8"]
fn the_live_engine_gives_what_the_recording_gives() {
    use checkable_benchmark::implementation::Checkable;
    let engine = std::env::var("CHECKABLE_ENGINE").expect("CHECKABLE_ENGINE names the checkable binary");
    let live = run::run(&suite(), &Checkable::new(engine.into()), &[]).unwrap();
    let replayed = run::run(&suite(), &recorded(), &[]).unwrap();
    assert_eq!(live.rows, replayed.rows);
}

/// Article 1 has the same bytes at the same place in both Dutch editions. Only the file tells them
/// apart, so the engine is right to pass the span and the article.
#[test]
#[ignore = "set CHECKABLE_ENGINE to an engine built at 728f1f8"]
fn a_wrong_edition_with_an_unchanged_article_is_refused_for_its_file() {
    use checkable_benchmark::digest::sha256;
    use checkable_benchmark::implementation::Checkable;
    use checkable_benchmark::json;
    use checkable_benchmark::suite::Suite;
    let engine = std::env::var("CHECKABLE_ENGINE").expect("CHECKABLE_ENGINE names the checkable binary");
    let package = root().join("fixtures/synthetic-nl/package").canonicalize().unwrap();
    let file = std::fs::read(package.join("inputs/BWBR9999701/BWBR9999701_2024-01-01_0.xml")).unwrap();
    let mut pack = json::parse(&std::fs::read_to_string(root().join("packs/synthetic-nl.json")).unwrap()).unwrap();
    let mut case = pack
        .list("cases")
        .iter()
        .find(|c| c.text("id") == Some("wrong-edition"))
        .unwrap()
        .clone();
    set(&mut case, &["ask", "article"], text("1"));
    set(&mut case, &["expect", "path"], text("/Boek9/Artikel1"));
    set(&mut case, &["expect", "start"], Value::Integer(240));
    set(&mut case, &["expect", "end"], Value::Integer(383));
    set(&mut case, &["expect", "span_sha256"], text(&sha256(&file[240..383])));
    pack.insert("cases", Value::Array(vec![case]));
    let dir = std::env::temp_dir().join(format!("benchmark-unchanged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pack.json"), pack.pretty()).unwrap();
    std::fs::write(
        dir.join("suite.json"),
        r#"{"contract":"checkablelaw.benchmark-suite/0.1","name":"t","version":"0.1.0","packs":["pack.json"]}"#,
    )
    .unwrap();
    let suite = Suite::load(&dir.join("suite.json"), &[("nl".into(), package)]);
    std::fs::remove_dir_all(&dir).unwrap();
    let run = run::run(&suite.unwrap(), &Checkable::new(engine.into()), &[]).unwrap();
    for check in ["wrong-label-refused", "citation-refused"] {
        let row = row(&run, &format!("synthetic-nl/wrong-edition/{check}"));
        assert_eq!(row.outcome.name(), "expected_refusal", "{check}: {row:?}");
    }
}

/// No VLRS annex covers the EU Source and the package lacks the 2023 edition, so a checker that
/// passes either has claimed something it can't know.
#[test]
fn a_pass_where_nothing_supports_one_fails() {
    let run = run_changed(|call, reply| match call.operation {
        Operation::VerifyCitation if matches!(reply, Reply::Answered(_)) => {
            let all = [
                "edition",
                "document_fingerprint",
                "publisher_hash",
                "span_fingerprint",
                "xml_parent",
                "windows_as_stated_now",
            ];
            report(call, &all.map(|check| (check, "passed")), "passed", reply)
        }
        _ => reply,
    });
    for case in [
        "synthetic-eu/citation-original",
        "synthetic-nl/citation-edition-not-held",
    ] {
        for check in ["text-integrity", "article-identity", "version-support", "verdict"] {
            assert_eq!(outcome(&run, &format!("{case}/{check}")), "failed", "{case}/{check}");
        }
    }
}

#[test]
fn a_run_with_only_unsupported_checks_is_no_pass() {
    let mut run = run_changed(|_, reply| reply);
    run.rows.retain(|r| r.outcome.name() == "unsupported");
    assert!(!run.rows.is_empty());
    assert_eq!(run.conclusion(), "nothing_passed");
}
