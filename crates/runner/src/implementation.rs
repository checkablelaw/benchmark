//! What the runner asks of an implementation, and the ways to reach one: the engine's command
//! line, any program that speaks the adapter protocol, or a recording of earlier replies.

use crate::json::{self, Value, object, string};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

const CALL: &str = "checkablelaw.benchmark-call/0.1";
const REPLY: &str = "checkablelaw.benchmark-reply/0.1";
const RECORDING: &str = "checkablelaw.benchmark-recording/0.1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Verify `package` and make it the one `store` answers from.
    Install,
    /// Answer `request` from the package last installed in `store`.
    Lookup,
    /// Check the citation in `request` against the package last installed in `store`.
    VerifyCitation,
}

impl Operation {
    const ALL: [Operation; 3] = [Operation::Install, Operation::Lookup, Operation::VerifyCitation];

    pub fn name(self) -> &'static str {
        match self {
            Operation::Install => "install",
            Operation::Lookup => "lookup",
            Operation::VerifyCitation => "verify-citation",
        }
    }
}

pub struct Call<'a> {
    pub operation: Operation,
    /// Names what the store holds by Source, digest and change, never by folder, so a recording
    /// made on one machine answers on another and never for other bytes.
    pub scope: &'a str,
    /// Only for an install.
    pub package: Option<&'a Path>,
    pub store: &'a Path,
    pub request: Option<&'a Value>,
}

impl Call<'_> {
    fn key(&self) -> String {
        object([
            ("operation", string(self.operation.name())),
            ("scope", string(self.scope)),
            ("request", self.request.cloned().unwrap_or(Value::Null)),
        ])
        .canonical()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Answered(Value),
    /// The implementation did its work and said no. `code` is stable; `detail` can name local
    /// folders, so it never reaches a result.
    Refused {
        code: String,
        detail: String,
    },
    /// The implementation has no such function.
    Unsupported {
        code: String,
    },
    /// No usable reply: a crash, a usage error or output outside the protocol. Never a refusal.
    Broken {
        detail: String,
    },
}

fn broken(detail: impl Into<String>) -> Reply {
    Reply::Broken { detail: detail.into() }
}

impl Reply {
    fn to_json(&self) -> Value {
        let mut reply = object([("contract", string(REPLY))]);
        let mut set = |key: &str, value: Value| reply.insert(key, value);
        match self {
            Reply::Answered(answer) => {
                set("outcome", string("answered"));
                set("answer", answer.clone());
            }
            Reply::Refused { code, detail } => {
                set("outcome", string("refused"));
                set("code", string(code));
                set("detail", string(detail));
            }
            Reply::Unsupported { code } => {
                set("outcome", string("unsupported"));
                set("code", string(code));
            }
            Reply::Broken { detail } => {
                set("outcome", string("broken"));
                set("detail", string(detail));
            }
        }
        reply
    }

    fn from_json(reply: &Value) -> Reply {
        if reply.text("contract") != Some(REPLY) {
            return broken(format!("the reply's contract is not {REPLY}"));
        }
        let detail = reply.text("detail").unwrap_or("").to_string();
        let code = reply.text("code").filter(|c| is_code(c)).map(str::to_string);
        match (reply.text("outcome"), reply.at(&["answer"]), code) {
            (Some("answered"), Some(answer @ Value::Object(_)), _) => Reply::Answered(answer.clone()),
            (Some("refused"), _, Some(code)) => Reply::Refused { code, detail },
            (Some("unsupported"), _, Some(code)) => Reply::Unsupported { code },
            (Some("broken"), ..) => Reply::Broken { detail },
            _ => broken("the reply has no known outcome with the fields it needs"),
        }
    }
}

