use checkable_benchmark::compare::compare;
use checkable_benchmark::digest::sha256;
use checkable_benchmark::implementation::{Adapter, Checkable, Implementation, Recorded, Recorder, serve};
use checkable_benchmark::json::{self, Value, object, string};
use checkable_benchmark::suite::Suite;
use checkable_benchmark::{report, run};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: checkable-benchmark run --suite <suite.json> <implementation> [<option>...]
       checkable-benchmark record --suite <suite.json> --engine <checkable> --to <recording.json> [<tool>...]
       checkable-benchmark adapter --engine <checkable> < call.json

<implementation>, exactly one:
  --engine <checkable>         the engine's command line
  --adapter <program>          a program that speaks the adapter protocol (docs/adapter.md)
  --recording <file>           replies recorded earlier, which test the runner and not the engine

<option>:
  --package <source>=<dir>     take this Source's package from here, still against its pinned digest
  --source <source>            only the cases that need no other Source; can be repeated
  --base <result.json>         fail when a check of this earlier result is lost, redefined or worse
  --base-sha256 <hex>          refuse a base with another digest
  --out <dir>                  write result.json, badge.json and summary.md there
  --json                       print the result and not the summary
  --date <YYYY-MM-DD>          the date to state (default: today, UTC)

<tool>, for run too, stated in the result:
  --tool-name <name>           (default: checkable)
  --tool-commit <sha>
  --tool-on-origin <yes|no>

Exit code 0 when nothing failed but known issues and the base holds, 1 otherwise, 2 when it couldn't run.";

fn main() -> ExitCode {
    match command(std::env::args().skip(1).collect()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("checkable-benchmark: {error}");
            ExitCode::from(2)
        }
    }
}

struct Options(Vec<(String, String)>);

impl Options {
    fn read(args: &[String], known: &[&str]) -> Result<Options, String> {
        let mut options = Options(Vec::new());
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            if !known.contains(&flag.as_str()) {
                return Err(format!("unknown option {flag}\n{USAGE}"));
            }
            let value = match flag.as_str() {
                "--json" => String::new(),
                _ => args.next().ok_or_else(|| format!("{flag} needs a value"))?.clone(),
            };
            if !["--package", "--source"].contains(&flag.as_str()) && options.get(flag).is_some() {
                return Err(format!("{flag} is given twice"));
            }
            options.0.push((flag.clone(), value));
        }
        Ok(options)
    }

    fn get(&self, flag: &str) -> Option<&str> {
        self.0.iter().find(|(f, _)| f == flag).map(|(_, value)| value.as_str())
    }

    fn all(&self, flag: &str) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |(f, _)| f == flag)
            .map(|(_, value)| value.as_str())
    }

    fn need(&self, flag: &str) -> Result<&str, String> {
        self.get(flag).ok_or_else(|| format!("{flag} is missing\n{USAGE}"))
    }

    fn suite(&self) -> Result<Suite, String> {
        let mut packages = Vec::new();
        for value in self.all("--package") {
            let (key, dir) = value.split_once('=').ok_or("--package takes <source>=<dir>")?;
            packages.push((key.to_string(), PathBuf::from(dir)));
        }
        Suite::load(Path::new(self.need("--suite")?), &packages)
    }

    fn tool(&self, program: &Path) -> Result<Value, String> {
        let bytes = fs::read(program).map_err(|e| format!("{}: {e}", program.display()))?;
        let on_origin = match self.get("--tool-on-origin") {
            Some("yes") => Value::Bool(true),
            Some("no") => Value::Bool(false),
            None => Value::Null,
            Some(_) => return Err("--tool-on-origin takes yes or no".into()),
        };
        let commit = match self.get("--tool-commit") {
            Some(sha) if (7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit()) => string(sha),
            Some(_) => return Err("--tool-commit takes a commit's hex digits".into()),
            None => Value::Null,
        };
        Ok(object([
            ("name", string(self.get("--tool-name").unwrap_or("checkable"))),
            ("commit", commit),
            ("commit_on_origin", on_origin),
            ("program_sha256", string(sha256(&bytes))),
        ]))
    }
}

/// A program the child process finds whatever folder it runs in.
fn program(path: &str) -> Result<PathBuf, String> {
    fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))
}

fn command(args: Vec<String>) -> Result<bool, String> {
    const TOOL: [&str; 3] = ["--tool-name", "--tool-commit", "--tool-on-origin"];
    const RUN: [&str; 11] = [
        "--suite",
        "--engine",
        "--adapter",
        "--recording",
        "--package",
        "--source",
        "--base",
        "--base-sha256",
        "--out",
        "--json",
        "--date",
    ];
    if args.iter().any(|arg| arg == "--help") {
        print(&format!("{USAGE}\n"))?;
        return Ok(true);
    }
    match args.split_first() {
        Some((command, rest)) if command == "run" => run_command(&Options::read(rest, &[&RUN[..], &TOOL].concat())?),
        Some((command, rest)) if command == "record" => record(&Options::read(
            rest,
            &[&["--suite", "--engine", "--to"][..], &TOOL].concat(),
        )?),
        Some((command, rest)) if command == "adapter" => {
            let options = Options::read(rest, &["--engine"])?;
            let mut call = String::new();
            std::io::stdin().read_to_string(&mut call).map_err(|e| e.to_string())?;
            print(&serve(&Checkable::new(program(options.need("--engine")?)?), &call)?)?;
            Ok(true)
        }

        Some((command, _)) if command == "--version" => {
            print(&format!("checkable-benchmark {}\n", env!("CARGO_PKG_VERSION")))?;
            Ok(true)
        }
        _ => Err(USAGE.into()),
    }
}

