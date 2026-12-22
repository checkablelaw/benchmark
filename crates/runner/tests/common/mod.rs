#![allow(dead_code)]
use checkable_benchmark::implementation::{Call, Implementation, Operation, Recorded, Reply};
use checkable_benchmark::json::Value;
use checkable_benchmark::run::{self, Run};
use checkable_benchmark::suite::Suite;
use std::path::{Path, PathBuf};

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn suite() -> Suite {
    Suite::load(&root().join("suite.json"), &[]).expect("the synthetic suite loads")
}

pub fn recorded() -> Recorded {
    Recorded::load(&root().join("recordings/engine-728f1f8.json")).expect("the recording loads")
}

/// The recorded engine with one habit changed, so a test can show which check notices.
pub struct Changed<F>(pub Recorded, pub F);

impl<F: Fn(&Call, Reply) -> Reply + Sync> Implementation for Changed<F> {
    fn call(&self, call: &Call) -> Reply {
        (self.1)(call, self.0.call(call))
    }
}

pub fn run_changed(change: impl Fn(&Call, Reply) -> Reply + Sync) -> Run {
    run::run(&suite(), &Changed(recorded(), change), &[]).unwrap()
}

pub fn on_lookup(change: impl Fn(&Value, &mut Value) + Sync) -> Run {
    run_changed(|call, reply| match (call.operation, reply) {
        (Operation::Lookup, Reply::Answered(mut answer)) => {
            change(call.request.unwrap(), &mut answer);
            Reply::Answered(answer)
        }
        (_, reply) => reply,
    })
}

/// Sets a string at a path of object keys.
pub fn set(value: &mut Value, path: &[&str], to: Value) {
    let mut at = value;
    for key in path {
        let Value::Object(map) = at else { return };
        at = map.entry(key.to_string()).or_insert(Value::Null);
    }
    *at = to;
}

pub fn outcome<'a>(run: &'a Run, id: &str) -> &'a str {
    row(run, id).outcome.name()
}

pub fn row<'a>(run: &'a Run, id: &str) -> &'a run::Row {
    run.rows
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}
