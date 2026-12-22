//! Compares a result with a pinned base, check by check. No total is weighed against another, so a
//! gain in one place never pays for a loss elsewhere.

use crate::json::{Value, object, string, strings};
use crate::run::{Outcome, RESULT};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Comparison {
    pub held: usize,
    pub improved: Vec<String>,
    pub regressed: Vec<String>,
    /// In the base and not in this result, whatever the suite now says.
    pub lost: Vec<String>,
    /// The same id over a case that asks something else.
    pub redefined: Vec<String>,
    /// Another outcome, neither of them good, such as failed that became unsupported.
    pub changed: Vec<String>,
    pub added: Vec<String>,
    /// Sources both results have, under another digest. An update is allowed, so this only informs.
    pub sources_changed: Vec<String>,
}

struct Row<'a> {
    case_sha256: &'a str,
    outcome: Outcome,
}

/// With `sources`, only checks that need no other Source, the same ones a run of those Sources has.
pub fn compare(base: &Value, head: &Value, sources: &[String]) -> Result<Comparison, String> {
    let known = [base, head].map(|r| r.list("checks").iter().flat_map(|c| c.list("sources")));
    let known: Vec<&str> = known.into_iter().flatten().filter_map(Value::as_str).collect();
    if let Some(unknown) = sources.iter().find(|s| !known.contains(&s.as_str())) {
        return Err(format!("neither result has a source {unknown}"));
    }
    let sources_changed = sources_changed(base, head, sources);
    // A missing check is in no row, so against such a base it could stay lost unseen.
    if base.at(&["missing"]) != Some(&Value::Array(Vec::new()))
        || base.at(&["counts", "missing"]) != Some(&Value::Integer(0))
    {
        return Err("the base: it has missing checks or doesn't state that it has none".into());
    }
    let base = rows(base, sources).map_err(|e| format!("the base: {e}"))?;
    if base.is_empty() {
        return Err("the base: no checks to compare".into());
    }
    let mut head = rows(head, sources).map_err(|e| format!("this result: {e}"))?;
    let mut comparison = Comparison::default();
    for (id, before) in base {
        let list = match head.remove(id) {
            None => &mut comparison.lost,
            Some(after) if after.case_sha256 != before.case_sha256 => &mut comparison.redefined,
            Some(after) if after.outcome == before.outcome => {
                comparison.held += 1;
                continue;
            }
            // A success that became a refusal is a loss too: the case asks for the same thing.
            Some(after) if before.outcome.is_good() || after.outcome == Outcome::Failed => &mut comparison.regressed,
            Some(after) if after.outcome.is_good() => &mut comparison.improved,
            Some(_) => &mut comparison.changed,
        };
        list.push(id.to_string());
    }
    comparison.added = head.into_keys().map(str::to_string).collect();
    comparison.sources_changed = sources_changed;
    Ok(comparison)
}

fn sources_changed(base: &Value, head: &Value, sources: &[String]) -> Vec<String> {
    let Some(Value::Object(before)) = base.at(&["sources"]) else {
        return Vec::new();
    };
    let digest = |result: &Value, key: &str| result.at(&["sources", key, "source_json_sha256"]).cloned();
    before
        .keys()
        .filter(|key| sources.is_empty() || sources.contains(key))
        .filter(|key| digest(head, key).is_some_and(|after| Some(after) != digest(base, key)))
        .cloned()
        .collect()
}

fn rows<'a>(result: &'a Value, sources: &[String]) -> Result<BTreeMap<&'a str, Row<'a>>, String> {
    if result.text("contract") != Some(RESULT) {
        return Err(format!("contract is not {RESULT}"));
    }
    let mut rows = BTreeMap::new();
    for check in result.list("checks") {
        let id = check.text("id").ok_or("a check has no id")?;
        let field = |key: &str| check.text(key).ok_or_else(|| format!("{id} has no {key}"));
        let outcome = field("outcome")?;
        let row = Row {
            case_sha256: field("case_sha256")?,
            outcome: Outcome::from_name(outcome).ok_or_else(|| format!("{id} has unknown outcome {outcome}"))?,
        };
        let needs = check.list("sources");
        if needs.is_empty() {
            return Err(format!("{id} names no source"));
        }
        let asked = |s: &Value| sources.iter().any(|wanted| Some(wanted.as_str()) == s.as_str());
        if !sources.is_empty() && !needs.iter().all(asked) {
            continue;
        }
        if rows.insert(id, row).is_some() {
            return Err(format!("{id} is listed twice"));
        }
    }
    Ok(rows)
}

impl Comparison {
    pub fn holds(&self) -> bool {
        self.regressed.is_empty() && self.lost.is_empty() && self.redefined.is_empty()
    }

    pub fn to_json(&self) -> Value {
        object([
            ("contract", string("checkablelaw.benchmark-comparison/0.1")),
            ("holds", Value::Bool(self.holds())),
            ("held", Value::Integer(self.held as i64)),
            ("improved", strings(&self.improved)),
            ("regressed", strings(&self.regressed)),
            ("lost", strings(&self.lost)),
            ("redefined", strings(&self.redefined)),
            ("changed", strings(&self.changed)),
            ("added", strings(&self.added)),
            ("sources_changed", strings(&self.sources_changed)),
        ])
    }
}
