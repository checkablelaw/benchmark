//! Builds a citation in the VLRS shape from an answer, and reads a verification report as three
//! separate observations: the text's integrity, the article's identity and version support.

use crate::digest::{sha256, sha512};
use crate::json::{Value, object, string, strings};
use crate::run::{Outcome, Verdict};
use crate::suite::{Ask, Cited, Held};
use std::collections::BTreeMap;

const TEXT: [&str; 3] = ["document_fingerprint", "publisher_hash", "span_fingerprint"];

/// The checks every report has.
const CHECKS: [&str; 6] = [
    "edition",
    "document_fingerprint",
    "publisher_hash",
    "span_fingerprint",
    "xml_parent",
    "windows_as_stated_now",
];

/// The check a report has only when a withdrawn edition was passed over.
const WITHDRAWN: &str = "withdrawn_passed_over";

/// The register facts VLRS states in its annex for the Netherlands. No other jurisdiction whose
/// Sources run here has an annex, CELLAR included.
struct Annex {
    jurisdiction: &'static str,
    package_register: &'static str,
    repository: &'static str,
    authentic_in: [&'static str; 3],
}

const NL: Annex = Annex {
    jurisdiction: "nl",
    package_register: "BWB",
    repository: "https://repository.officiele-overheidspublicaties.nl/bwb",
    authentic_in: ["Staatsblad", "Staatscourant", "Tractatenblad"],
};

fn annex(held: &Held) -> Option<&'static Annex> {
    (held.text("jurisdiction") == NL.jurisdiction && held.text("register") == NL.package_register).then_some(&NL)
}

pub fn has_annex(held: &Held) -> bool {
    annex(held).is_some()
}

/// The bytes a citation points at, and the edition it says they are.
#[derive(Clone)]
pub struct Passage {
    pub edition: String,
    /// The edition's `in_force` and `shown` windows, as the package states them.
    pub windows: Value,
    pub withdrawn: Vec<String>,
    pub as_known_on: String,
    pub start: usize,
    pub end: usize,
    pub file_sha256: String,
    pub publisher_sha512: String,
    pub span_sha256: String,
}

impl Passage {
    /// From a found answer and the bytes of the file it names.
    pub fn from_answer(answer: &Value, bytes: &[u8]) -> Option<Passage> {
        let at = |key: &str| answer.at(&["provision", "span", key]).and_then(Value::as_usize);
        let (start, end) = (at("start")?, at("end")?);
        let mut withdrawn: Vec<String> = answer
            .list("withdrawn_editions")
            .iter()
            .filter_map(|e| e.text("edition"))
            .map(str::to_string)
            .collect();
        withdrawn.sort_unstable();
        Some(Passage {
            edition: answer.at(&["edition", "edition"])?.as_str()?.to_string(),
            windows: answer.at(&["edition"])?.clone(),
            withdrawn,
            as_known_on: day(answer.at(&["knowledge", "as_known_on"])?.as_str()?)?,
            start,
            end,
            file_sha256: sha256(bytes),
            publisher_sha512: sha512(bytes),
            span_sha256: sha256(bytes.get(start..end)?),
        })
    }

    /// From references alone, for an edition whose file the package doesn't hold.
    pub fn not_held(held: &Held, ask: &Ask, cited: &Cited) -> Option<Passage> {
        let generated_at = held
            .work(&ask.work)?
            .at(&["publisher_manifest", "generated_at"])?
            .as_str()?;
        Some(Passage {
            edition: cited.edition.clone(),
            windows: held.edition(&ask.work, &cited.edition).cloned().unwrap_or(Value::Null),
            withdrawn: Vec::new(),
            as_known_on: ask.as_known_on.clone().or_else(|| day(generated_at))?,
            start: cited.start,
            end: cited.end,
            file_sha256: cited.file_sha256.clone(),
            publisher_sha512: cited.publisher_sha512.clone(),
            span_sha256: cited.span_sha256.clone(),
        })
    }
}

/// The calendar day of a stamp. BWB stamps carry Amsterdam's own offset, so this is the Amsterdam
/// day VLRS asks for.
fn day(stamp: &str) -> Option<String> {
    stamp.get(..10).map(str::to_string)
}

