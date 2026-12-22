//! Suites and case packs. A pack names packages, references and hashes, never text: any field this
//! file doesn't know is refused.

use crate::digest::sha256;
use crate::json::{self, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const SUITE: &str = "checkablelaw.benchmark-suite/0.1";
const PACK: &str = "checkablelaw.benchmark-pack/0.1";
const MANIFEST: &str = "checkablelaw.source-manifest/0.1";
const LONGEST_STRING: usize = 200;

/// The outcomes a `checkablelaw.lookup-response/0.1` can have.
pub const LOOKUP_OUTCOMES: [&str; 13] = [
    "found",
    "absent_in_edition",
    "ambiguous_in_edition",
    "not_indexed",
    "edition_not_held",
    "not_observed",
    "unsupported_format",
    "outside_coverage",
    "not_confirmed",
    "not_shown",
    "outside_knowledge",
    "work_not_in_package",
    "invalid_request",
];

pub struct Suite {
    pub name: String,
    pub version: String,
    pub packs: Vec<Pack>,
    pub sources: BTreeMap<String, Source>,
}

pub struct Pack {
    pub name: String,
    pub version: String,
    pub sha256: String,
    pub synthetic: bool,
    pub cases: Vec<Case>,
}

pub struct Source {
    pub key: String,
    pub package: PathBuf,
    pub pinned_sha256: String,
    /// What the packs say, and the package too when it's there.
    pub synthetic: bool,
    /// `None` when the package isn't there.
    pub held: Option<Held>,
}

/// A package's `source.json`, as read from disk.
pub struct Held {
    pub sha256: String,
    pub manifest: Value,
}

pub struct Case {
    pub id: String,
    pub kind: String,
    pub sources: Vec<String>,
    pub known_issues: Vec<(String, String)>,
    /// Over the case without its title and known issues, so a result shows when a case asks
    /// something else under the same id.
    pub sha256: String,
    pub body: Body,
}

pub enum Body {
    Install,
    Found(Question),
    Refused {
        ask: Ask,
        outcome: String,
        edition: Option<String>,
    },
    ModifiedBytes {
        file: String,
    },
    WrongEdition {
        question: Question,
        other_as_of: String,
    },
    SavedAnswer {
        ask: Ask,
        answer_sha256: String,
    },
    Citation {
        question: Question,
        forgery: Forgery,
    },
    CitationNotHeld {
        ask: Ask,
        cited: Cited,
    },
    Mixed {
        into_store: bool,
        questions: Vec<(String, Question)>,
    },
    Simultaneous {
        questions: Vec<(String, Question)>,
    },
    EvidenceLinks(Question),
}

#[derive(Clone, PartialEq)]
pub enum Forgery {
    None,
    Relabelled(String),
    ShortSpanRehashed,
    ShortSpanOldHash,
}

#[derive(Clone)]
pub struct Ask {
    pub work: String,
    pub article: String,
    pub paragraph: Option<String>,
    pub path: Option<String>,
    pub as_of: String,
    pub as_known_on: Option<String>,
}

#[derive(Clone)]
pub struct Question {
    pub ask: Ask,
    pub expect: Reference,
}

/// Where the right answer is, and what its bytes hash to.
#[derive(Clone)]
pub struct Reference {
    pub edition: String,
    pub path: String,
    pub start: usize,
    pub end: usize,
    pub file_sha256: String,
    pub span_sha256: String,
}

pub struct Cited {
    pub edition: String,
    pub start: usize,
    pub end: usize,
    pub file_sha256: String,
    pub publisher_sha512: String,
    pub span_sha256: String,
}

impl Suite {
    /// `packages` replaces the package folder of the sources it names.
    pub fn load(path: &Path, packages: &[(String, PathBuf)]) -> Result<Suite, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let suite = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        fields(&suite, &["contract", "name", "version", "packs"], &[])?;
        contract(&suite, SUITE)?;
        let mut loaded = Suite {
            name: identifier(&suite, "name")?,
            version: required(&suite, "version")?,
            packs: Vec::new(),
            sources: BTreeMap::new(),
        };
        let base = path.parent().unwrap_or(Path::new("."));
        for pack in suite.list("packs") {
            let name = pack.as_str().filter(|name| name.len() <= LONGEST_STRING);
            let file = base.join(name.ok_or("packs is a list of file names")?);
            loaded
                .add(&file, packages)
                .map_err(|e| format!("{}: {e}", file.display()))?;
        }
        if loaded.packs.is_empty() {
            return Err("the suite names no pack".into());
        }
        for (key, _) in packages {
            if !loaded.sources.contains_key(key) {
                return Err(format!("no pack has a source {key}"));
            }
        }
        Ok(loaded)
    }

    fn add(&mut self, file: &Path, packages: &[(String, PathBuf)]) -> Result<(), String> {
        let bytes = fs::read(file).map_err(|e| e.to_string())?;
        let pack = json::parse(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)?;
        fields(
            &pack,
            &["contract", "name", "version", "synthetic", "sources", "cases"],
            &["notice"],
        )?;
        contract(&pack, PACK)?;
        if pack.at(&["notice"]).is_some() {
            required(&pack, "notice")?;
        }
        let Some(Value::Bool(synthetic)) = pack.at(&["synthetic"]) else {
            return Err("synthetic must be true or false".into());
        };
        let name = identifier(&pack, "name")?;
        if self.packs.iter().any(|p| p.name == name) {
            return Err(format!("the suite names pack {name} twice"));
        }
        let Some(Value::Object(sources)) = pack.at(&["sources"]) else {
            return Err("sources is an object".into());
        };
        for (key, source) in sources {
            if !is_plain(key) {
                return Err(format!("source key {key:?} has a character an id can't have"));
            }
            fields(source, &["package", "source_json_sha256"], &[])?;
            let folder = packages.iter().find(|(k, _)| k == key).map(|(_, dir)| dir.clone());
            let package = match folder {
                Some(dir) => dir,
                None => file
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join(required(source, "package")?),
            };
            let pinned_sha256 = digest(source, "source_json_sha256", 64)?;
            if let Some(earlier) = self.sources.get(key)
                && (earlier.pinned_sha256 != pinned_sha256
                    || earlier.synthetic != *synthetic
                    || !is_same_folder(&earlier.package, &package))
            {
                return Err(format!(
                    "another pack gives source {key} another package, digest or synthetic flag"
                ));
            }
            let held = Held::read(&package)?;
            if let Some(held) = &held
                && *synthetic != (held.manifest.at(&["synthetic"]) == Some(&Value::Bool(true)))
            {
                return Err(format!(
                    "the pack and the package of source {key} don't agree on synthetic"
                ));
            }
            let source = Source {
                key: key.clone(),
                package,
                pinned_sha256,
                synthetic: *synthetic,
                held,
            };
            self.sources.insert(key.clone(), source);
        }
        let mut cases = Vec::new();
        let mut ids = BTreeSet::new();
        for case in pack.list("cases") {
            let id = case.text("id").unwrap_or("without an id").to_string();
            let case = Case::read(case).map_err(|e| format!("case {id}: {e}"))?;
            if let Some(unknown) = case.sources.iter().find(|s| !sources.contains_key(*s)) {
                return Err(format!("case {id}: the pack has no source {unknown}"));
            }
            if !ids.insert(id.clone()) {
                return Err(format!("case {id} is listed twice"));
            }
            cases.push(case);
        }
        if cases.is_empty() {
            return Err("the pack has no cases".into());
        }
        self.packs.push(Pack {
            name,
            version: required(&pack, "version")?,
            sha256: sha256(&bytes),
            synthetic: *synthetic,
            cases,
        });
        Ok(())
    }
}

