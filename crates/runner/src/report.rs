//! The two short forms of a result: a badge for machines and a summary for a pull request. Both
//! are read from the result, so they can't say more than it does.

use crate::json::{Value, object, string};

const COUNTS: [&str; 6] = ["passed", "refused", "unsupported", "skipped", "failed", "missing"];

fn count(counts: Option<&Value>, key: &str) -> usize {
    counts.and_then(|c| c.at(&[key])).and_then(Value::as_usize).unwrap_or(0)
}

fn base_broken(result: &Value) -> bool {
    result.at(&["comparison", "holds"]) == Some(&Value::Bool(false))
}

/// The first four fields are the ones a shields.io endpoint reads.
pub fn badge(result: &Value) -> Value {
    let copy = |key: &str| result.at(&[key]).cloned().unwrap_or(Value::Null);
    let counts = result.at(&["counts"]);
    let (passed, failed) = (
        count(counts, "passed") + count(counts, "refused"),
        count(counts, "failed"),
    );
    let (message, color) = match result.text("conclusion") {
        Some("worse_than_base") => ("worse than its base".to_string(), "red"),
        Some("passed") => (format!("{passed} held"), "brightgreen"),
        Some("known_failures") => (format!("{passed} held, {failed} known failures"), "yellow"),
        Some("nothing_passed") => ("nothing passed".to_string(), "lightgrey"),
        _ => (format!("{failed} failed, {} missing", count(counts, "missing")), "red"),
    };
    let synthetic = result.at(&["synthetic"]) == Some(&Value::Bool(true));
    let label = if synthetic {
        "benchmark (synthetic)"
    } else {
        "benchmark"
    };
    let mut badge = object([
        ("schemaVersion", Value::Integer(1)),
        ("label", string(label)),
        ("message", string(message)),
        ("color", string(color)),
        ("contract", string("checkablelaw.benchmark-badge/0.1")),
    ]);
    for key in [
        "notice",
        "synthetic",
        "date",
        "suite",
        "tool",
        "conclusion",
        "counts",
        "layers",
        "citation_dimensions",
        "outcomes_sha256",
    ] {
        badge.insert(key, copy(key));
    }
    if let Some(comparison) = result.at(&["comparison"]) {
        badge.insert("base_holds", comparison.at(&["holds"]).cloned().unwrap_or(Value::Null));
    }
    badge
}

pub fn summary(result: &Value) -> String {
    let text = |path: &[&str]| {
        result
            .at(path)
            .and_then(Value::as_str)
            .unwrap_or("not stated")
            .to_string()
    };
    let conclusion = match result.text("conclusion") {
        Some("passed") => "every check that ran held",
        Some("known_failures") => "the only failures are known issues, and they do not count as passed",
        Some("nothing_passed") => "no check gave evidence",
        Some("worse_than_base") => "worse than its base",
        _ => "failed",
    };
    let mut out = format!(
        "## Checkable Law benchmark: {conclusion}\n\n> {}\n\n",
        text(&["notice"])
    );

    out.push_str(&format!(
        "| | {} |\n|---|{}\n",
        COUNTS.join(" | "),
        "---:|".repeat(COUNTS.len())
    ));
    let mut line = |name: &str, counts: Option<&Value>| {
        let cells: Vec<String> = COUNTS.iter().map(|key| count(counts, key).to_string()).collect();
        out.push_str(&format!("| {name} | {} |\n", cells.join(" | ")));
    };
    line("**All checks**", result.at(&["counts"]));
    let named = |key: &str| match result.at(&[key]) {
        Some(Value::Object(map)) => map.iter().collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let mut not_run = Vec::new();
    for (layer, value) in named("layers") {
        match value.text("status") {
            Some("run") => line(&layer.replace('_', " "), value.at(&["counts"])),
            _ => not_run.push(layer.replace('_', " ")),
        }
    }
    for (dimension, counts) in named("citation_dimensions") {
        line(&format!("citation: {}", dimension.replace('_', " ")), Some(counts));
    }
    out.push_str(&format!("\nNot run, so not passed: {}.\n", not_run.join(", ")));

    let failed: Vec<&Value> = result
        .list("checks")
        .iter()
        .filter(|c| c.text("outcome") == Some("failed"))
        .collect();
    if !failed.is_empty() {
        out.push_str("\n### Failed\n\n");
        for check in failed {
            let known = check
                .text("known_issue")
                .map(|issue| format!(", known as {issue}"))
                .unwrap_or_default();
            let (id, code) = (check.text("id").unwrap_or(""), check.text("code").unwrap_or(""));
            out.push_str(&format!("- `{id}`: `{code}`{known}\n"));
        }
    }
    list(&mut out, "Missing", result.list("missing"));

    if let Some(comparison) = result.at(&["comparison"]) {
        let state = if base_broken(result) {
            "worse than its base"
        } else {
            "holds against its base"
        };
        let held = count(Some(comparison), "held");
        out.push_str(&format!(
            "\n### Compared with the base: {state}\n\n{held} checks kept their outcome.\n"
        ));
        for (title, key) in [
            ("Regressed", "regressed"),
            ("Lost", "lost"),
            ("Asks something else now", "redefined"),
            ("Improved", "improved"),
            ("Changed, still no evidence", "changed"),
            ("Added", "added"),
            ("Sources with another digest than in the base", "sources_changed"),
        ] {
            list(&mut out, title, comparison.list(key));
        }
    }

    out.push_str(&format!(
        "\n### Pinned\n\n- Suite: {} {}\n- Tool: {} at `{}`, {}\n- Date: {}\n- Environment: {} {}, {}\n",
        text(&["suite", "name"]),
        text(&["suite", "version"]),
        text(&["tool", "name"]),
        text(&["tool", "commit"]),
        match result.at(&["tool", "commit_on_origin"]) {
            Some(Value::Bool(true)) => "a commit on origin",
            Some(Value::Bool(false)) => "**a commit that is not on origin**",
            _ => "not known to be on origin",
        },
        text(&["date"]),
        text(&["environment", "os"]),
        text(&["environment", "arch"]),
        text(&["environment", "runner"]),
    ));
    if text(&["tool", "replies_from"]) == "recording" {
        out.push_str("- Replies: from a recording, so this run tests the runner and the packs, not the tool\n");
    }
    for (key, source) in named("sources") {
        out.push_str(&format!(
            "- Source {key}: `{}`, language {}\n",
            source.text("source_json_sha256").unwrap_or("not there"),
            source.text("language").unwrap_or("not stated"),
        ));
    }
    out
}

fn list(out: &mut String, title: &str, ids: &[Value]) {
    if ids.is_empty() {
        return;
    }
    out.push_str(&format!("\n**{title}**\n\n"));
    for id in ids.iter().filter_map(Value::as_str) {
        out.push_str(&format!("- `{id}`\n"));
    }
}