/// Without an annex the citation keeps the shape and leaves out what only an annex can state.
pub fn cite(held: &Held, ask: &Ask, passage: &Passage) -> Value {
    let fingerprint = |hex: &str| string(format!("sha256:{hex}"));
    let mut unit = object([("kind", string("artikel")), ("number", string(&ask.article))]);
    if let Some(paragraph) = &ask.paragraph {
        unit.insert("paragraph", string(paragraph));
    }
    let mut citation = object([
        ("register", string(held.text("register").to_lowercase())),
        ("jurisdiction", string(held.text("jurisdiction"))),
        ("regulation", string(&ask.work)),
        ("rendition", string(&passage.edition)),
        ("unit", unit),
        ("fingerprint", fingerprint(&passage.file_sha256)),
        (
            "publisher_hash",
            object([
                ("algorithm", string("sha512")),
                ("value", string(&passage.publisher_sha512)),
            ]),
        ),
        (
            "span",
            object([
                ("start", Value::Integer(passage.start as i64)),
                ("end", Value::Integer(passage.end as i64)),
                ("fingerprint", fingerprint(&passage.span_sha256)),
            ]),
        ),
        ("as_of", string(&ask.as_of)),
        ("as_known_on", string(&passage.as_known_on)),
        ("basis", string("mechanical")),
    ]);
    for window in ["in_force", "shown"] {
        if let Some(stated) = passage.windows.at(&[window]) {
            citation.insert(window, stated.clone());
        }
    }
    let mut caveats = Vec::new();
    if !passage.withdrawn.is_empty() {
        caveats.push(object([
            ("kind", string("withdrawn_passed_over")),
            ("renditions", strings(&passage.withdrawn)),
        ]));
    }
    let read_on = held
        .work(&ask.work)
        .and_then(|w| w.at(&["publisher_manifest", "retrieved"])?.as_str());
    if let Some(read_on) = read_on.filter(|read_on| passage.as_known_on.as_str() < *read_on) {
        caveats.push(object([
            ("kind", string("windows_as_stated_now")),
            ("manifest_read_on", string(read_on)),
        ]));
    }
    if let Some(annex) = annex(held) {
        let (work, edition) = (&ask.work, &passage.edition);
        let url = format!("{}/{work}/{edition}/xml/{work}_{edition}.xml", annex.repository);
        citation.insert("publisher_url", string(url));
        if passage.windows.text("publication_status") == Some("consolidation") {
            let authentic_in = annex.authentic_in.into_iter().map(string).collect();
            caveats.push(object([
                ("kind", string("not_authentic")),
                ("authentic_in", Value::Array(authentic_in)),
            ]));
        }
    }
    if !caveats.is_empty() {
        citation.insert("caveats", Value::Array(caveats));
    }
    citation
}

/// What a right verification says about each check of a citation.
#[derive(Clone, Copy, PartialEq)]
pub enum Expected<'a> {
    /// These checks fail and every other one passes. A true citation has none.
    Failing(&'a [&'static str]),
    /// The checker can't judge this citation, and says so instead of passing or failing its text.
    Unsupported,
}

/// A verification report whose checks and result agree.
pub struct Report {
    statuses: BTreeMap<&'static str, &'static str>,
    result: &'static str,
}