impl Held {
    fn read(package: &Path) -> Result<Option<Held>, String> {
        let file = package.join("source.json");
        let bytes = match fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        let manifest = std::str::from_utf8(&bytes)
            .map_err(|e| e.to_string())
            .and_then(json::parse)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        contract(&manifest, MANIFEST)?;
        Ok(Some(Held {
            sha256: sha256(&bytes),
            manifest,
        }))
    }

    pub fn text(&self, key: &str) -> &str {
        self.manifest.text(key).unwrap_or("")
    }

    pub fn work(&self, work: &str) -> Option<&Value> {
        self.manifest
            .list("works")
            .iter()
            .find(|w| w.text("work") == Some(work))
    }

    /// The entry of `label`, the held one first when the package lists the label more than once.
    pub fn edition(&self, work: &str, label: &str) -> Option<&Value> {
        let labelled = || self.work(work).into_iter().flat_map(|w| w.list("editions"));
        let mut entries = labelled().filter(|e| e.text("edition") == Some(label));
        entries
            .clone()
            .find(|e| e.at(&["held"]) == Some(&Value::Bool(true)))
            .or_else(|| entries.next())
    }

    pub fn listed(&self, path: &str) -> Option<&Value> {
        self.manifest
            .list("files")
            .iter()
            .find(|f| f.text("path") == Some(path))
    }
}

