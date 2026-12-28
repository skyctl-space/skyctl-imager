//! Running the command line: one child per run, its stdout read line by line (one JSON object
//! each) and sent to the page. The window never opens a disk or a USB device itself.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

/// Where the command line is: `SKYCTL_IMAGER_CLI`, else next to this program.
pub fn cli_path(exe: &Path) -> PathBuf {
    if let Some(p) = std::env::var_os("SKYCTL_IMAGER_CLI") {
        return PathBuf::from(p);
    }
    let name = if cfg!(windows) {
        "skyctl-imager.exe"
    } else {
        "skyctl-imager"
    };
    exe.parent()
        .map(|d| d.join(name))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// `skyctl-imager --version` prints "skyctl-imager X.Y.Z". The window refuses another version
/// (unless `SKYCTL_IMAGER_ANY_VERSION` is set, for development).
pub fn check_version(cli: &Path, want: &str) -> Result<String, String> {
    let out = Command::new(cli)
        .arg("--version")
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cli.display()))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let got = text.split_whitespace().last().unwrap_or("").to_string();
    if got.is_empty() {
        return Err(format!("{} did not say its version", cli.display()));
    }
    if got != want && std::env::var_os("SKYCTL_IMAGER_ANY_VERSION").is_none() {
        return Err(format!(
            "the command line is version {got}, this window is {want}"
        ));
    }
    Ok(got)
}

pub struct Run {
    child: Child,
    stdin: Option<ChildStdin>,
}

#[derive(Default, Clone)]
pub struct Runs(pub Arc<Mutex<HashMap<String, Run>>>);

/// What a run reports back: each stdout line, then the exit.
pub trait Sink: Send + Sync + 'static {
    fn line(&self, id: &str, line: &str);
    fn exit(&self, id: &str, code: Option<i32>, stderr: &str);
}

impl Runs {
    pub fn start(
        &self,
        sink: Arc<dyn Sink>,
        cli: &Path,
        id: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<(), String> {
        if self.0.lock().unwrap().contains_key(id) {
            return Err(format!("run {id} is already going"));
        }
        let mut cmd = Command::new(cli);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("cannot run {}: {e}", cli.display()))?;
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let stdin = child.stdin.take();
        self.0
            .lock()
            .unwrap()
            .insert(id.to_string(), Run { child, stdin });
        let runs = self.clone();
        let id = id.to_string();
        std::thread::spawn(move || {
            let err_thread = std::thread::spawn(move || {
                let mut s = String::new();
                let _ = stderr.read_to_string(&mut s);
                s
            });
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(l) if !l.trim().is_empty() => sink.line(&id, &l),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            let code = runs
                .0
                .lock()
                .unwrap()
                .remove(&id)
                .and_then(|mut r| r.child.wait().ok())
                .and_then(|s| s.code());
            let err = err_thread.join().unwrap_or_default();
            sink.exit(&id, code, &err);
        });
        Ok(())
    }

    /// Text on the child's standard input (a line "cancel", or the password to hash).
    pub fn write_stdin(&self, id: &str, text: &str, close: bool) -> Result<(), String> {
        let mut g = self.0.lock().unwrap();
        let r = g.get_mut(id).ok_or("no such run")?;
        if let Some(s) = r.stdin.as_mut() {
            s.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            let _ = s.flush();
        }
        if close {
            r.stdin = None;
        }
        Ok(())
    }

    /// Last resort: the child is killed. The page asks the child to cancel first.
    pub fn kill(&self, id: &str) {
        if let Some(r) = self.0.lock().unwrap().get_mut(id) {
            let _ = r.child.kill();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    struct Chan(Mutex<mpsc::Sender<String>>);
    impl Sink for Chan {
        fn line(&self, id: &str, line: &str) {
            let _ = self.0.lock().unwrap().send(format!("{id}|{line}"));
        }
        fn exit(&self, id: &str, code: Option<i32>, stderr: &str) {
            let _ = self
                .0
                .lock()
                .unwrap()
                .send(format!("{id}|exit {code:?} {}", stderr.trim()));
        }
    }

    fn fake(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("skyctl-imager");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn lines_stream_then_exit_comes_with_stderr() {
        let d = tempfile::tempdir().unwrap();
        let cli = fake(
            d.path(),
            r#"echo '{"event":"info","code":"a"}'; echo; echo '{"event":"result","command":"x"}'; echo oops >&2; exit 3"#,
        );
        let (tx, rx) = mpsc::channel();
        let runs = Runs::default();
        runs.start(
            Arc::new(Chan(Mutex::new(tx))),
            &cli,
            "r1",
            &["--json".into()],
            &[],
        )
        .unwrap();
        let all: Vec<String> = rx.iter().take(3).collect();
        assert_eq!(all[0], r#"r1|{"event":"info","code":"a"}"#);
        assert_eq!(all[1], r#"r1|{"event":"result","command":"x"}"#);
        assert_eq!(all[2], "r1|exit Some(3) oops");
    }

    #[test]
    fn cancel_line_reaches_the_child_and_ends_it() {
        let d = tempfile::tempdir().unwrap();
        let cli = fake(
            d.path(),
            r#"echo '{"event":"prompt","code":"gate_pause"}'; read l; echo "{\"event\":\"error\",\"code\":\"cancelled\",\"got\":\"$l\"}"; exit 1"#,
        );
        let (tx, rx) = mpsc::channel();
        let runs = Runs::default();
        runs.start(Arc::new(Chan(Mutex::new(tx))), &cli, "r2", &[], &[])
            .unwrap();
        assert!(rx.recv().unwrap().contains("gate_pause"));
        runs.write_stdin("r2", "cancel\n", false).unwrap();
        let e = rx.recv().unwrap();
        assert!(e.contains(r#""got":"cancel""#), "{e}");
        assert!(rx.recv().unwrap().contains("exit Some(1)"));
    }

    #[test]
    fn version_must_match_unless_overridden() {
        let d = tempfile::tempdir().unwrap();
        let cli = fake(d.path(), "echo skyctl-imager 0.1.0");
        assert_eq!(check_version(&cli, "0.1.0").unwrap(), "0.1.0");
        assert!(check_version(&cli, "0.2.0").unwrap_err().contains("0.1.0"));
    }

    #[test]
    fn a_missing_program_is_an_error_not_a_panic() {
        let runs = Runs::default();
        let (tx, _rx) = mpsc::channel();
        let r = runs.start(
            Arc::new(Chan(Mutex::new(tx))),
            Path::new("/nonexistent/skyctl-imager"),
            "r3",
            &[],
            &[],
        );
        assert!(r.is_err());
    }
}
