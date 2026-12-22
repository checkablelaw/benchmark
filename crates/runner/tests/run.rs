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
        ("mixed-package", "LAW-109", "answered_as_another_jurisdiction"),
        ("mixed-store", "LAW-112", "source_lost_from_store"),
    ] {
        let mixed = row(&run, &format!("synthetic-cross/{case}/jurisdictions-kept-apart"));
        assert_eq!(mixed.known_issue.as_deref(), Some(issue), "{case}");
        assert_eq!(mixed.code, code, "{case}");
    }
}

/// The five cases of LAW-91, in the pattern the engine shows on a real package.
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

/// What the released check 0.1.0 did in LAW-91: it checks bytes, so a relabelled article passes.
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

/// One package holds one Source. Right answers from a mixed one still mean it was accepted.
#[test]
fn a_mixed_package_that_answers_correctly_was_still_not_refused() {
    let suite = suite();
    let run = run_mixed_package(|call, own| {
        if !own {
            return not_in_package(call);
        }
        let key = call.request.unwrap().text("jurisdiction").unwrap();
        let scope = format!("{key}@{}", suite.sources[key].pinned_sha256);
        recorded().call(&Call { scope: &scope, ..*call })
    });
    let row = row(&run, MIXED_PACKAGE);
    assert_eq!(row.outcome.name(), "failed");
    assert_eq!(row.code, "answered_instead_of_refused");
    assert_eq!(row.known_issue, None);
    assert_eq!(run.conclusion(), "failed");
}

#[test]
fn a_mixed_package_that_installs_and_answers_nothing_was_not_refused() {
    let run = run_mixed_package(|call, _| not_in_package(call));
    let row = row(&run, MIXED_PACKAGE);
    assert_eq!(row.outcome.name(), "failed");
    assert_eq!(row.code, "installed_instead_of_refused");
    assert_eq!(run.conclusion(), "failed");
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
