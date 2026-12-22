//! Runs the cases of a suite. Each case has a fixed list of checks, so a check that gave no outcome
//! shows up as missing and never drops out of the count.

use crate::citation::{self, Expected, Passage, Report};
use crate::compare::{Comparison, compare};
use crate::digest::{sha256, sha512};
use crate::implementation::{Call, Implementation, Operation, Reply};
use crate::json::{Value, object, string, strings};
use crate::suite::{Ask, Body, Case, Forgery, Held, LOOKUP_OUTCOMES, Question, Source, Suite};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

pub const RESULT: &str = "checkablelaw.benchmark-result/0.1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Success,
    ExpectedRefusal,
    Unsupported,
    Skipped,
    Failed,
}

impl Outcome {
    /// Each outcome with its name in the counts.
    const ALL: [(Outcome, &'static str); 5] = [
        (Outcome::Success, "passed"),
        (Outcome::ExpectedRefusal, "refused"),
        (Outcome::Unsupported, "unsupported"),
        (Outcome::Skipped, "skipped"),
        (Outcome::Failed, "failed"),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Outcome::Success => "success",
            Outcome::ExpectedRefusal => "expected_refusal",
            Outcome::Unsupported => "unsupported",
            Outcome::Skipped => "skipped",
            Outcome::Failed => "failed",
        }
    }

    pub fn from_name(name: &str) -> Option<Outcome> {
        Outcome::ALL
            .into_iter()
            .map(|(outcome, _)| outcome)
            .find(|outcome| outcome.name() == name)
    }

    /// The implementation did what the case asks. Unsupported and skipped never are.
    pub fn is_good(self) -> bool {
        matches!(self, Outcome::Success | Outcome::ExpectedRefusal)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    SourceConformance,
    EngineRetrieval,
    ExactQuotes,
    Editions,
}

impl Layer {
    const ALL: [Layer; 4] = [
        Layer::SourceConformance,
        Layer::EngineRetrieval,
        Layer::ExactQuotes,
        Layer::Editions,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Layer::SourceConformance => "source_conformance",
            Layer::EngineRetrieval => "engine_retrieval",
            Layer::ExactQuotes => "exact_quotes",
            Layer::Editions => "editions",
        }
    }
}

/// Layers this version has no cases for. They are reported so nobody reads them as passed.
const NOT_RUN: [&str; 2] = ["ai_response", "legal_review"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub outcome: Outcome,
    pub code: String,
    pub observed: Option<String>,
}

impl Verdict {
    fn new(outcome: Outcome, code: &str) -> Verdict {
        Verdict {
            outcome,
            code: code.to_string(),
            observed: None,
        }
    }

    pub fn success() -> Verdict {
        Verdict::new(Outcome::Success, "as_expected")
    }

    pub fn refused(code: &str) -> Verdict {
        Verdict::new(Outcome::ExpectedRefusal, code)
    }

    pub fn unsupported(code: &str) -> Verdict {
        Verdict::new(Outcome::Unsupported, code)
    }

    pub fn failed(code: &str) -> Verdict {
        Verdict::new(Outcome::Failed, code)
    }

