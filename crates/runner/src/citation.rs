//! Builds a citation in the VLRS shape from an answer, and reads a verification report as three
//! separate observations: the text's integrity, the article's identity and version support.

use crate::digest::{sha256, sha512};
use crate::json::{Value, object, string, strings};
use crate::run::{Outcome, Verdict};
use crate::suite::{Ask, Cited, Held};

const TEXT: [&str; 3] = ["document_fingerprint", "publisher_hash", "span_fingerprint"];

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

/// What a verification should find for one observation.
#[derive(Clone, Copy, PartialEq)]
pub enum Expected {
    Pass,
    Refusal,
    /// The checker can't judge this citation, and says so instead of passing or failing its text.
    Unsupported,
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Passed,
    Failed,
    /// Said to be unsupported, or not reported at all.
    Unchecked,
}

pub struct Report<'a>(pub &'a Value);

impl Report<'_> {
    fn stated(&self, check: &str) -> &'static str {
        let status = self
            .0
            .list("checks")
            .iter()
            .find(|c| c.text("check") == Some(check))
            .map(|c| c.text("status"));
        match status {
            Some(Some("passed")) => "passed",
            Some(Some("failed")) => "failed",
            Some(Some("not_supported")) => "not_supported",
            Some(_) => "unknown_status",
            None => "not_reported",
        }
    }

    fn status(&self, checks: &[&str]) -> Status {
        let stated: Vec<&str> = checks.iter().map(|c| self.stated(c)).collect();
        if stated.contains(&"failed") {
            Status::Failed
        } else if stated.iter().all(|s| *s == "passed") {
            Status::Passed
        } else {
            Status::Unchecked
        }
    }

    fn seen(&self, checks: &[&str]) -> String {
        checks
            .iter()
            .map(|c| format!("{c}={}", self.stated(c)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn text_integrity(&self, expected: Expected) -> Verdict {
        let verdict = if expected == Expected::Unsupported && TEXT.iter().any(|c| self.stated(c) == "passed") {
            Verdict::failed("text_judged_without_a_supported_version")
        } else {
            judge(self.status(&TEXT), expected)
        };
        verdict.seen(self.seen(&TEXT))
    }

    pub fn article_identity(&self, expected: Expected) -> Verdict {
        judge(self.status(&["xml_parent"]), expected).seen(self.seen(&["xml_parent"]))
    }

    /// The engine says `failed` for an edition it can't credit, so for an unsupported version both
    /// that and `not_supported` are the honest answer. Only a pass is wrong.
    pub fn version_support(&self, expected: Expected) -> Verdict {
        let verdict = match (self.status(&["edition"]), expected) {
            (Status::Failed, Expected::Unsupported) => Verdict::unsupported("version_not_supported"),
            (status, expected) => judge(status, expected),
        };
        verdict.seen(self.seen(&["edition"]))
    }

    pub fn verdict(&self, expected: Expected) -> Verdict {
        let (status, result) = match self.0.text("result") {
            Some("passed") => (Status::Passed, "passed"),
            Some("failed") => (Status::Failed, "failed"),
            Some("not_verified") => (Status::Unchecked, "not_verified"),
            _ => (Status::Unchecked, "unknown_result"),
        };
        let verdict = match (status, expected) {
            (Status::Failed, Expected::Unsupported) => Verdict::unsupported("version_not_supported"),
            (status, expected) => judge(status, expected),
        };
        verdict.seen(format!("result={result} {}", self.seen(&["windows_as_stated_now"])))
    }

    /// For the bytes of another edition under this label: refused, and because of the bytes.
    pub fn wrong_edition(&self, expected: Expected) -> Verdict {
        let verdict = self.verdict(expected);
        if verdict.outcome == Outcome::ExpectedRefusal && self.stated("document_fingerprint") != "failed" {
            return Verdict::failed("refused_for_another_reason").seen(self.seen(&["edition", "document_fingerprint"]));
        }
        verdict
    }
}

fn judge(status: Status, expected: Expected) -> Verdict {
    match (status, expected) {
        (Status::Passed, Expected::Pass) => Verdict::success(),
        (Status::Failed, Expected::Refusal) => Verdict::refused("forgery_refused"),
        (Status::Unchecked, _) => Verdict::unsupported("not_checked"),
        (Status::Failed, Expected::Pass) => Verdict::failed("true_citation_refused"),
        (Status::Passed, Expected::Refusal) => Verdict::failed("forgery_accepted"),
        (Status::Passed, Expected::Unsupported) => Verdict::failed("passed_without_support"),
        (Status::Failed, Expected::Unsupported) => Verdict::failed("unsupported_reported_as_bad_evidence"),
    }
}
