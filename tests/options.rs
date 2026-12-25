//! What the `hyprpeek` command does with its options, apart from those that start something.

use std::process::{Command, Output};

fn hyprpeek(option: &str) -> (Option<i32>, String, String) {
    let program = env!("CARGO_BIN_EXE_hyprpeek");
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(program).arg(option).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (status.code(), text(stdout), text(stderr))
}

#[test]
fn version_and_help_are_there() {
    let version = format!("hyprpeek {}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(hyprpeek("--version"), (Some(0), version, String::new()));
    let (code, help, _) = hyprpeek("--help");
    assert_eq!(code, Some(0));
    assert!(help.contains("Usage: hyprpeek") && help.contains("--waybar"));
    assert!(help.lines().all(|line| line.len() <= 80));
}

#[test]
fn an_unknown_option_is_an_error_and_opens_nothing() {
    let (code, output, error) = hyprpeek("--nonsense");
    assert_eq!((code, &*output), (Some(2), ""));
    assert!(error.contains("--nonsense"), "{error}");
}
