//! A log of every run: the exact command line, every event the command line printed, its
//! standard error and its exit code, in one file per run. Passwords and password hashes are
//! never written. Only the last [`KEEP`] files are kept.

use serde_json::Value;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::cli::Sink;

/// How many run logs are kept.
pub const KEEP: usize = 50;

/// Where the logs go: the place each system keeps an application's logs.
pub fn log_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    if let Some(p) = std::env::var_os("SKYCTL_IMAGER_LOGS") {
        return PathBuf::from(p);
    }
    if cfg!(target_os = "macos") {
        home.join("Library/Logs/SkyCtl Imager")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or(home)
            .join("SkyCtl Imager")
            .join("Logs")
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state"))
            .join("skyctl-imager/logs")
    }
}

/// `YYYYMMDD-HHMMSSZ` (UTC) for a Unix time.
pub fn stamp(secs: u64) -> String {
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The command's own name in a command line: the first word that is neither a flag nor a flag's value.
pub fn action_of(args: &[String]) -> String {
    // Every global flag of the command line that takes a value (`--library <DIR>` is the one that
    // used to give logs named after the library's folder).
    const WITH_VALUE: [&str; 8] = [
        "--box",
        "--boot-files",
        "--wait",
        "--sim",
        "--sim-disk",
        "--sim-disks",
        "--sim-fail-write-after",
        "--library",
    ];
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
        } else if WITH_VALUE.contains(&a.as_str()) {
            skip = true;
        } else if !a.starts_with('-') {
            return a
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(40)
                .collect();
        }
    }
    "run".into()
}

/// A text with every password hash replaced (a crypt hash starts with `$6$`, `$5$`, `$y$`, `$2b$`...).
pub fn redact_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('$') {
        let tail = &rest[i..];
        let is_hash = ["$6$", "$5$", "$y$", "$2a$", "$2b$", "$2y$", "$1$"]
            .iter()
            .any(|p| tail.starts_with(p));
        out.push_str(&rest[..i]);
        if is_hash {
            let end = tail
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '\\')
                .unwrap_or(tail.len());
            out.push_str("<redacted>");
            rest = &tail[end..];
        } else {
            out.push('$');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

fn secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    k.contains("password")
        || k.contains("secret")
        || k.contains("token")
        || k.contains("psk")
        || k == "hash"
}

