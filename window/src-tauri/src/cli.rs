//! Running the command line: one child per run, its stdout read line by line (one JSON object
//! each) and sent to the page. The window never opens a disk or a USB device itself.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    // "Text file busy" (ETXTBSY, 26) passes at once: see `Runs::start`.
    let mut tries = 0;
    let out = loop {
        match hidden(Command::new(cli).arg("--version")).output() {
            Err(e) if e.raw_os_error() == Some(26) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            r => break r.map_err(|e| format!("cannot run {}: {e}", cli.display()))?,
        }
    };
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

/// A console program started by a window program gets a console window of its own on Windows
/// unless it is told not to (`CREATE_NO_WINDOW`).
pub fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub struct Run {
    child: Child,
    stdin: Option<ChildStdin>,
    /// The run has begun writing a disk (a `write` or `restore` progress event came): it must not be killed blindly.
    writing: bool,
}

/// Is this stdout line the command line saying it is writing a disk?
pub fn is_write_line(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return false;
    };
    v["event"] == "progress"
        && v["phase"]
            .as_str()
            .is_some_and(|p| p.starts_with("write") || p == "restore")
        && v["done_bytes"].as_u64().unwrap_or(0) > 0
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
        hidden(&mut cmd);
        // "Text file busy" (ETXTBSY, 26): another thread was forking while this program's file was
        // still open for writing (a program just installed or a script just written). It passes at once.
        let mut tries = 0;
        let mut child = loop {
            match cmd.spawn() {
                Err(e) if e.raw_os_error() == Some(26) && tries < 20 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(25));
                }
                r => break r.map_err(|e| format!("cannot run {}: {e}", cli.display()))?,
            }
        };
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let stdin = child.stdin.take();
        self.0.lock().unwrap().insert(
            id.to_string(),
            Run {
                child,
                stdin,
                writing: false,
            },
        );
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
                    Ok(l) if !l.trim().is_empty() => {
                        if is_write_line(&l)
                            && let Some(r) = runs.0.lock().unwrap().get_mut(&id)
                        {
                            r.writing = true;
                        }
                        sink.line(&id, &l)
                    }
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

    /// How many runs are going, and whether one of them is writing a disk.
    pub fn status(&self) -> (usize, bool) {
        let g = self.0.lock().unwrap();
        (g.len(), g.values().any(|r| r.writing))
    }

    /// Quitting: every child is asked to cancel (the line `cancel`, which the command line passes to
    /// an elevated copy through its cancel file, and its input is closed), given `grace` to end by
    /// itself, and only then killed. Returns how many had to be killed.
    pub fn stop_all(&self, grace: Duration) -> usize {
        for r in self.0.lock().unwrap().values_mut() {
            if let Some(s) = r.stdin.as_mut() {
                let _ = s.write_all(b"cancel\n");
                let _ = s.flush();
            }
            r.stdin = None;
        }
        let end = Instant::now() + grace;
        while Instant::now() < end && !self.0.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut killed = 0;
        for r in self.0.lock().unwrap().values_mut() {
            let _ = r.child.kill();
            killed += 1;
        }
        // The reader threads see the end and remove the runs.
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end && !self.0.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        killed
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

    fn wait_for(rx: &mpsc::Receiver<String>, what: &str) -> String {
        loop {
            let m = rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| panic!("never saw {what}"));
            if m.contains(what) {
                return m;
            }
        }
    }

    #[test]
    fn only_a_disk_write_with_bytes_counts_as_writing() {
        assert!(is_write_line(
            r#"{"event":"progress","phase":"write","done_bytes":10,"total_bytes":100}"#
        ));
        assert!(is_write_line(
            r#"{"event":"progress","phase":"restore","done_bytes":10}"#
        ));
        assert!(!is_write_line(
            r#"{"event":"progress","phase":"write","done_bytes":0}"#
        ));
        assert!(!is_write_line(
            r#"{"event":"progress","phase":"backup","done_bytes":10}"#
        ));
        assert!(!is_write_line(r#"{"event":"info","phase":"write"}"#));
        assert!(!is_write_line("not json"));
    }

    #[test]
    fn quitting_cancels_a_listening_child_and_waits_for_it() {
        let d = tempfile::tempdir().unwrap();
        let cli = fake(
            d.path(),
            r#"echo '{"event":"info","code":"listening"}'; read l; echo "{\"event\":\"error\",\"code\":\"cancelled\",\"got\":\"$l\"}"; exit 1"#,
        );
        let (tx, rx) = mpsc::channel();
        let runs = Runs::default();
        runs.start(Arc::new(Chan(Mutex::new(tx))), &cli, "i1", &[], &[])
            .unwrap();
        wait_for(&rx, "listening");
        assert_eq!(runs.status(), (1, false));
        assert_eq!(
            runs.stop_all(Duration::from_secs(5)),
            0,
            "nobody was killed"
        );
        assert!(wait_for(&rx, "cancelled").contains(r#""got":"cancel""#));
        assert!(wait_for(&rx, "exit").contains("exit Some(1)"));
        assert_eq!(runs.status().0, 0);
    }

    #[test]
    fn a_child_that_ignores_the_cancel_is_killed_after_the_grace() {
        let d = tempfile::tempdir().unwrap();
        let cli = fake(
            d.path(),
            r#"echo '{"event":"info","code":"stuck"}'; exec sleep 60"#,
        );
        let (tx, rx) = mpsc::channel();
        let runs = Runs::default();
        runs.start(Arc::new(Chan(Mutex::new(tx))), &cli, "k1", &[], &[])
            .unwrap();
        wait_for(&rx, "stuck");
        let t = Instant::now();
        assert_eq!(runs.stop_all(Duration::from_millis(300)), 1);
        assert!(t.elapsed() < Duration::from_secs(5));
        assert_eq!(runs.status().0, 0);
        wait_for(&rx, "exit");
    }

    #[test]
    fn a_run_that_writes_a_disk_is_known_so_that_quitting_can_ask_first() {
        let d = tempfile::tempdir().unwrap();
        let cli = fake(
            d.path(),
            r#"echo '{"event":"progress","phase":"write","done_bytes":5,"total_bytes":9}'; read l; exit 1"#,
        );
        let (tx, rx) = mpsc::channel();
        let runs = Runs::default();
        runs.start(Arc::new(Chan(Mutex::new(tx))), &cli, "w1", &[], &[])
            .unwrap();
        wait_for(&rx, "progress");
        let t = Instant::now();
        while !runs.status().1 && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(runs.status(), (1, true));
        runs.stop_all(Duration::from_secs(5));
        assert_eq!(runs.status().0, 0);
    }
}