impl Report {
    /// Every check once with a known status, and the result those statuses give. Any other report
    /// says two things at once or leaves something out, so none of it counts.
    pub fn read(report: &Value) -> Result<Report, Verdict> {
        let unusable = |why: &str| Verdict::failed("report_unusable").seen(why);
        let mut statuses = BTreeMap::new();
        for entry in report.list("checks") {
            let named = |known: &[&'static str], key: &str| known.iter().copied().find(|k| entry.text(key) == Some(k));
            let check = named(&CHECKS, "check").or_else(|| named(&[WITHDRAWN], "check"));
            let check = check.ok_or_else(|| unusable("an unknown check"))?;
            let status = named(&["passed", "failed", "not_supported"], "status");
            let status = status.ok_or_else(|| unusable(&format!("an unknown status for {check}")))?;
            if statuses.insert(check, status).is_some() {
                return Err(unusable(&format!("{check} twice")));
            }
        }
        if let Some(absent) = CHECKS.iter().find(|check| !statuses.contains_key(*check)) {
            return Err(unusable(&format!("no {absent}")));
        }
        let result = if statuses.values().all(|s| *s == "passed") {
            "passed"
        } else if statuses.values().any(|s| *s == "failed") {
            "failed"
        } else {
            "not_verified"
        };
        if report.text("result") != Some(result) {
            return Err(unusable(&format!("another result than its checks give, {result}")));
        }
        Ok(Report { statuses, result })
    }

    fn seen(&self, checks: &[&str]) -> String {
        checks
            .iter()
            .map(|c| format!("{c}={}", self.statuses[c]))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Good only when each of `checks` has exactly the status it should have.
    fn judge(&self, checks: &[&str], expected: Expected) -> Verdict {
        let (mut refused, mut unchecked, mut no_version) = (false, false, false);
        for check in checks {
            match (self.statuses[check], expected) {
                ("not_supported", _) => unchecked = true,
                ("passed", Expected::Unsupported) => return Verdict::failed("passed_without_support"),
                // The engine says `failed` for an edition it can't credit.
                (_, Expected::Unsupported) if *check == "edition" => no_version = true,
                (_, Expected::Unsupported) => return Verdict::failed("unsupported_reported_as_bad_evidence"),
                ("passed", Expected::Failing(failing)) if failing.contains(check) => {
                    return Verdict::failed("forgery_accepted");
                }
                ("passed", _) => {}
                (_, Expected::Failing([])) => return Verdict::failed("true_citation_refused"),
                (_, Expected::Failing(failing)) if !failing.contains(check) => {
                    return Verdict::failed("refused_for_another_reason");
                }
                _ => refused = true,
            }
        }
        if no_version {
            Verdict::unsupported("version_not_supported")
        } else if unchecked {
            Verdict::unsupported("not_checked")
        } else if refused {
            Verdict::refused("forgery_refused")
        } else {
            Verdict::success()
        }
    }

    pub fn text_integrity(&self, expected: Expected) -> Verdict {
        self.judge(&TEXT, expected).seen(self.seen(&TEXT))
    }

    pub fn article_identity(&self, expected: Expected) -> Verdict {
        let checks = ["xml_parent"];
        self.judge(&checks, expected).seen(self.seen(&checks))
    }

    pub fn version_support(&self, expected: Expected) -> Verdict {
        let checks = ["edition"];
        self.judge(&checks, expected).seen(self.seen(&checks))
    }

    /// The result, with the checks no other observation reads.
    pub fn verdict(&self, expected: Expected) -> Verdict {
        let mut checks = vec!["windows_as_stated_now"];
        if self.statuses.contains_key(WITHDRAWN) {
            checks.push(WITHDRAWN);
        }
        let rest = self.judge(&checks, expected);
        let verdict = match (self.result, expected) {
            _ if rest.outcome == Outcome::Failed => rest,
            ("failed", Expected::Unsupported) => Verdict::unsupported("version_not_supported"),
            _ if !rest.outcome.is_good() => rest,
            ("not_verified", _) => Verdict::unsupported("not_checked"),
            ("passed", Expected::Failing([])) => Verdict::success(),
            ("passed", _) => Verdict::failed("forgery_accepted"),
            (_, Expected::Failing([])) => Verdict::failed("true_citation_refused"),
            _ => Verdict::refused("forgery_refused"),
        };
        verdict.seen(format!("result={} {}", self.result, self.seen(&checks)))
    }

    /// One verdict over every check: the first that is wrong, else the first that isn't judged,
    /// else the report's own.
    pub fn whole(&self, expected: Expected) -> Verdict {
        let verdicts = [
            self.verdict(expected),
            self.text_integrity(expected),
            self.article_identity(expected),
            self.version_support(expected),
        ];
        let first = [Outcome::Failed, Outcome::Unsupported]
            .into_iter()
            .find_map(|outcome| verdicts.iter().position(|v| v.outcome == outcome));
        verdicts[first.unwrap_or(0)].clone()
    }
}