fn run_command(options: &Options) -> Result<bool, String> {
    let date = match options.get("--date") {
        Some(date) if is_date(date) => date.to_string(),
        Some(date) => return Err(format!("{date} is not a YYYY-MM-DD date")),
        None => today()?,
    };
    let suite = options.suite()?;
    let given = ["--engine", "--adapter", "--recording"].map(|flag| options.get(flag));
    let (implementation, mut tool, from): (Box<dyn Implementation>, Value, &str) = match given {
        [Some(engine), None, None] => {
            let engine = program(engine)?;
            let tool = options.tool(&engine)?;
            (Box::new(Checkable::new(engine)), tool, "engine")
        }
        [None, Some(adapter), None] => {
            let adapter = program(adapter)?;
            let tool = options.tool(&adapter)?;
            (Box::new(Adapter::new(adapter)), tool, "adapter")
        }
        [None, None, Some(recording)] => {
            if options.0.iter().any(|(flag, _)| flag.starts_with("--tool")) {
                return Err("a recording states its own tool".into());
            }
            let recorded = Recorded::load(Path::new(recording))?;
            let tool = recorded.tool.clone();
            (Box::new(recorded), tool, "recording")
        }
        _ => return Err(format!("give one of --engine, --adapter and --recording\n{USAGE}")),
    };
    tool.insert("replies_from", string(from));
    let base = options
        .get("--base")
        .map(|path| read_base(path, options.get("--base-sha256")))
        .transpose()?;
    if base.is_none() && options.get("--base-sha256").is_some() {
        return Err("--base-sha256 needs --base".into());
    }

    let sources: Vec<String> = options.all("--source").map(str::to_string).collect();
    let mut done = run::run(&suite, &*implementation, &sources)?;
    done.tool = tool;
    for line in &done.diagnostics {
        eprintln!("note: {line}");
    }
    let mut result = done.to_json(&date);
    let mut holds = matches!(done.conclusion(), "passed" | "known_failures");
    if let Some((base, digest)) = base {
        let comparison = compare(&base, &result, &sources)?;
        holds &= comparison.holds();
        let mut comparison = comparison.to_json();
        comparison.insert("base_sha256", string(digest));
        result.insert("comparison", comparison);
    }
    let summary = report::summary(&result);
    if let Some(out) = options.get("--out").map(Path::new) {
        fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
        write(&out.join("result.json"), &result.pretty())?;
        write(&out.join("badge.json"), &report::badge(&result).pretty())?;
        write(&out.join("summary.md"), &summary)?;
    }
    print(&if options.get("--json").is_some() {
        result.pretty()
    } else {
        summary
    })?;
    Ok(holds)
}

/// Recordings are committed, so only a synthetic suite gets one.
fn record(options: &Options) -> Result<bool, String> {
    let suite = options.suite()?;
    if suite.packs.iter().any(|pack| !pack.synthetic) {
        return Err("only a synthetic suite can be recorded".into());
    }
    let engine = program(options.need("--engine")?)?;
    let to = Path::new(options.need("--to")?);
    let tool = options.tool(&engine)?;
    let engine = Checkable::new(engine);
    let recorder = Recorder::new(&engine);
    run::run(&suite, &recorder, &[])?;
    write(to, &recorder.recording(tool).pretty())?;
    Ok(true)
}

fn read_base(path: &str, pinned: Option<&str>) -> Result<(Value, String), String> {
    let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let digest = sha256(&bytes);
    if pinned.is_some_and(|pinned| pinned != digest) {
        return Err(format!("{path} has sha256 {digest}, not the pinned one"));
    }
    let base = std::str::from_utf8(&bytes)
        .map_err(|e| e.to_string())
        .and_then(json::parse);
    Ok((base.map_err(|e| format!("{path}: {e}"))?, digest))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn print(text: &str) -> Result<(), String> {
    match std::io::stdout().lock().write_all(text.as_bytes()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(format!("cannot write the output: {e}")),
        _ => Ok(()),
    }
}

fn days_in(year: u64, month: u64) -> u64 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn is_date(text: &str) -> bool {
    let parts: Vec<Option<u64>> = text.split('-').map(|p| p.parse().ok()).collect();
    let [Some(year), Some(month), Some(day)] = parts[..] else {
        return false;
    };
    text == format!("{year:04}-{month:02}-{day:02}")
        && (1..=12).contains(&month)
        && (1..=days_in(year, month)).contains(&day)
}

fn today() -> Result<String, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "the clock is before 1970")?;
    let mut days = now.as_secs() / 86_400;
    let (mut year, mut month) = (1970, 1);
    while days >= days_in(year, month) {
        days -= days_in(year, month);
        (year, month) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    }
    Ok(format!("{year:04}-{month:02}-{:02}", days + 1))
}