    /// Keeps labels, numbers and codes. An implementation can answer anything, and a result must
    /// not carry law text or break the summary's Markdown.
    pub fn seen(mut self, observed: impl Into<String>) -> Verdict {
        let observed = observed.into();
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.:/@=+, ".contains(c);
        let kept = observed.len() <= 200 && observed.chars().all(plain);
        self.observed = Some(if kept {
            observed
        } else {
            "a value this result does not repeat".into()
        });
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// `<pack>/<case>/<check>`.
    pub id: String,
    pub check: String,
    pub kind: String,
    pub layer: Layer,
    pub sources: Vec<String>,
    pub case_sha256: String,
    pub outcome: Outcome,
    pub code: String,
    pub observed: Option<String>,
    pub known_issue: Option<String>,
}

pub struct Run {
    pub rows: Vec<Row>,
    pub missing: Vec<String>,
    missing_checks: Vec<(String, Layer)>,
    worse_than_base: bool,
    /// Who answered. The caller states it, since the runner can't tell a commit from a binary.
    pub tool: Value,
    /// Why replies were unusable. Can name local folders, so it's never part of the result.
    pub diagnostics: Vec<String>,
    pub synthetic: bool,
    suite: Value,
    sources: Value,
}

/// Why a case stopped before all its checks were made.
enum Stop {
    /// The checks still open get this verdict.
    Verdict(Verdict),
    /// The runner itself couldn't go on.
    Runner(String),
}

impl From<Verdict> for Stop {
    fn from(verdict: Verdict) -> Stop {
        Stop::Verdict(verdict)
    }
}

impl From<String> for Stop {
    fn from(error: String) -> Stop {
        Stop::Runner(error)
    }
}

type Findings = BTreeMap<String, Verdict>;

/// The checks on an answer that should be `found`.
const ANSWER: [(&str, Layer); 6] = [
    ("outcome", Layer::EngineRetrieval),
    ("jurisdiction-and-language", Layer::EngineRetrieval),
    ("unit-path", Layer::EngineRetrieval),
    ("edition", Layer::Editions),
    ("file-bytes", Layer::ExactQuotes),
    ("span-bytes", Layer::ExactQuotes),
];

const SIDE_BY_SIDE: [&str; 3] = ["outcome", "edition", "span-bytes"];

fn plan(case: &Case) -> Vec<(String, Layer)> {
    use Layer::*;
    let fixed: &[(&str, Layer)] = match &case.body {
        Body::Install => &[
            ("digest-pinned", SourceConformance),
            ("files-match", SourceConformance),
            ("pinned-digest", SourceConformance),
        ],
        Body::Found(_) => &ANSWER,
        Body::Refused { edition: Some(_), .. } => &[("outcome", EngineRetrieval), ("edition", Editions)],
        Body::Refused { edition: None, .. } => &[("outcome", EngineRetrieval)],
        Body::ModifiedBytes { .. } => &[
            ("changed-byte-refused", SourceConformance),
            ("rehashed-copy-refused", SourceConformance),
        ],
        Body::WrongEdition { .. } => &[("wrong-label-refused", Editions), ("citation-refused", Editions)],
        Body::SavedAnswer { .. } => &[("saved-answer", EngineRetrieval)],
        Body::Citation {
            forgery: Forgery::Relabelled(_),
            ..
        } => &[
            ("text-integrity", ExactQuotes),
            ("article-identity", EngineRetrieval),
            ("version-support", Editions),
            ("verdict", ExactQuotes),
            ("byte-only-text", ExactQuotes),
            ("byte-only-article-identity", EngineRetrieval),
        ],
        Body::Citation { .. } | Body::CitationNotHeld { .. } => &[
            ("text-integrity", ExactQuotes),
            ("article-identity", EngineRetrieval),
            ("version-support", Editions),
            ("verdict", ExactQuotes),
        ],
        Body::Mixed { .. } => &[("jurisdictions-kept-apart", EngineRetrieval)],
        Body::EvidenceLinks(_) => &[
            ("answer-to-edition", Editions),
            ("edition-to-file", Editions),
            ("file-to-digest", SourceConformance),
            ("span-in-file", ExactQuotes),
            ("publisher-url-live", SourceConformance),
        ],
        Body::Simultaneous { questions } => {
            let mut checks = Vec::new();
            for (source, _) in questions {
                for (check, layer) in ANSWER.iter().filter(|(check, _)| SIDE_BY_SIDE.contains(check)) {
                    checks.push((format!("{source}-{check}"), *layer));
                }
                for (other, _) in questions.iter().filter(|(other, _)| other != source) {
                    checks.push((format!("{source}-refuses-{other}"), EngineRetrieval));
                }
            }
            return checks;
        }
    };
    fixed.iter().map(|(check, layer)| (check.to_string(), *layer)).collect()
}

/// Runs every case, or with `only` the cases that need no other Source. An error means the run
/// itself couldn't be done; whatever an implementation does wrong is an outcome.
pub fn run(suite: &Suite, implementation: &dyn Implementation, only: &[String]) -> Result<Run, String> {
    if let Some(unknown) = only.iter().find(|key| !suite.sources.contains_key(*key)) {
        return Err(format!("the suite has no source {unknown}"));
    }
    let wanted = |case: &&Case| only.is_empty() || case.sources.iter().all(|s| only.contains(s));
    let selected: Vec<_> = suite
        .packs
        .iter()
        .map(|p| (p, p.cases.iter().filter(wanted).collect::<Vec<_>>()))
        .collect();
    let mut keys: Vec<&String> = selected
        .iter()
        .flat_map(|(_, cases)| cases)
        .flat_map(|c| &c.sources)
        .collect();
    keys.sort_unstable();
    keys.dedup();
    if keys.is_empty() {
        return Err("no case needs only these sources".into());
    }

    let mut session = Session {
        implementation,
        suite,
        scratch: Scratch::new()?,
        installed: BTreeMap::new(),
        diagnostics: Mutex::default(),
    };
    for key in &keys {
        let source = &suite.sources[*key];
        if source.is_pinned() {
            let reply = session.install(&scope(source), &source.package, &session.store(key));
            session.installed.insert(key.to_string(), reply);
        }
    }

    let mut rows = Vec::new();
    let mut missing_checks = Vec::new();
    for (pack, cases) in &selected {
        for case in cases {
            let mut findings = session.examine(case)?;
            for (check, layer) in plan(case) {
                let id = format!("{}/{}/{check}", pack.name, case.id);
                let Some(verdict) = findings.remove(&check) else {
                    missing_checks.push((id, layer));
                    continue;
                };
                let known = case.known_issues.iter().find(|(_, code)| *code == verdict.code);
                rows.push(Row {
                    id,
                    check,
                    kind: case.kind.clone(),
                    layer,
                    sources: case.sources.clone(),
                    case_sha256: case.sha256.clone(),
                    outcome: verdict.outcome,
                    known_issue: known
                        .filter(|_| verdict.outcome == Outcome::Failed)
                        .map(|(issue, _)| issue.clone()),
                    code: verdict.code,
                    observed: verdict.observed,
                });
            }
        }
    }

    let used: Vec<_> = selected
        .iter()
        .filter(|(_, cases)| !cases.is_empty())
        .map(|(pack, _)| *pack)
        .collect();
    let packs = used.iter().map(|p| {
        object([
            ("name", string(&p.name)),
            ("version", string(&p.version)),
            ("sha256", string(&p.sha256)),
            ("synthetic", Value::Bool(p.synthetic)),
        ])
    });
    Ok(Run {
        rows,
        missing: missing_checks.iter().map(|(id, _)| id.clone()).collect(),
        missing_checks,
        worse_than_base: false,
        tool: Value::Null,
        diagnostics: session.diagnostics.into_inner().unwrap_or_else(PoisonError::into_inner),
        synthetic: keys.iter().all(|key| suite.sources[*key].synthetic),
        suite: object([
            ("name", string(&suite.name)),
            ("version", string(&suite.version)),
            ("packs", Value::Array(packs.collect())),
        ]),
        sources: Value::Object(
            keys.iter()
                .map(|k| (k.to_string(), describe(&suite.sources[*k])))
                .collect(),
        ),
    })
}

fn describe(source: &Source) -> Value {
    let mut described = object([
        ("pinned_source_json_sha256", string(&source.pinned_sha256)),
        (
            "source_json_sha256",
            source.held.as_ref().map_or(Value::Null, |held| string(&held.sha256)),
        ),
    ]);
    if let Some(held) = &source.held {
        for key in ["jurisdiction", "language", "register", "package"] {
            described.insert(key, held.manifest.at(&[key]).cloned().unwrap_or(Value::Null));
        }
        described.insert("synthetic", Value::Bool(source.synthetic));
    }
    described
}

fn scope(source: &Source) -> String {
    format!("{}@{}", source.key, source.pinned_sha256)
}

impl Source {
    fn is_pinned(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.sha256 == self.pinned_sha256)
    }