/// Codes go into results and Markdown, so they stay plain.
fn is_code(code: &str) -> bool {
    (1..=80).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub trait Implementation: Sync {
    fn call(&self, call: &Call) -> Reply;
}

/// The engine, through its `checkable` command.
pub struct Checkable {
    program: PathBuf,
}

impl Checkable {
    pub fn new(program: PathBuf) -> Checkable {
        Checkable { program }
    }

    fn install(&self, package: &Path, store: &Path) -> Reply {
        let mut command = Command::new(&self.program);
        command
            .arg("install")
            .arg("--package")
            .arg(package)
            .arg("--store")
            .arg(store);
        let output = match feed(command, "") {
            Ok(output) => output,
            Err(e) => return broken(e),
        };
        match output.status.code() {
            // 3 is an active generation that isn't flushed to disk yet.
            Some(0 | 3) => match answer(&output) {
                Reply::Answered(Value::Object(mut report)) => {
                    report.remove("path");
                    report.remove("durable");
                    Reply::Answered(Value::Object(report))
                }
                reply => reply,
            },
            Some(1) => {
                let error = stderr(&output);
                let refusal = error
                    .strip_prefix(&format!("install {}: ", package.display()))
                    .unwrap_or(&error);
                match refusal.split_once(": ") {
                    Some((code, detail)) if is_code(code) => Reply::Refused {
                        code: code.into(),
                        detail: detail.into(),
                    },
                    _ => broken(error),
                }
            }
            _ => broken(stderr(&output)),
        }
    }

    fn ask(&self, call: &Call) -> Reply {
        let Some(request) = call.request else {
            return broken("the call has no request");
        };
        let generation = match active_generation(call.store) {
            Ok(generation) => generation,
            Err(e) => return broken(e),
        };
        let mut command = Command::new(&self.program);
        command.arg(call.operation.name()).arg("--package").arg(generation);
        let output = match feed(command, &request.canonical()) {
            Ok(output) => output,
            Err(e) => return broken(e),
        };
        let package_error = || Reply::Refused {
            code: "package_error".into(),
            detail: stderr(&output),
        };
        match (call.operation, output.status.code()) {
            (Operation::VerifyCitation, Some(code @ (0 | 1))) => match answer(&output) {
                Reply::Answered(report) if (report.text("result") == Some("passed")) != (code == 0) => {
                    broken(format!("exit {code} contradicts the report's result"))
                }
                reply => reply,
            },
            (Operation::VerifyCitation, Some(2)) | (Operation::Lookup, Some(1)) => package_error(),
            (_, Some(0)) => answer(&output),
            _ => broken(stderr(&output)),
        }
    }
}

impl Implementation for Checkable {
    fn call(&self, call: &Call) -> Reply {
        match (call.operation, call.package) {
            (Operation::Install, Some(package)) => self.install(package, call.store),
            (Operation::Install, None) => broken("an install names no package"),
            _ => self.ask(call),
        }
    }
}

fn active_generation(store: &Path) -> Result<PathBuf, String> {
    let active = store.join("active");
    let name = fs::read_to_string(&active).map_err(|e| format!("{}: {e}", active.display()))?;
    Ok(store.join("generations").join(name.trim_end()))
}

/// Any program that reads one call on stdin and writes one reply on stdout.
pub struct Adapter {
    program: PathBuf,
}

impl Adapter {
    pub fn new(program: PathBuf) -> Adapter {
        Adapter { program }
    }
}

impl Implementation for Adapter {
    fn call(&self, call: &Call) -> Reply {
        let folder = |path: &Path| path.to_str().map(string);
        let Some(store) = folder(call.store) else {
            return broken("the store's path is not UTF-8");
        };
        let mut message = object([
            ("contract", string(CALL)),
            ("operation", string(call.operation.name())),
            ("store", store),
        ]);
        if let Some(package) = call.package {
            let Some(package) = folder(package) else {
                return broken("the package's path is not UTF-8");
            };
            message.insert("package", package);
        }
        if let Some(request) = call.request {
            message.insert("request", request.clone());
        }
        let output = match feed(Command::new(&self.program), &message.canonical()) {
            Ok(output) => output,
            Err(e) => return broken(e),
        };
        if !output.status.success() {
            return broken(format!("the adapter ended with {}: {}", output.status, stderr(&output)));
        }
        match answer(&output) {
            Reply::Answered(reply) => Reply::from_json(&reply),
            reply => reply,
        }
    }
}

/// The other side of `Adapter`: answers one call with `implementation`.
pub fn serve(implementation: &dyn Implementation, message: &str) -> Result<String, String> {
    let message = json::parse(message)?;
    if message.text("contract") != Some(CALL) {
        return Err(format!("the call's contract is not {CALL}"));
    }
    let named = message.text("operation");
    let operation = Operation::ALL.into_iter().find(|o| Some(o.name()) == named);
    let reply = match operation {
        None => Reply::Unsupported {
            code: "unknown_operation".into(),
        },
        Some(operation) => implementation.call(&Call {
            operation,
            scope: "",
            package: message.text("package").map(Path::new),
            store: Path::new(message.text("store").ok_or("the call names no store")?),
            request: message.at(&["request"]),
        }),
    };
    Ok(reply.to_json().pretty())
}

/// Replies an implementation gave earlier. A run on a recording tests the runner and the packs,
/// not the implementation.
pub struct Recorded {
    pub tool: Value,
    replies: BTreeMap<String, Value>,
}

impl Recorded {
    pub fn load(path: &Path) -> Result<Recorded, String> {
        let at = |e: String| format!("{}: {e}", path.display());
        let text = fs::read_to_string(path).map_err(|e| at(e.to_string()))?;
        let recording = json::parse(&text).map_err(at)?;
        if recording.text("contract") != Some(RECORDING) {
            return Err(at(format!("contract is not {RECORDING}")));
        }
        match (recording.at(&["tool"]), recording.at(&["replies"])) {
            (Some(tool @ Value::Object(_)), Some(Value::Object(replies))) => Ok(Recorded {
                tool: tool.clone(),
                replies: replies.clone(),
            }),
            _ => Err(at("a recording needs a tool and replies".into())),
        }
    }
}

impl Implementation for Recorded {
    fn call(&self, call: &Call) -> Reply {
        match self.replies.get(&call.key()) {
            Some(reply) => Reply::from_json(reply),
            None => broken("the recording has no reply to this call"),
        }
    }
}

/// Passes calls on and keeps the replies.
pub struct Recorder<'a> {
    inner: &'a dyn Implementation,
    replies: Mutex<BTreeMap<String, Value>>,
}

