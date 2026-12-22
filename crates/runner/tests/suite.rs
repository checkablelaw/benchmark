mod common;
use checkable_benchmark::suite::Suite;
use common::root;
use std::fs;
use std::path::PathBuf;

fn load(name: &str, change: impl Fn(String) -> String) -> Result<Suite, String> {
    let dir = std::env::temp_dir().join(format!("benchmark-suite-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let pack = change(fs::read_to_string(root().join("packs/synthetic-nl.json")).unwrap());
    fs::write(dir.join("pack.json"), pack).unwrap();
    fs::write(
        dir.join("suite.json"),
        r#"{"contract":"checkablelaw.benchmark-suite/0.1","name":"t","version":"0.1.0","packs":["pack.json"]}"#,
    )
    .unwrap();
    let nl: PathBuf = root().join("fixtures/synthetic-nl/package");
    let loaded = Suite::load(&dir.join("suite.json"), &[("nl".into(), nl)]);
    fs::remove_dir_all(&dir).unwrap();
    loaded
}

#[test]
fn a_pack_loads_with_a_package_path_from_outside() {
    assert!(load("plain", |p| p).is_ok());
}

/// A pack holds references and hashes. An unknown field is refused, so text can't ride along.
#[test]
fn a_pack_with_text_or_a_mistyped_field_is_refused() {
    for field in ["\"quote\": \"some words\",", "\"titel\": \"x\","] {
        let error = load("text", |p| {
            p.replacen("\"kind\": \"install\",", &format!("\"kind\": \"install\", {field}"), 1)
        })
        .err()
        .unwrap();
        assert!(error.contains("unknown field"), "{error}");
    }
}

#[test]
fn a_case_id_used_twice_is_refused() {
    let error = load("twice", |p| {
        p.replace("\"lookup-second-edition\"", "\"lookup-first-edition\"")
    })
    .err()
    .unwrap();
    assert!(error.contains("twice"), "{error}");
}

#[test]
fn a_case_whose_expectation_does_not_fit_its_kind_is_refused() {
    assert!(load("kind", |p| p.replace("\"edition_not_held\"", "\"outside_coverage\"")).is_err());
}

/// A real package can't pass as synthetic, nor the reverse.
#[test]
fn a_pack_and_its_package_must_agree_on_synthetic() {
    let error = load("real", |p| p.replacen("\"synthetic\": true", "\"synthetic\": false", 1))
        .err()
        .unwrap();
    assert!(error.contains("synthetic"), "{error}");
}

#[test]
fn every_pack_in_this_repository_is_synthetic() {
    for entry in fs::read_dir(root().join("packs")).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(text.contains("\"synthetic\": true") && text.contains("SYNTHETIC"));
    }
}