    /// A file of the package, only when `source.json` lists it.
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.held.as_ref()?.listed(path)?;
        is_inside(path).then(|| fs::read(self.package.join(path)).ok())?
    }
}

fn is_inside(path: &str) -> bool {
    Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
}

struct Session<'a> {
    implementation: &'a dyn Implementation,
    suite: &'a Suite,
    scratch: Scratch,
    installed: BTreeMap<String, Reply>,
    diagnostics: Mutex<Vec<String>>,
}

impl Session<'_> {
    fn store(&self, key: &str) -> PathBuf {
        self.scratch.0.join(format!("store-{key}"))
    }

    fn call(&self, call: &Call) -> Reply {
        let reply = self.implementation.call(call);
        if let Reply::Refused { detail, .. } | Reply::Broken { detail } = &reply
            && !detail.is_empty()
        {
            let mut diagnostics = self.diagnostics.lock().unwrap_or_else(PoisonError::into_inner);
            diagnostics.push(format!("{} of {}: {detail}", call.operation.name(), call.scope));
        }
        reply
    }

    fn install(&self, scope: &str, package: &Path, store: &Path) -> Reply {
        self.call(&Call {
            operation: Operation::Install,
            scope,
            package: Some(package),
            store,
            request: None,
        })
    }

    fn ask(&self, operation: Operation, scope: &str, store: &Path, request: &Value) -> Result<Value, Verdict> {
        let answer = answered(self.call(&Call {
            operation,
            scope,
            package: None,
            store,
            request: Some(request),
        }))?;
        let outcome = answer.text("outcome").unwrap_or("none");
        if operation == Operation::Lookup && !LOOKUP_OUTCOMES.contains(&outcome) {
            return Err(Verdict::failed("no_lookup_outcome").seen(outcome));
        }
        Ok(answer)
    }

    /// Asks the store that holds only this Source.
    fn ask_source(&self, key: &str, operation: Operation, request: &Value) -> Result<Value, Verdict> {
        self.ask(operation, &scope(&self.suite.sources[key]), &self.store(key), request)
    }

    fn lookup(&self, key: &str, ask: &Ask) -> Result<Value, Verdict> {
        self.ask_source(
            key,
            Operation::Lookup,
            &ask.request(self.held(key).text("jurisdiction")),
        )
    }

    fn verify(&self, key: &str, citation: &Value) -> Result<Report, Verdict> {
        Report::read(&self.ask_source(key, Operation::VerifyCitation, citation)?)
    }

    /// Only for a Source `examine` has found present.
    fn held(&self, key: &str) -> &Held {
        self.suite.sources[key]
            .held
            .as_ref()
            .expect("examine stops at an absent package")
    }

    fn examine(&self, case: &Case) -> Result<Findings, String> {
        let mut findings = Findings::new();
        if case.sources.iter().any(|key| self.suite.sources[key].held.is_none()) {
            return Ok(findings);
        }
        let stop = match self.check(case, &mut findings) {
            Ok(()) => return Ok(findings),
            Err(Stop::Runner(error)) => return Err(format!("case {}: {error}", case.id)),
            Err(Stop::Verdict(verdict)) => verdict,
        };
        for (check, _) in plan(case) {
            findings.entry(check).or_insert_with(|| stop.clone());
        }
        Ok(findings)
    }

    fn check(&self, case: &Case, findings: &mut Findings) -> Result<(), Stop> {
        if case.sources.iter().any(|key| !self.suite.sources[key].is_pinned()) {
            return Err(Verdict::failed("source_is_not_the_pinned_one").into());
        }
        let key = case.sources[0].as_str();
        let source = &self.suite.sources[key];
        let held = self.held(key);
        let mut set = |check: &str, verdict: Verdict| {
            findings.insert(check.to_string(), verdict);
        };
        if matches!(case.body, Body::Install) {
            set("digest-pinned", Verdict::success().seen(&held.sha256));
            set("files-match", files_match(source, held));
        }
        if matches!(case.body, Body::EvidenceLinks(_)) {
            set(
                "publisher-url-live",
                Verdict::new(Outcome::Skipped, "needs_the_network"),
            );
        }
        for key in &case.sources {
            answered(self.installed[key].clone())?;
        }

        match &case.body {
            Body::Install => {
                let report = answered(self.installed[key].clone())?;
                let pinned = report.text("pinned_manifest").unwrap_or("none");
                let agrees = pinned == format!("sha256:{}", source.pinned_sha256);
                let verdict = if agrees {
                    Verdict::success()
                } else {
                    Verdict::failed("another_digest_reported")
                };
                set("pinned-digest", verdict.seen(pinned));
            }
            Body::Found(question) => {
                let answer = self.lookup(key, &question.ask)?;
                for (check, _) in ANSWER {
                    set(check, check_answer(source, held, question, &answer, check));
                }
            }
            Body::Refused { ask, outcome, edition } => {
                let answer = self.lookup(key, ask)?;
                let given = answer.text("outcome").unwrap_or("none");
                let refused = given == outcome;
                let verdict = if refused {
                    Verdict::refused(outcome)
                } else {
                    Verdict::failed("not_the_refusal")
                };
                set("outcome", verdict.seen(given));
                if let Some(edition) = edition {
                    let named = answer
                        .at(&["edition", "edition"])
                        .and_then(Value::as_str)
                        .unwrap_or("none");
                    set(
                        "edition",
                        equal(refused && named == edition, "another_edition").seen(named),
                    );
                }
            }
            Body::ModifiedBytes { file } => {
                let (changed, rehashed) = self.modified(source, held, file)?;
                set("changed-byte-refused", changed);
                set("rehashed-copy-refused", rehashed);
            }
            Body::WrongEdition { question, other_as_of } => {
                let (label, passage, failing) = self.wrong_edition(source, held, question, other_as_of)?;
                set("wrong-label-refused", label);
                let citation = citation::cite(held, &question.ask, &passage);
                let report = self.verify(key, &citation)?;
                set("citation-refused", report.whole(expect(held, &failing)));
            }
            Body::SavedAnswer { ask, answer_sha256 } => {
                let digest = sha256(self.lookup(key, ask)?.canonical().as_bytes());
                set(
                    "saved-answer",
                    equal(digest == *answer_sha256, "answer_changed").seen(digest),
                );
            }
            Body::Citation { question, forgery } => {
                let answer = self.expected_answer(source, held, question)?;
                let bytes = named_file(source, &answer)?;
                let mut passage = passage(&answer, &bytes)?;
                let mut ask = question.ask.clone();
                match forgery {
                    Forgery::None => {}
                    Forgery::Relabelled(article) => ask.article = article.clone(),
                    Forgery::ShortSpanOldHash => passage.end -= 1,
                    Forgery::ShortSpanRehashed => {
                        passage.end -= 1;
                        passage.span_sha256 = sha256(&bytes[passage.start..passage.end]);
                    }
                }
                let citation = citation::cite(held, &ask, &passage);
                if let Forgery::Relabelled(_) = forgery {
                    // What the citation claims, against the pack's own hashes.
                    let same = passage.file_sha256 == question.expect.file_sha256
                        && passage.span_sha256 == question.expect.span_sha256;
                    set("byte-only-text", equal(same, "bytes_differ"));
                    set(
                        "byte-only-article-identity",
                        Verdict::new(Outcome::Skipped, "bytes_alone_name_no_article"),
                    );
                }
                let failing: &[&str] = match forgery {
                    Forgery::None => &[],
                    Forgery::Relabelled(_) | Forgery::ShortSpanRehashed => &["xml_parent"],
                    Forgery::ShortSpanOldHash => &["span_fingerprint", "xml_parent"],
                };
                set_report(&mut set, &self.verify(key, &citation)?, expect(held, failing));
            }
            Body::CitationNotHeld { ask, cited } => {
                let passage = Passage::not_held(held, ask, cited).ok_or_else(|| Verdict::failed("work_not_listed"))?;
                let citation = citation::cite(held, ask, &passage);
                set_report(&mut set, &self.verify(key, &citation)?, Expected::Unsupported);
            }
            Body::Mixed { into_store, questions } => {
                set("jurisdictions-kept-apart", self.mixed(*into_store, questions)?);
            }
            Body::Simultaneous { questions } => {
                let answers: Vec<Result<Value, Verdict>> = std::thread::scope(|scope| {
                    let asked: Vec<_> = questions
                        .iter()
                        .map(|(key, q)| scope.spawn(move || self.lookup(key, &q.ask)))
                        .collect();
                    let failed = |_| Err(Verdict::failed("no_usable_reply"));
                    asked
                        .into_iter()
                        .map(|thread| thread.join().unwrap_or_else(failed))
                        .collect()
                });
                for ((key, question), answer) in questions.iter().zip(answers) {
                    for check in SIDE_BY_SIDE {
                        let verdict = match &answer {
                            Ok(answer) => {
                                check_answer(&self.suite.sources[key], self.held(key), question, answer, check)
                            }
                            Err(verdict) => verdict.clone(),
                        };
                        set(&format!("{key}-{check}"), verdict);
                    }
                    for (other, foreign) in questions.iter().filter(|(other, _)| other != key) {
                        let request = foreign.ask.request(self.held(other).text("jurisdiction"));
                        let verdict = match self.ask_source(key, Operation::Lookup, &request) {
                            Ok(answer) => match answer.text("outcome").unwrap_or("none") {
                                "work_not_in_package" => Verdict::refused("work_not_in_package"),
                                given => Verdict::failed("not_the_refusal").seen(given),
                            },
                            Err(verdict) => verdict,
                        };
                        set(&format!("{key}-refuses-{other}"), verdict);
                    }
                }
            }
            Body::EvidenceLinks(question) => {
                let answer = self.lookup(key, &question.ask)?;
                let label = answer
                    .at(&["edition", "edition"])
                    .and_then(Value::as_str)
                    .unwrap_or("none");
                let entry = held.edition(&question.ask.work, label);
                let is_held = entry.is_some_and(|e| e.at(&["held"]) == Some(&Value::Bool(true)));
                set(
                    "answer-to-edition",
                    equal(is_held, "edition_not_in_source_json").seen(label),
                );
                let path = answer
                    .at(&["provision", "file"])
                    .and_then(Value::as_str)
                    .unwrap_or("none");
                let file = entry.and_then(|e| e.at(&["file"]));
                let linked = file.and_then(|f| f.text("path")) == Some(path);
                set("edition-to-file", equal(linked, "another_file").seen(path));
                let bytes = source.read(path).unwrap_or_default();
                let stated = held.listed(path).and_then(|f| f.text("sha256")) == Some(sha256(&bytes).as_str())
                    && file.and_then(|f| f.text("publisher_sha512")) == Some(sha512(&bytes).as_str());
                set("file-to-digest", equal(stated, "bytes_differ_from_source_json"));
                set(
                    "span-in-file",
                    check_answer(source, held, question, &answer, "span-bytes"),
                );
            }
        }
        Ok(())
    }

    /// The answer to `question`, once every check on it holds. What rests on another answer proves
    /// nothing.
    fn expected_answer(&self, source: &Source, held: &Held, question: &Question) -> Result<Value, Verdict> {
        let answer = self.lookup(&source.key, &question.ask)?;
        let holds = |check| check_answer(source, held, question, &answer, check).outcome.is_good();
        if ANSWER.iter().all(|(check, _)| holds(check)) {
            Ok(answer)
        } else {
            Err(Verdict::failed("another_answer"))
        }
    }

    /// One changed byte, first under the old digests and then with every digest made to fit. The
    /// second is a consistent package, so only its pin gives it away.
    fn modified(&self, source: &Source, held: &Held, file: &str) -> Result<(Verdict, Verdict), Stop> {
        let mut bytes = source
            .read(file)
            .ok_or_else(|| Verdict::failed("file_not_in_package"))?;
        let middle = bytes.len() / 2;
        *bytes.get_mut(middle).ok_or_else(|| Verdict::failed("file_is_empty"))? ^= 1;
        let install = |change: &str, manifest: &[u8]| -> Result<Reply, String> {
            let dir = self.scratch.dir()?;
            let package = dir.join("package");
            copy_files(source, held, &package)?;
            write(&package.join(file), &bytes)?;
            write(&package.join("source.json"), manifest)?;
            Ok(self.install(
                &format!("{}+{change}:{file}", scope(source)),
                &package,
                &dir.join("store"),
            ))
        };
        let original = source.package.join("source.json");
        let original = fs::read(&original).map_err(|e| format!("{}: {e}", original.display()))?;
        let changed = match install("changed-byte", &original)? {
            Reply::Refused { code, .. } if code == "digest_mismatch" => Verdict::refused("digest_mismatch"),
            Reply::Refused { code, .. } => Verdict::failed("refused_for_another_reason").seen(code),
            Reply::Answered(_) => Verdict::failed("changed_bytes_accepted"),
            reply => answered(reply)
                .err()
                .unwrap_or_else(|| Verdict::failed("no_usable_reply")),
        };
        let mut manifest = held.manifest.clone();
        restate(&mut manifest, file, &sha256(&bytes), &sha512(&bytes));
        let manifest = manifest.pretty();
        let own = format!("sha256:{}", sha256(manifest.as_bytes()));
        let rehashed = match answered(install("rehashed", manifest.as_bytes())?) {
            Ok(report) => match report.text("pinned_manifest") {
                Some(pin) if pin == own => Verdict::refused("digest_is_not_the_pinned_one"),
                Some(pin) if pin == format!("sha256:{}", source.pinned_sha256) => {
                    Verdict::failed("changed_package_has_the_pinned_digest")
                }
                Some(pin) => Verdict::failed("another_digest_reported").seen(pin),
                None => Verdict::failed("no_digest_reported"),
            },
            Err(verdict) => verdict,
        };
        Ok((changed, rehashed))
    }

    /// The bytes of the edition in force on `other_as_of`, under the label of the expected one.
    /// Every hash fits those bytes, so only the reference for the label can tell. Also names the
    /// checks a citation of them must fail.
    fn wrong_edition(
        &self,
        source: &Source,
        held: &Held,
        question: &Question,
        other_as_of: &str,
    ) -> Result<(Verdict, Passage, Vec<&'static str>), Verdict> {
        let mut forged = self.expected_answer(source, held, question)?;
        let labelled = named_file(source, &forged)?;
        let other = self.lookup(
            &source.key,
            &Ask {
                as_of: other_as_of.to_string(),
                ..question.ask.clone()
            },
        )?;
        if other.text("outcome") != Some("found")
            || other.at(&["edition", "edition"]) == forged.at(&["edition", "edition"])
        {
            return Err(Verdict::failed("no_other_edition"));
        }
        forged.insert("provision", other.at(&["provision"]).cloned().unwrap_or(Value::Null));
        let bytes = named_file(source, &forged)?;
        let file = forged.at(&["provision", "file"]).and_then(Value::as_str).unwrap_or("");
        if held.listed(file).and_then(|f| f.text("sha256")) != Some(sha256(&bytes).as_str()) {
            return Err(Verdict::failed("bytes_differ_from_source_json"));
        }
        let caught = !check_answer(source, held, question, &forged, "file-bytes")
            .outcome
            .is_good();
        let label = if caught {
            Verdict::refused("wrong_label_refused")
        } else {
            Verdict::failed("wrong_label_accepted")
        };
        let passage = passage(&forged, &bytes)?;
        let mut failing = vec!["document_fingerprint", "publisher_hash"];
        // Two editions can have the same article at the same place, and then only the file differs.
        if labelled.get(passage.start..passage.end) != bytes.get(passage.start..passage.end) {
            failing.push("span_fingerprint");
        }
        if (passage.start, passage.end) != (question.expect.start, question.expect.end) {
            failing.push("xml_parent");
        }
        Ok((label, passage, failing))
    }

    /// One package holds one Source, so a mixed package must be refused at install and no answer
    /// from it counts. A store may also keep the Sources apart.
    fn mixed(&self, into_store: bool, questions: &[(String, Question)]) -> Result<Verdict, Stop> {
        let sources: Vec<&Source> = questions.iter().map(|(key, _)| &self.suite.sources[key]).collect();
        let dir = self.scratch.dir()?;
        let store = dir.join("store");
        let packages = if into_store {
            sources.iter().map(|s| s.package.clone()).collect()
        } else {
            let package = dir.join("mixed");
            self.merge(&sources, &package)?;
            vec![package]
        };
        let all: Vec<String> = sources.iter().map(|s| scope(s)).collect();
        let mut scope = String::new();
        for (n, package) in packages.iter().enumerate() {
            scope = match into_store {
                true => format!("one-store({})", all[..=n].join(",")),
                false => format!("one-package({})", all.join(",")),
            };
            let jurisdiction = |n: usize| self.held(&sources[n].key).text("jurisdiction");
            let mixes = !into_store || (0..n).any(|earlier| jurisdiction(earlier) != jurisdiction(n));
            match self.install(&scope, package, &store) {
                Reply::Refused { code, .. } if mixes && code.contains("jurisdiction") => {
                    return Ok(Verdict::refused(&code));
                }
                reply => answered(reply)?,
            };
        }

        let all: Vec<&Held> = sources.iter().map(|s| self.held(&s.key)).collect();
        // Every work asked under each other jurisdiction first, then under its own.
        let mut asks = Vec::new();
        for (key, question) in questions {
            let own = self.held(key).text("jurisdiction");
            let foreign = all.iter().map(|h| h.text("jurisdiction")).filter(|asked| *asked != own);
            asks.extend(foreign.map(|asked| (key, question, asked)));
        }
        asks.extend(
            questions
                .iter()
                .map(|(key, q)| (key, q, self.held(key).text("jurisdiction"))),
        );

        let (mut answered, mut broken) = (false, false);
        for (key, question, asked) in asks {
            let held = self.held(key);
            let is_own = asked == held.text("jurisdiction");
            let answer = match self.ask(Operation::Lookup, &scope, &store, &question.ask.request(asked)) {
                Ok(answer) => answer,
                Err(verdict) if into_store => return Err(verdict.into()),
                // The package was accepted, and no lookup can make up for that or undo an answer.
                Err(verdict) => {
                    broken |= verdict.outcome == Outcome::Failed;
                    continue;
                }
            };
            let outcome = answer.text("outcome").unwrap_or("none");
            if outcome == "found" {
                let source = &self.suite.sources[key];
                let holds = |check| check_answer(source, held, question, &answer, check).outcome.is_good();
                if is_own && ANSWER.iter().all(|(check, _)| holds(check)) {
                    answered = true;
                    continue;
                }
                let mut passage = ANSWER.iter().filter(|(check, _)| *check != "jurisdiction-and-language");
                let is_passage = passage.all(|(check, _)| holds(check));
                let verdict = misanswered(held, &all, &question.ask.work, &answer, is_passage);
                // A known issue can name this code, and it mustn't cover the broken lookup too.
                if broken && verdict.code == ANOTHER_JURISDICTION {
                    answered = true;
                    continue;
                }
                return Ok(verdict);
            }
            if is_own && into_store {
                return Ok(match outcome {
                    "work_not_in_package" => Verdict::failed("source_lost_from_store").seen(key),
                    _ => Verdict::failed("not_found").seen(outcome),
                });
            }
        }
        Ok(match (into_store, answered) {
            (true, _) => Verdict::success(),
            (false, true) => Verdict::failed("answered_instead_of_refused"),
            (false, false) => Verdict::failed("installed_instead_of_refused"),
        })
    }

    /// The first Source's package with the works and files of the others added. Each added work
    /// states its own jurisdiction, language and register, so an engine can see the conflict.
    fn merge(&self, sources: &[&Source], package: &Path) -> Result<(), String> {
        let first = self.held(&sources[0].key);
        let mut manifest = first.manifest.clone();
        let mut works = first.manifest.list("works").to_vec();
        let mut files = first.manifest.list("files").to_vec();
        // Later Sources are written first, so a file two packages both name is the first one's.
        for source in sources.iter().rev() {
            copy_files(source, self.held(&source.key), package)?;
        }
        for source in &sources[1..] {
            let held = self.held(&source.key);
            for work in held.manifest.list("works") {
                let mut work = work.clone();
                for key in ["jurisdiction", "language", "register"] {
                    work.insert(key, string(held.text(key)));
                }
                works.push(work);
            }
            for file in held.manifest.list("files") {
                if !files.iter().any(|f| f.text("path") == file.text("path")) {
                    files.push(file.clone());
                }
            }
        }
        files.sort_by(|a, b| a.text("path").cmp(&b.text("path")));
        manifest.insert("works", Value::Array(works));
        manifest.insert("files", Value::Array(files));
        write(&package.join("source.json"), manifest.pretty().as_bytes())
    }
}