fn redact_value(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if secret_key(k) && x.is_string() {
                    *x = Value::String("<redacted>".into());
                } else {
                    redact_value(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(redact_value),
        Value::String(s) => *s = redact_text(s),
        _ => {}
    }
}

/// One line of the command line's output, safe to keep.
pub fn redact_line(line: &str) -> String {
    match serde_json::from_str::<Value>(line) {
        Ok(mut v) => {
            redact_value(&mut v);
            v.to_string()
        }
        Err(_) => redact_text(line),
    }
}

/// The arguments as one line; the value after a password flag is hidden.
pub fn redact_args(args: &[String]) -> String {
    let mut hide = false;
    args.iter()
        .map(|a| {
            let r = if hide {
                "<redacted>".to_string()
            } else {
                redact_text(a)
            };
            hide = a.starts_with("--") && secret_key(a);
            if r.contains(' ') { format!("{r:?}") } else { r }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Deletes the oldest logs beyond `keep` (names begin with the stamp, so the order is the age).
pub fn prune(dir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "log"))
        .collect();
    names.sort();
    let extra = names.len().saturating_sub(keep);
    for p in names.into_iter().take(extra) {
        let _ = std::fs::remove_file(p);
    }
}

/// A sink that writes each line it passes on to the run's log file.
pub struct Logged {
    inner: Arc<dyn Sink>,
    file: Mutex<File>,
}

impl Logged {
    /// Starts the log of one run in `dir`; None when the file cannot be made (the run goes on unlogged).
    pub fn start(
        inner: Arc<dyn Sink>,
        dir: &Path,
        cli: &Path,
        args: &[String],
        version: &str,
        secs: u64,
    ) -> Option<Arc<dyn Sink>> {
        std::fs::create_dir_all(dir).ok()?;
        prune(dir, KEEP.saturating_sub(1));
        let mut name = format!("{}-{}.log", stamp(secs), action_of(args));
        let mut n = 1;
        while dir.join(&name).exists() {
            n += 1;
            name = format!("{}-{}-{n}.log", stamp(secs), action_of(args));
        }
        let mut f = File::create(dir.join(name)).ok()?;
        let _ = writeln!(f, "# SkyCtl Imager window {version}");
        let _ = writeln!(f, "# started {}", stamp(secs));
        let _ = writeln!(f, "$ {} {}", cli.display(), redact_args(args));
        Some(Arc::new(Logged {
            inner,
            file: Mutex::new(f),
        }))
    }

    fn put(&self, s: &str) {
        if let Ok(mut f) = self.file.lock() {
            let _ = writeln!(f, "{s}");
            let _ = f.flush();
        }
    }
}

impl Sink for Logged {
    fn line(&self, id: &str, line: &str) {
        self.put(&format!("out {}", redact_line(line)));
        self.inner.line(id, line);
    }
    fn exit(&self, id: &str, code: Option<i32>, stderr: &str) {
        for l in stderr.lines() {
            self.put(&format!("err {}", redact_text(l)));
        }
        self.put(&format!(
            "# exit {}",
            code.map_or("none".to_string(), |c| c.to_string())
        ));
        self.inner.exit(id, code, stderr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stamp_is_utc_and_sorts_by_time() {
        assert_eq!(stamp(0), "19700101-000000Z");
        assert_eq!(stamp(1_798_502_400 + 3661), "20261229-010101Z");
        assert!(stamp(1_000_000_000) < stamp(1_800_000_000));
    }

    #[test]
    fn the_action_skips_flags_and_their_values() {
        let a: Vec<String> = [
            "--json",
            "--box",
            "asiair-plus-cm4",
            "--real-usb",
            "flash",
            "x",
        ]
        .map(String::from)
        .into();
        assert_eq!(action_of(&a), "flash");
        assert_eq!(action_of(&["--json".to_string()]), "run");
    }

    #[test]
    fn the_library_folder_does_not_name_the_log() {
        let v = |a: &[&str]| -> Vec<String> { a.iter().map(|s| s.to_string()).collect() };
        for (args, want) in [
            (
                v(&[
                    "--json",
                    "--box",
                    "asiair-plus-cm4",
                    "--real-usb",
                    "--wait",
                    "600",
                    "--library",
                    "/Volumes/Extreme Pro/SkyCtl Library",
                    "identify",
                ]),
                "identify",
            ),
            (
                v(&["--json", "--library", "/x y", "library", "list"]),
                "library",
            ),
            (
                v(&[
                    "--json",
                    "--sim-disks",
                    "/s.json",
                    "--wait",
                    "3",
                    "flash",
                    "/b.tar",
                ]),
                "flash",
            ),
        ] {
            assert_eq!(action_of(&args), want);
        }
    }

    #[test]
    fn passwords_and_hashes_never_reach_the_log() {
        let l = r#"{"event":"info","password_hash":"$6$salt$abcdef","note":"hash $6$s$zz done","n":{"hotspot_password":"hunter2"}}"#;
        let r = redact_line(l);
        assert!(
            !r.contains("abcdef") && !r.contains("hunter2") && !r.contains("$6$"),
            "{r}"
        );
        assert!(r.contains("done"));
        assert_eq!(redact_text("plain $5 text"), "plain $5 text");
        let args: Vec<String> = ["flash", "--password", "hunter2", "--x", "$y$j9T$k$h"]
            .map(String::from)
            .into();
        let r = redact_args(&args);
        assert!(!r.contains("hunter2") && !r.contains("j9T"), "{r}");
    }

    #[test]
    fn only_the_newest_logs_are_kept() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..8 {
            std::fs::write(d.path().join(format!("2026010{i}-000000Z-flash.log")), "x").unwrap();
        }
        std::fs::write(d.path().join("notes.txt"), "x").unwrap();
        prune(d.path(), 5);
        let mut left: Vec<String> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into())
            .collect();
        left.sort();
        assert_eq!(left.len(), 6);
        assert!(
            left.contains(&"notes.txt".to_string())
                && left.contains(&"20260107-000000Z-flash.log".to_string())
        );
        assert!(!left.contains(&"20260102-000000Z-flash.log".to_string()));
    }

    struct Null;
    impl Sink for Null {
        fn line(&self, _: &str, _: &str) {}
        fn exit(&self, _: &str, _: Option<i32>, _: &str) {}
    }

    #[test]
    fn a_run_is_written_with_its_command_line_events_stderr_and_exit() {
        let d = tempfile::tempdir().unwrap();
        let s = Logged::start(
            Arc::new(Null),
            d.path(),
            Path::new("/x/cli"),
            &["--json".into(), "flash".into()],
            "0.1.0",
            0,
        )
        .unwrap();
        s.line("r", r#"{"event":"info","code":"a"}"#);
        s.exit("r", Some(3), "oops\n");
        let f = std::fs::read_dir(d.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert!(f.file_name().to_string_lossy().ends_with("-flash.log"));
        let t = std::fs::read_to_string(f.path()).unwrap();
        assert!(
            t.contains("$ /x/cli --json flash")
                && t.contains("out {")
                && t.contains("err oops")
                && t.contains("# exit 3"),
            "{t}"
        );
    }
}