impl<'a> Recorder<'a> {
    pub fn new(inner: &'a dyn Implementation) -> Recorder<'a> {
        Recorder {
            inner,
            replies: Mutex::default(),
        }
    }

    pub fn recording(self, tool: Value) -> Value {
        let replies = self.replies.into_inner().unwrap_or_else(PoisonError::into_inner);
        object([
            ("contract", string(RECORDING)),
            ("synthetic", Value::Bool(true)),
            (
                "notice",
                string("SYNTHETIC: replies about invented Sources. They are not law."),
            ),
            ("tool", tool),
            ("replies", Value::Object(replies)),
        ])
    }
}

impl Implementation for Recorder<'_> {
    fn call(&self, call: &Call) -> Reply {
        let mut reply = self.inner.call(call);
        if let Reply::Refused { detail, .. } | Reply::Broken { detail } = &mut reply {
            detail.clear();
        }
        let mut replies = self.replies.lock().unwrap_or_else(PoisonError::into_inner);
        replies.insert(call.key(), reply.to_json());
        reply
    }
}

fn feed(mut command: Command, input: &str) -> Result<Output, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A program that exits without reading closes the pipe; its exit code says what happened.
        let _ = stdin.write_all(input.as_bytes());
    }
    child.wait_with_output().map_err(|e| format!("{program}: {e}"))
}

fn answer(output: &Output) -> Reply {
    let parsed = std::str::from_utf8(&output.stdout)
        .map_err(|e| e.to_string())
        .and_then(json::parse);
    match parsed {
        Ok(value @ Value::Object(_)) => Reply::Answered(value),
        Ok(_) => broken("the output is not a JSON object"),
        Err(e) => broken(e),
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_string()
}
