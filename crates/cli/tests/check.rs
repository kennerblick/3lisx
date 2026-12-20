// The clippy.toml exemption covers test functions, not their helpers.
#![allow(clippy::unwrap_used)]

use std::process::{Command, Output};

const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
const EXAMPLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/reverse-proxy.toml"
);
const NOT_A_CONFIG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_3lisx"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn exit_codes() {
    let code = |args: &[&str]| run(args).status.code();
    assert_eq!(code(&["check", "--no-files", EXAMPLE]), Some(0));
    // The certificate files of the example do not exist here.
    assert_eq!(code(&["check", EXAMPLE]), Some(1));
    assert_eq!(code(&["check", NOT_A_CONFIG]), Some(1));
    assert_eq!(code(&["check", "/does/not/exist.toml"]), Some(2));
    assert_eq!(code(&["check"]), Some(2));
    assert_eq!(code(&["check", "--typo"]), Some(2));
}

#[test]
fn every_example_is_valid() {
    for entry in std::fs::read_dir(EXAMPLES).unwrap() {
        let path = entry.unwrap().path();
        let out = run(&["check", "--no-files", path.to_str().unwrap()]);
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{}: {text}", path.display());
    }
}

#[test]
fn automatic_certificates_are_complete_without_files() {
    let example = EXAMPLE.replace("reverse-proxy", "automatic-certificate");
    let out = run(&["check", &example]);
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("no certificate yet"), "{text}");
}

#[test]
fn success_names_what_was_not_checked() {
    let out = run(&["check", "--no-files", EXAMPLE]);
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("not checked: files and certificates"));
}