/// The answer, or the verdict on a reply that has none.
fn answered(reply: Reply) -> Result<Value, Verdict> {
    match reply {
        Reply::Answered(answer) => Ok(answer),
        Reply::Unsupported { code } => Err(Verdict::unsupported(&code)),
        Reply::Refused { code, .. } => Err(Verdict::failed("refused").seen(code)),
        Reply::Broken { .. } => Err(Verdict::failed("no_usable_reply")),
    }
}

const ANOTHER_JURISDICTION: &str = "answered_as_another_jurisdiction";

/// What is wrong with an answer from a mixed package or store. Only the right passage under a
/// readable label of another Source's jurisdiction is `ANOTHER_JURISDICTION`.
fn misanswered(own: &Held, all: &[&Held], work: &str, answer: &Value, is_passage: bool) -> Verdict {
    let label = |key: &str| answer.text(key).unwrap_or("none");
    let (jurisdiction, language) = (label("jurisdiction"), label("language"));
    let is_language = (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
    let mut named = all.iter().filter(|h| h.text("jurisdiction") == jurisdiction).peekable();
    let code = if named.peek().is_none() || !is_language {
        "report_unusable"
    } else if !is_passage {
        "another_answer"
    } else if language != own.text("language") && !named.any(|h| h.text("language") == language) {
        "another_language"
    } else if jurisdiction != own.text("jurisdiction") {
        return Verdict::failed(ANOTHER_JURISDICTION).seen(format!("{work} found as {jurisdiction}"));
    } else if language != own.text("language") {
        "another_language"
    } else {
        "another_answer"
    };
    Verdict::failed(code).seen(format!("{work} jurisdiction={jurisdiction} language={language}"))
}

fn equal(holds: bool, otherwise: &str) -> Verdict {
    if holds {
        Verdict::success()
    } else {
        Verdict::failed(otherwise)
    }
}

/// A register without a VLRS annex can't be cited yet, so nothing about it can pass.
fn expect<'a>(held: &Held, failing: &'a [&'static str]) -> Expected<'a> {
    if citation::has_annex(held) {
        Expected::Failing(failing)
    } else {
        Expected::Unsupported
    }
}

fn set_report(set: &mut impl FnMut(&str, Verdict), report: &Report, expected: Expected) {
    set("text-integrity", report.text_integrity(expected));
    set("article-identity", report.article_identity(expected));
    set("version-support", report.version_support(expected));
    set("verdict", report.verdict(expected));
}

fn check_answer(source: &Source, held: &Held, question: &Question, answer: &Value, check: &str) -> Verdict {
    let outcome = answer.text("outcome").unwrap_or("none");
    if check == "outcome" {
        return equal(outcome == "found", "not_found").seen(outcome);
    }
    if outcome != "found" {
        return Verdict::failed("not_found");
    }
    let text = |path: &[&str]| answer.at(path).and_then(Value::as_str).unwrap_or("none");
    let expect = &question.expect;
    let bytes = || source.read(text(&["provision", "file"])).unwrap_or_default();
    match check {
        "jurisdiction-and-language" => {
            let given = (text(&["jurisdiction"]), text(&["language"]));
            equal(
                given == (held.text("jurisdiction"), held.text("language")),
                "another_jurisdiction_or_language",
            )
            .seen(format!("jurisdiction={} language={}", given.0, given.1))
        }
        "unit-path" => {
            let path = text(&["provision", "path"]);
            equal(path == expect.path, "another_unit").seen(path)
        }
        "edition" => {
            let edition = text(&["edition", "edition"]);
            equal(edition == expect.edition, "another_edition").seen(edition)
        }
        "file-bytes" => {
            let digest = sha256(&bytes());
            equal(digest == expect.file_sha256, "another_file").seen(digest)
        }
        "span-bytes" => {
            let at = |key: &str| answer.at(&["provision", "span", key]).and_then(Value::as_usize);
            let span = at("start").zip(at("end"));
            let bytes = bytes();
            let digest = span.and_then(|(start, end)| bytes.get(start..end)).map(sha256);
            let holds = span == Some((expect.start, expect.end)) && digest.as_ref() == Some(&expect.span_sha256);
            equal(holds, "another_passage").seen(digest.unwrap_or_else(|| "none".into()))
        }
        other => unreachable!("no check {other}"),
    }
}

fn named_file(source: &Source, answer: &Value) -> Result<Vec<u8>, Verdict> {
    let path = answer.at(&["provision", "file"]).and_then(Value::as_str).unwrap_or("");
    source.read(path).ok_or_else(|| Verdict::failed("file_not_in_package"))
}

fn passage(answer: &Value, bytes: &[u8]) -> Result<Passage, Verdict> {
    Passage::from_answer(answer, bytes).ok_or_else(|| Verdict::failed("answer_lacks_what_a_citation_needs"))
}

fn files_match(source: &Source, held: &Held) -> Verdict {
    let files = held.manifest.list("files");
    let differs = files.iter().find(|file| {
        let bytes = file.text("path").and_then(|path| source.read(path));
        bytes.is_none_or(|bytes| {
            file.at(&["size"]).and_then(Value::as_usize) != Some(bytes.len())
                || file.text("sha256") != Some(sha256(&bytes).as_str())
        })
    });
    match differs {
        _ if files.is_empty() => Verdict::failed("no_files_listed"),
        Some(file) => Verdict::failed("bytes_differ_from_source_json").seen(file.text("path").unwrap_or("none")),
        None => Verdict::success().seen(format!("{} files", files.len())),
    }
}

/// Makes every entry about `file` state these digests.
fn restate(value: &mut Value, file: &str, sha256: &str, sha512: &str) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| restate(item, file, sha256, sha512)),
        Value::Object(map) => {
            if map.get("path").and_then(Value::as_str) == Some(file) {
                for (key, digest) in [("sha256", sha256), ("publisher_sha512", sha512)] {
                    if let Some(stated) = map.get_mut(key) {
                        *stated = string(digest);
                    }
                }
            }
            map.values_mut().for_each(|item| restate(item, file, sha256, sha512));
        }
        _ => {}
    }
}