impl Case {
    fn read(case: &Value) -> Result<Case, String> {
        let kind = required(case, "kind")?;
        let (needed, forgery): (&[&str], _) = match kind.as_str() {
            "install" => (&["source"], Forgery::None),
            "modified_bytes" => (&["source", "file"], Forgery::None),
            "wrong_edition" => (&["source", "ask", "expect", "other_as_of"], Forgery::None),
            "saved_answer_replay" => (&["source", "ask", "answer_sha256"], Forgery::None),
            "citation_relabelled" => (
                &["source", "ask", "expect", "relabel_as"],
                Forgery::Relabelled(required(case, "relabel_as")?),
            ),
            "citation_short_span_rehashed" => (&["source", "ask", "expect"], Forgery::ShortSpanRehashed),
            "citation_short_span_old_hash" => (&["source", "ask", "expect"], Forgery::ShortSpanOldHash),
            "citation_edition_not_held" => (&["source", "ask", "cited"], Forgery::None),
            "mixed_jurisdiction" => (&["into", "questions"], Forgery::None),
            "simultaneous_sources" => (&["questions"], Forgery::None),
            "dated_lookup" | "missing_edition" | "absent_unit" | "outside_coverage" | "refused_lookup"
            | "citation_original" | "evidence_links" => (&["source", "ask", "expect"], Forgery::None),
            other => return Err(format!("unknown kind {other}")),
        };
        fields(case, &[&["id", "kind", "title"], needed].concat(), &["known_issues"])?;
        let question = || Question::read(case);
        let body = match kind.as_str() {
            "install" => Body::Install,
            "dated_lookup" => Body::Found(question()?),
            "missing_edition" => refused(case, &["edition_not_held"])?,
            "absent_unit" => refused(case, &["absent_in_edition"])?,
            "outside_coverage" => refused(case, &["outside_coverage"])?,
            "refused_lookup" => refused(case, &[])?,
            "modified_bytes" => Body::ModifiedBytes {
                file: required(case, "file")?,
            },
            "wrong_edition" => Body::WrongEdition {
                question: question()?,
                other_as_of: required(case, "other_as_of")?,
            },
            "saved_answer_replay" => Body::SavedAnswer {
                ask: Ask::read(case)?,
                answer_sha256: digest(case, "answer_sha256", 64)?,
            },
            "citation_edition_not_held" => Body::CitationNotHeld {
                ask: Ask::read(case)?,
                cited: Cited::read(case.at(&["cited"]))?,
            },
            "mixed_jurisdiction" => Body::Mixed {
                into_store: match case.text("into") {
                    Some("store") => true,
                    Some("package") => false,
                    _ => return Err("into is package or store".into()),
                },
                questions: questions(case)?,
            },
            "simultaneous_sources" => Body::Simultaneous {
                questions: questions(case)?,
            },
            "evidence_links" => Body::EvidenceLinks(question()?),
            _ => Body::Citation {
                question: question()?,
                forgery,
            },
        };
        let sources = match &body {
            Body::Mixed { questions, .. } | Body::Simultaneous { questions } => {
                questions.iter().map(|(source, _)| source.clone()).collect()
            }
            _ => vec![required(case, "source")?],
        };
        let mut known_issues = Vec::new();
        match case.at(&["known_issues"]) {
            None => {}
            Some(Value::Array(issues)) => {
                for issue in issues {
                    fields(issue, &["id", "code"], &[])?;
                    known_issues.push((identifier(issue, "id")?, identifier(issue, "code")?));
                }
            }
            Some(_) => return Err("known_issues is a list".into()),
        }
        let mut definition = case.clone();
        if let Value::Object(map) = &mut definition {
            map.remove("title");
            map.remove("known_issues");
        }
        required(case, "title")?;
        Ok(Case {
            id: identifier(case, "id")?,
            kind,
            sources,
            known_issues,
            sha256: sha256(definition.canonical().as_bytes()),
            body,
        })
    }
}

