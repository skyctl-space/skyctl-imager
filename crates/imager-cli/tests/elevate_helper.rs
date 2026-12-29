//! The helper of Windows' `--elevate` (`skyctl-imager --elevated-helper <spec>`), which also runs on
//! every other system so it is proven here: it runs the program of the spec with its arguments and
//! environment, appends the output to the output file, writes the exit code, and refuses to run any
//! program but itself.

use std::path::Path;
use std::process::Command;

const EXE: &str = env!("CARGO_BIN_EXE_skyctl-imager");

fn spec(dir: &Path, exe: &str, args: &[&str]) -> std::path::PathBuf {
    let s = serde_json::json!({
        "exe": exe,
        "args": args,
        "env": [["SKYCTL_IMAGER_ELEVATED", "1"], ["SKYCTL_IMAGER_HOME", dir.join("home").to_str().unwrap()]],
        "out": dir.join("out"),
        "exit": dir.join("exit"),
    });
    let p = dir.join("spec.json");
    std::fs::write(&p, serde_json::to_vec(&s).unwrap()).unwrap();
    p
}

#[test]
fn the_helper_runs_the_program_with_the_spec_and_reports_its_exit_code() {
    let d = tempfile::tempdir().unwrap();
    let p = spec(d.path(), EXE, &["--json", "boxes"]);
    let o = Command::new(EXE)
        .arg("--elevated-helper")
        .arg(&p)
        .output()
        .unwrap();
    assert!(o.status.success(), "{o:?}");
    // The run's own output is in the file, not on the helper's output.
    assert!(o.stdout.is_empty());
    let out = std::fs::read_to_string(d.path().join("out")).unwrap();
    assert!(out.contains("\"result\""), "{out}");
    // The environment of the spec reached it: the elevated copy says "granted" first.
    assert!(out.contains(r#""state":"granted""#), "{out}");
    assert_eq!(
        std::fs::read_to_string(d.path().join("exit"))
            .unwrap()
            .trim(),
        "0"
    );
}

#[test]
fn a_failing_run_gives_its_exit_code() {
    let d = tempfile::tempdir().unwrap();
    let p = spec(d.path(), EXE, &["--json", "flash", "/no/such/bundle.tar"]);
    let o = Command::new(EXE)
        .arg("--elevated-helper")
        .arg(&p)
        .output()
        .unwrap();
    assert!(o.status.success(), "the helper itself did its job: {o:?}");
    let code: i32 = std::fs::read_to_string(d.path().join("exit"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_ne!(code, 0);
}

#[test]
fn the_helper_runs_nothing_but_itself() {
    let d = tempfile::tempdir().unwrap();
    // Another program, even one that exists: refused, nothing run, no exit file.
    let other = d.path().join("other-copy");
    std::fs::copy(EXE, &other).unwrap();
    let p = spec(d.path(), other.to_str().unwrap(), &["--version"]);
    let o = Command::new(EXE)
        .arg("--elevated-helper")
        .arg(&p)
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("only the program that started it"));
    assert!(!d.path().join("exit").exists());
    assert!(!d.path().join("out").exists());
    // A spec that is not a spec.
    std::fs::write(&p, b"{}").unwrap();
    let o = Command::new(EXE)
        .arg("--elevated-helper")
        .arg(&p)
        .output()
        .unwrap();
    assert!(!o.status.success());
}

#[test]
fn the_helper_flag_is_not_a_command() {
    // With anything else after it, or with nothing, it is an unknown option like any other.
    let o = Command::new(EXE).arg("--elevated-helper").output().unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("unexpected argument"));
}
