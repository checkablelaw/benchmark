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

/// The optional fields hold text too, so they get the same limits.
#[test]
fn an_optional_field_of_another_type_or_length_is_refused() {
    let long = "x".repeat(201);
    let notice = |value: String| {
        move |p: String| {
            let start = p.find("\"notice\": ").unwrap() + 10;
            let end = start + p[start..].find("\",").unwrap() + 1;
            format!("{}{value}{}", &p[..start], &p[end..])
        }
    };
    assert!(load("notice-kept", notice("\"short\"".into())).is_ok());
    assert!(load("notice-long", notice(format!("\"{long}\""))).is_err());
    assert!(load("notice-object", notice("{\"law\": \"x\"}".into())).is_err());
    let issues = |value: String| {
        move |p: String| {
            p.replacen(
                "\"kind\": \"install\",",
                &format!("\"kind\": \"install\", \"known_issues\": {value},"),
                1,
            )
        }
    };
    let known = "[{\"id\": \"known-1\", \"code\": \"refused\"}]";
    assert!(load("issues-kept", issues(known.into())).is_ok());
    for (name, value) in [
        ("issues-object", format!("{{\"law\": \"{long}\"}}")),
        ("issues-text", format!("\"{long}\"")),
        ("issues-null", "null".into()),
        ("issues-long", known.replace("known-1", &long)),
        ("issues-markdown", known.replace("known-1", "[a](b)")),
    ] {
        assert!(load(name, issues(value)).is_err(), "{name}");
    }
}

/// `load` gives the package from outside, which is no reason to skip what the pack says.
#[test]
fn a_replaced_package_path_is_still_checked() {
    let declared = "\"../fixtures/synthetic-nl/package\"";
    let long = format!("\"{}\"", "x".repeat(201));
    for (name, value) in [("path-long", long.as_str()), ("path-object", "{\"law\": \"text\"}")] {
        let error = load(name, |p| {
            assert!(p.contains(declared));
            p.replace(declared, value)
        })
        .err()
        .unwrap();
        assert!(error.contains("package must be"), "{error}");
    }
}

/// Two packs that share a Source must mean the same package by it.
#[test]
fn a_source_declared_twice_must_be_the_same_package() {
    let load = |name: &str, first: &dyn Fn(String) -> String, second: &dyn Fn(String) -> String| {
        let dir = std::env::temp_dir().join(format!("benchmark-twice-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let fixtures = root().join("fixtures").canonicalize().unwrap();
        for (file, change) in [("synthetic-nl.json", first), ("synthetic-cross.json", second)] {
            let pack = fs::read_to_string(root().join("packs").join(file)).unwrap();
            fs::write(
                dir.join(file),
                change(pack.replace("../fixtures", fixtures.to_str().unwrap())),
            )
            .unwrap();
        }
        fs::write(
            dir.join("suite.json"),
            r#"{"contract":"checkablelaw.benchmark-suite/0.1","name":"t","version":"0.1.0","packs":["synthetic-nl.json","synthetic-cross.json"]}"#,
        )
        .unwrap();
        let loaded = Suite::load(&dir.join("suite.json"), &[]);
        fs::remove_dir_all(&dir).unwrap();
        loaded
    };
    let same = |p: String| p;
    let real = |p: String| p.replacen("\"synthetic\": true", "\"synthetic\": false", 1);
    let absent = |p: String| p.replace("/synthetic-nl/package", "/absent");
    let spelled = |p: String| p.replace("/synthetic-nl/package", "/synthetic-eu/../synthetic-nl/package");
    assert!(load("same", &same, &same).is_ok());
    assert!(load("spelled", &spelled, &same).is_ok());
    assert!(load("absent-first", &absent, &same).is_err());
    assert!(load("absent-second", &same, &absent).is_err());
    assert!(load("absent-real", &|p| real(absent(p)), &same).is_err());
    assert!(load("absent-both", &|p| real(absent(p)), &absent).is_err());
    assert!(load("absent-alike", &absent, &absent).is_ok());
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