/// Every file `source.json` lists, without `source.json` itself.
fn copy_files(source: &Source, held: &Held, to: &Path) -> Result<(), String> {
    for file in held.manifest.list("files") {
        let path = file.text("path").unwrap_or("");
        let bytes = source
            .read(path)
            .ok_or_else(|| format!("source {} has no readable {path}", source.key))?;
        write(&to.join(path), &bytes)?;
    }
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(at)?;
    }
    fs::write(path, bytes).map_err(at)
}

/// A folder of this run's own, removed when it ends.
struct Scratch(PathBuf);

static NEXT: AtomicUsize = AtomicUsize::new(0);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("checkable-benchmark-{}-{n}", std::process::id()));
        fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Scratch(dir))
    }

    fn dir(&self) -> Result<PathBuf, String> {
        let dir = self.0.join(format!("case-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Run {
    /// Compares this run with `base`. A check only the base has becomes a missing one, in the layer
    /// the base gives it, so the counts can't shrink unseen.
    pub fn compare_with(&mut self, base: &Value, sources: &[String]) -> Result<Comparison, String> {
        let comparison = compare(base, &self.to_json(""), sources)?;
        for check in base.list("checks") {
            let id = check.text("id").unwrap_or("").to_string();
            if !comparison.lost.contains(&id) || self.missing.contains(&id) {
                continue;
            }
            let layer = Layer::ALL.into_iter().find(|l| Some(l.name()) == check.text("layer"));
            let layer = layer.ok_or_else(|| format!("the base: {id} has no known layer"))?;
            self.missing.push(id.clone());
            self.missing_checks.push((id, layer));
        }
        self.worse_than_base = !comparison.holds();
        Ok(comparison)
    }

    /// `worse_than_base` before anything else, then `failed` for a missing check or a failure no pack
    /// names, `nothing_passed` when no check gave evidence, `known_failures`, or `passed`.
    pub fn conclusion(&self) -> &'static str {
        let failed = || self.rows.iter().filter(|r| r.outcome == Outcome::Failed);
        if self.worse_than_base {
            "worse_than_base"
        } else if !self.missing.is_empty() || failed().any(|r| r.known_issue.is_none()) {
            "failed"
        } else if !self.rows.iter().any(|r| r.outcome.is_good()) {
            "nothing_passed"
        } else if failed().next().is_some() {
            "known_failures"
        } else {
            "passed"
        }
    }

    /// Counts over the checks `wanted` accepts, by check id and layer.
    pub fn counts(&self, wanted: impl Fn(&str, Layer) -> bool) -> Value {
        let rows: Vec<&Row> = self.rows.iter().filter(|r| wanted(&r.id, r.layer)).collect();
        let missing = self
            .missing_checks
            .iter()
            .filter(|(id, layer)| wanted(id, *layer))
            .count();
        let number = |n: usize| Value::Integer(n as i64);
        let mut counts = object([
            ("total", number(rows.len() + missing)),
            ("missing", number(missing)),
            (
                "known_failures",
                number(rows.iter().filter(|r| r.known_issue.is_some()).count()),
            ),
        ]);
        for (outcome, name) in Outcome::ALL {
            counts.insert(name, number(rows.iter().filter(|r| r.outcome == outcome).count()));
        }
        counts
    }

    pub fn layers(&self) -> Value {
        let mut layers = object([]);
        for layer in Layer::ALL {
            let counts = self.counts(|_, l| l == layer);
            let status = if counts.at(&["total"]) == Some(&Value::Integer(0)) {
                "not_run"
            } else {
                "run"
            };
            layers.insert(layer.name(), object([("status", string(status)), ("counts", counts)]));
        }
        for layer in NOT_RUN {
            let counts = self.counts(|_, _| false);
            layers.insert(layer, object([("status", string("not_run")), ("counts", counts)]));
        }
        layers
    }

    /// Text, article and version apart, over the citation cases.
    pub fn citation_dimensions(&self) -> Value {
        let dimensions = ["text-integrity", "article-identity", "version-support"];
        let counted = dimensions.map(|check| {
            let counts = self.counts(|id, _| id.rsplit('/').next() == Some(check));
            (check.replace('-', "_"), counts)
        });
        Value::Object(counted.into_iter().collect())
    }

    /// Everything here follows from the inputs, apart from `date`.
    pub fn to_json(&self, date: &str) -> Value {
        let checks: Vec<Value> = self.rows.iter().map(Row::to_json).collect();
        let outcomes = Value::Array(checks.clone()).canonical();
        object([
            ("contract", string(RESULT)),
            ("notice", string(self.notice())),
            ("synthetic", Value::Bool(self.synthetic)),
            ("date", string(date)),
            ("varies_between_runs", Value::Array(vec![string("date")])),
            ("suite", self.suite.clone()),
            ("sources", self.sources.clone()),
            ("tool", self.tool.clone()),
            (
                "environment",
                object([
                    ("os", string(std::env::consts::OS)),
                    ("arch", string(std::env::consts::ARCH)),
                    (
                        "runner",
                        string(concat!("checkable-benchmark ", env!("CARGO_PKG_VERSION"))),
                    ),
                    ("runner_rustc", string(env!("BENCHMARK_RUSTC"))),
                ]),
            ),
            ("conclusion", string(self.conclusion())),
            ("counts", self.counts(|_, _| true)),
            ("layers", self.layers()),
            ("citation_dimensions", self.citation_dimensions()),
            ("missing", strings(&self.missing)),
            ("outcomes_sha256", string(sha256(outcomes.as_bytes()))),
            ("checks", Value::Array(checks)),
        ])
    }

    pub fn notice(&self) -> &'static str {
        if self.synthetic {
            "SYNTHETIC: every Source in this run was invented. It says nothing about real law."
        } else {
            "Evidence checks on Sources. It is no legal verdict and gives no Verified status."
        }
    }
}

impl Row {
    fn to_json(&self) -> Value {
        let optional = |text: &Option<String>| text.as_ref().map_or(Value::Null, string);
        object([
            ("id", string(&self.id)),
            ("kind", string(&self.kind)),
            ("layer", string(self.layer.name())),
            ("sources", strings(&self.sources)),
            ("case_sha256", string(&self.case_sha256)),
            ("outcome", string(self.outcome.name())),
            ("code", string(&self.code)),
            ("observed", optional(&self.observed)),
            ("known_issue", optional(&self.known_issue)),
        ])
    }
}
