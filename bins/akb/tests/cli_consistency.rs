//! Regression tests for the CLI's error messages, exit codes and output shapes, and for
//! `akb schema` describing them accurately.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const NOW: &str = "2026-07-01T00:00:00Z";

struct Run {
    code: i32,
    json: Value,
    stdout: String,
    stderr: String,
}

fn run_in(dir: Option<&Path>, args: &[&str], env: &[(&str, &str)]) -> Run {
    let mut c = Command::new(env!("CARGO_BIN_EXE_akb"));
    c.args(args)
        .env("AKB_NOW", NOW)
        .env("AKB_DAEMON", "off")
        .env_remove("AKB_LOCK_TIMEOUT_MS")
        .env_remove("PI_SESSION_ID")
        .envs(env.iter().copied());
    if let Some(d) = dir {
        c.current_dir(d);
    }
    let out = c.output().expect("run akb");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    Run {
        code: out.status.code().unwrap_or(-1),
        json: serde_json::from_str(&stdout).unwrap_or(Value::Null),
        stdout,
        stderr: String::from_utf8_lossy(&out.stderr).to_string(),
    }
}

fn akb(args: &[&str]) -> Run {
    run_in(None, args, &[])
}

fn repo(p: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(p)
        .display()
        .to_string()
}

#[test]
fn usage_errors_name_the_missing_arguments() {
    let r = akb(&["show", &repo("knowledge")]);
    assert_eq!(r.code, 4);
    let msg = r.json["error"]["message"].as_str().unwrap();
    assert_eq!(
        msg,
        "the following required arguments were not provided: <CONCEPT_ID>"
    );
    let r = akb(&["memory", "remember", "m"]);
    let msg = r.json["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("--title <TITLE>") && msg.contains("--content <CONTENT>"),
        "{msg}"
    );
    let r = akb(&["validate", "x", "--format", "xml"]);
    let msg = r.json["error"]["message"].as_str().unwrap();
    assert!(msg.contains("[possible values: json, sarif]"), "{msg}");
    assert!(!msg.contains("Usage:") && !msg.contains("For more information"));
}

#[test]
fn help_hint_and_version_say_akb() {
    let r = akb(&["bogus"]);
    let hint = r.json["error"]["hint"].as_str().unwrap();
    assert!(
        hint.contains("akb --help") && !hint.contains("okf --help"),
        "{hint}"
    );
    let r = akb(&["--help"]);
    assert!(r.stdout.starts_with("akb: "), "{}", r.stdout);
    for flag in ["--version", "-V"] {
        let r = akb(&[flag]);
        assert_eq!(r.code, 0, "{flag}");
        assert_eq!(
            r.stdout.trim(),
            format!("akb {}", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn linkml_help_names_the_okf_schema() {
    for args in [
        vec!["linkml", "schema", "--help"],
        vec!["linkml", "classes", "--help"],
        vec!["linkml", "validate", "--help"],
        vec!["validate", "--help"],
    ] {
        let r = akb(&args);
        assert!(!r.stdout.contains("`akb`"), "{args:?}: {}", r.stdout);
        assert!(r.stdout.contains("`okf`"), "{args:?}: {}", r.stdout);
    }
    let r = akb(&["linkml", "schema", "okf", "--format", "markdown"]);
    assert_eq!(r.code, 0);
}