fn refused(case: &Value, only: &[&str]) -> Result<Body, String> {
    let expect = case.at(&["expect"]).ok_or("no expect")?;
    fields(expect, &["outcome"], &["edition"])?;
    let outcome = required(expect, "outcome")?;
    let is_refusal = outcome != "found" && LOOKUP_OUTCOMES.contains(&outcome.as_str());
    if !is_refusal || (!only.is_empty() && !only.contains(&outcome.as_str())) {
        return Err(format!("this kind can't expect {outcome}"));
    }
    let edition = expect
        .at(&["edition"])
        .map(|_| required(expect, "edition"))
        .transpose()?;
    Ok(Body::Refused {
        ask: Ask::read(case)?,
        outcome,
        edition,
    })
}

fn questions(case: &Value) -> Result<Vec<(String, Question)>, String> {
    let mut questions: Vec<(String, Question)> = Vec::new();
    for item in case.list("questions") {
        fields(item, &["source", "ask", "expect"], &[])?;
        let source = required(item, "source")?;
        if questions.iter().any(|(s, _)| *s == source) {
            return Err(format!("two questions go to source {source}"));
        }
        questions.push((source, Question::read(item)?));
    }
    if questions.len() < 2 {
        return Err("this kind needs questions to two sources or more".into());
    }
    Ok(questions)
}

impl Question {
    fn read(item: &Value) -> Result<Question, String> {
        let expect = item.at(&["expect"]).ok_or("no expect")?;
        fields(
            expect,
            &[
                "outcome",
                "edition",
                "path",
                "start",
                "end",
                "file_sha256",
                "span_sha256",
            ],
            &[],
        )?;
        if expect.text("outcome") != Some("found") {
            return Err("this kind expects outcome found".into());
        }
        let (start, end) = span(expect)?;
        Ok(Question {
            ask: Ask::read(item)?,
            expect: Reference {
                edition: required(expect, "edition")?,
                path: required(expect, "path")?,
                start,
                end,
                file_sha256: digest(expect, "file_sha256", 64)?,
                span_sha256: digest(expect, "span_sha256", 64)?,
            },
        })
    }
}

impl Ask {
    fn read(item: &Value) -> Result<Ask, String> {
        let ask = item.at(&["ask"]).ok_or("no ask")?;
        fields(
            ask,
            &["work", "article", "as_of"],
            &["paragraph", "path", "as_known_on"],
        )?;
        let optional = |key: &str| ask.at(&[key]).map(|_| required(ask, key)).transpose();
        Ok(Ask {
            work: required(ask, "work")?,
            article: required(ask, "article")?,
            paragraph: optional("paragraph")?,
            path: optional("path")?,
            as_of: required(ask, "as_of")?,
            as_known_on: optional("as_known_on")?,
        })
    }

    /// The contract's lookup request, asked of `jurisdiction`.
    pub fn request(&self, jurisdiction: &str) -> Value {
        let mut provision = json::object([("article", json::string(&self.article))]);
        for (key, value) in [("paragraph", &self.paragraph), ("path", &self.path)] {
            if let Some(value) = value {
                provision.insert(key, json::string(value));
            }
        }
        let mut request = json::object([
            ("contract", json::string("checkablelaw.lookup-request/0.1")),
            ("jurisdiction", json::string(jurisdiction)),
            ("work", json::string(&self.work)),
            ("provision", provision),
            ("as_of", json::string(&self.as_of)),
        ]);
        if let Some(day) = &self.as_known_on {
            request.insert("as_known_on", json::string(day));
        }
        request
    }
}

impl Cited {
    fn read(cited: Option<&Value>) -> Result<Cited, String> {
        let cited = cited.ok_or("no cited")?;
        fields(
            cited,
            &[
                "edition",
                "start",
                "end",
                "file_sha256",
                "publisher_sha512",
                "span_sha256",
            ],
            &[],
        )?;
        let (start, end) = span(cited)?;
        Ok(Cited {
            edition: required(cited, "edition")?,
            start,
            end,
            file_sha256: digest(cited, "file_sha256", 64)?,
            publisher_sha512: digest(cited, "publisher_sha512", 128)?,
            span_sha256: digest(cited, "span_sha256", 64)?,
        })
    }
}

fn span(value: &Value) -> Result<(usize, usize), String> {
    let at = |key: &str| value.at(&[key]).and_then(Value::as_usize);
    match (at("start"), at("end")) {
        (Some(start), Some(end)) if start + 1 < end => Ok((start, end)),
        _ => Err("start and end must be byte offsets, at least two bytes apart".into()),
    }
}

fn fields(value: &Value, needed: &[&str], optional: &[&str]) -> Result<(), String> {
    let Value::Object(map) = value else {
        return Err("expected an object".into());
    };
    if let Some(unknown) = map
        .keys()
        .find(|k| !needed.contains(&k.as_str()) && !optional.contains(&k.as_str()))
    {
        return Err(format!("unknown field {unknown}"));
    }
    match needed.iter().find(|k| !map.contains_key(**k)) {
        Some(absent) => Err(format!("no field {absent}")),
        None => Ok(()),
    }
}

fn required(value: &Value, key: &str) -> Result<String, String> {
    match value.text(key) {
        Some(text) if !text.trim().is_empty() && text.len() <= LONGEST_STRING => Ok(text.to_string()),
        _ => Err(format!("{key} must be a string of 1 to {LONGEST_STRING} bytes")),
    }
}

/// The same folder, however the packs spell its path.
fn is_same_folder(one: &Path, other: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).ok();
    one == other || real(one).is_some_and(|folder| real(other) == Some(folder))
}

/// Ids join into paths and Markdown, so they stay plain.
fn is_plain(id: &str) -> bool {
    (1..=LONGEST_STRING).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn identifier(value: &Value, key: &str) -> Result<String, String> {
    let text = required(value, key)?;
    if is_plain(&text) {
        Ok(text)
    } else {
        Err(format!(
            "{key} has a character other than letters, digits, dots, dashes and underscores"
        ))
    }
}

fn digest(value: &Value, key: &str, digits: usize) -> Result<String, String> {
    value
        .text(key)
        .filter(|d| d.len() == digits && d.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .map(str::to_string)
        .ok_or_else(|| format!("{key} must be {digits} lowercase hex digits"))
}

fn contract(value: &Value, expected: &str) -> Result<(), String> {
    match value.text("contract") {
        Some(found) if found == expected => Ok(()),
        found => Err(format!("contract is {found:?}, expected {expected:?}")),
    }
}
