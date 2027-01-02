//! Output: human text by default, or with `--json` one JSON object per line on stdout (the
//! event stream a window renders). Every event has an `event` field:
//!
//! - `info` / `warning`: `message`, and a stable `code` when the step has one (`rpiboot_rom_seen`, `disk_selected`, `backup_checked`...); a window decides by `code`, never by `message`
//! - `gate`: `passed`, `identity8`, `checks` (`id`, `ok`, `overridable`, `message`; a failed `box_identity` is never overridable by the ordinary flags): the backup's check before anything is erased
//! - `elevate`: `state` (`asking`, `granted`, `denied`): the administrator prompt of `--elevate`
//! - `prompt`: `code`, `message`: something the person must do now (press the reset button...)
//! - `ack_required`: `flag`, `acknowledgements` (id and text): what must be accepted first
//! - `backup_unexpected_overridden`: `reasons`: a flash goes on over a backup that failed its "looks like stock" checks, because the person gave both override flags
//! - `plan`: `items`, the writes a flash would send
//! - `phase`: `code`, `state` (`start` with `message` and, where it is known, `total_bytes` and `expect`, the usual time; `done` with `elapsed_secs`): every long or waiting step says when it starts and when it ends, in text mode as a line of its own ("Checking the backup (31.3 GB: both checksums, about 5-8 min)...", "  done in 6 min 12 s"). Codes: `verify_bundle`, `verify_backup`, `inspect_backup`, `read_firmware`, `wait_box`, `rpiboot_serve`, `wait_disk`, `backup`, `gate_pause`, `write`, `verify_expected`, `read_back`, `eject`
//! - `wait`: `code`, `elapsed_secs`, `limit_secs`: a heartbeat of a step that waits for the person or the box (about once a second)
//! - `progress`: `phase`, `done_bytes`, `total_bytes`, `bytes_per_sec`, `parts`
//! - `result`: `command` and the command's fields; always the last event of a success
//! - `error`: `code` (stable), `message`, `next` (what to do), `next_code` (`retry`, `power_cycle_and_retry`, `make_backup`, `show_disks`, `contact_zwo`, `download_again`, `eject_then_boot_or_verify` (the whole image was written but not checked: eject and boot it, or run `verify`), `grant_access` (a file could not be read: the system's privacy controls, see `error` code `unreadable`), `none`), always the last event of a failure
//!
//! Exit codes: 0 done, 1 failed, 2 not acknowledged or a bad command line, 3 no box (or Maskrom; or `rescue` on a box that is not in Maskrom).

use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

/// The step that is running now, in text mode.
struct Phase {
    code: String,
    started: Instant,
    last_line: Option<Instant>,
    /// A `\r` line is on the screen (a terminal): it is wiped before anything else is printed.
    cr_pending: bool,
}

pub struct Out {
    pub json: bool,
    last_progress: Option<Instant>,
    last_state: String,
    /// Standard output is a terminal: progress redraws one line with `\r`; otherwise a plain line every `plain_every`.
    tty: bool,
    plain_every: Duration,
    phase: RefCell<Option<Phase>>,
    last_wait: std::cell::Cell<Option<Instant>>,
}

/// "6 min 12 s", "45 s", "1 h 02 min".
pub fn human_secs(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s")
    } else if secs < 3600 {
        format!("{} min {:02} s", secs / 60, secs % 60)
    } else {
        format!("{} h {:02} min", secs / 3600, secs % 3600 / 60)
    }
}

fn gb(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} GB", n as f64 / 1e9)
    } else {
        format!("{:.1} MB", n as f64 / 1e6)
    }
}

/// "about 5-8 min" for `bytes` at between `lo` and `hi` MB/s.
fn about(bytes: u64, lo_mbps: f64, hi_mbps: f64) -> String {
    let fast = bytes as f64 / (hi_mbps * 1e6);
    let slow = bytes as f64 / (lo_mbps * 1e6);
    if slow < 90.0 {
        return "under 2 min".into();
    }
    let (a, b) = (
        (fast / 60.0).round().max(1.0),
        (slow / 60.0).round().max(1.0),
    );
    if a >= b {
        format!("about {a} min")
    } else {
        format!("about {a}-{b} min")
    }
}

/// What a byte phase says when it starts, with the usual time (from what was measured on real
/// hardware: a CM4's eMMC over rpiboot writes at about 20-35 MB/s, a checksum pass runs at 65-110 MB/s).
fn phase_text(code: &str, total: u64) -> Option<(String, String)> {
    let (text, expect) = match code {
        "verify_bundle" => (
            format!("Checking the system bundle ({}: its checksums", gb(total)),
            about(total, 65.0, 110.0),
        ),
        "verify_backup" => (
            format!("Checking the backup ({}: both checksums", gb(total)),
            about(total, 65.0, 110.0),
        ),
        "backup" => (
            format!("Reading the whole disk into a backup ({}", gb(total)),
            about(total, 20.0, 35.0),
        ),
        "restore" | "write" => (
            format!("Erasing and writing the disk ({}", gb(total)),
            about(total, 20.0, 35.0),
        ),
        "verify_expected" => (
            format!("Working out what the disk should hold ({}", gb(total)),
            about(total, 65.0, 110.0),
        ),
        "read_back" => (
            format!("Reading the disk back to compare it ({}", gb(total)),
            about(total, 25.0, 40.0),
        ),
        _ => return None,
    };
    Some((format!("{text}, {expect})..."), expect))
}

/// Where the Android app is published. Change it here (and in the window's `links.ts`) when it moves.
pub const PHONE_APP_ANDROID_URL: &str = "https://github.com/skyctl-space/skyctl-android/releases";

impl Out {
    pub fn new(json: bool) -> Out {
        // `SKYCTL_IMAGER_PROGRESS=tty|plain` and `..._EVERY_MS` are for the tests.
        let tty = match std::env::var("SKYCTL_IMAGER_PROGRESS").as_deref() {
            Ok("tty") => true,
            Ok("plain") => false,
            _ => std::io::stdout().is_terminal(),
        };
        let plain_every = std::env::var("SKYCTL_IMAGER_PROGRESS_EVERY_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .map(Duration::from_millis)
            .unwrap_or(Duration::from_secs(10));
        Out {
            json,
            last_progress: None,
            last_state: String::new(),
            tty,
            plain_every,
            phase: RefCell::new(None),
            last_wait: std::cell::Cell::new(None),
        }
    }

    /// Wipes a `\r` progress line before another line is printed over it.
    fn clear_cr(&self) {
        if let Some(p) = self.phase.borrow_mut().as_mut()
            && p.cr_pending
        {
            let mut so = std::io::stdout().lock();
            let _ = write!(so, "\r\x1b[2K");
            let _ = so.flush();
            p.cr_pending = false;
        }
    }

    /// One line of text (human mode).
    fn say(&self, text: &str) {
        self.clear_cr();
        println!("{text}");
    }

    fn say_err(&self, text: &str) {
        self.clear_cr();
        eprintln!("{text}");
    }

    /// Text mode: a line now; a `\r` redraw on a terminal (at most every 250 ms) or a plain line every `plain_every`.
    fn status_line(&self, line: &str, force: bool) {
        let mut ph = self.phase.borrow_mut();
        let Some(p) = ph.as_mut() else {
            return;
        };
        let due = p.last_line.is_none_or(|t| {
            t.elapsed()
                >= if self.tty {
                    Duration::from_millis(250)
                } else {
                    self.plain_every
                }
        });
        if !(due || force) {
            return;
        }
        p.last_line = Some(Instant::now());
        let mut so = std::io::stdout().lock();
        if self.tty {
            let _ = write!(so, "\r\x1b[2K{line}");
            p.cr_pending = true;
        } else {
            let _ = writeln!(so, "{line}");
        }
        let _ = so.flush();
    }

    /// Starts a step: says what it is, and how long it usually takes, before it begins.
    pub fn phase_begin(&self, code: &str, text: &str, total_bytes: Option<u64>, expect: &str) {
        self.phase_end();
        if self.json {
            let mut v = json!({"event":"phase","code":code,"state":"start","message":text});
            if let Some(t) = total_bytes {
                v["total_bytes"] = json!(t);
            }
            if !expect.is_empty() {
                v["expect"] = json!(expect);
            }
            self.line(&v);
        } else {
            self.say(text);
        }
        *self.phase.borrow_mut() = Some(Phase {
            code: code.to_string(),
            started: Instant::now(),
            last_line: None,
            cr_pending: false,
        });
    }

    /// Starts a step that moves bytes, with the words of the table (`phase_text`).
    pub fn phase_bytes(&self, code: &str, total: u64) {
        if let Some((text, expect)) = phase_text(code, total) {
            self.phase_begin(code, &text, Some(total), &expect);
        }
    }

    pub fn phase_code(&self) -> Option<String> {
        self.phase.borrow().as_ref().map(|p| p.code.clone())
    }

    /// A step of the plan that is not run, and why: `short` names it ("Checking the backup"),
    /// `reason` says why ("already checked 1 h ago"). `checked_unix` is when the thing it relied on
    /// happened (the window shows "already checked at 19:12"). Every item of a `run_plan` ends
    /// done, skipped (this) or failed; none stays blank.
    pub fn phase_skipped(&self, code: &str, short: &str, reason: &str, checked_unix: Option<u64>) {
        self.phase_skipped_say(code, short, reason, checked_unix, true);
    }

    /// As [`Out::phase_skipped`]; `say` false keeps the text mode silent (the event is still sent).
    pub fn phase_skipped_say(
        &self,
        code: &str,
        short: &str,
        reason: &str,
        checked_unix: Option<u64>,
        say: bool,
    ) {
        self.phase_end();
        if self.json {
            let mut v = json!({"event":"phase","code":code,"state":"skipped","message":short,"reason":reason});
            if let Some(t) = checked_unix {
                v["checked_unix"] = json!(t);
            }
            self.line(&v);
        } else if say {
            self.say(&format!("{short}... {reason}, skipped"));
        }
    }

    /// Ends the running step, if any: "  done in 6 min 12 s".
    pub fn phase_end(&self) {
        self.phase_end_with("");
    }

    pub fn phase_end_with(&self, extra: &str) {
        self.clear_cr();
        let Some(p) = self.phase.borrow_mut().take() else {
            return;
        };
        let secs = p.started.elapsed().as_secs();
        if self.json {
            self.line(&json!({"event":"phase","code":p.code,"state":"done","elapsed_secs":secs}));
        } else {
            let e = if extra.is_empty() {
                String::new()
            } else {
                format!(" ({extra})")
            };
            println!("  done in {}{e}", human_secs(secs));
        }
    }

    /// A step that waits for the person or the box: "waiting 45 s of up to 2 min" (a `wait` event for a window).
    pub fn waiting(&self, what: &str, elapsed: Duration, limit: Duration) {
        let Some(code) = self.phase_code() else {
            return;
        };
        let (e, l) = (elapsed.as_secs(), limit.as_secs());
        if self.json {
            let due = self
                .last_wait
                .get()
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(900));
            if due {
                self.last_wait.set(Some(Instant::now()));
                self.line(&json!({"event":"wait","code":code,"elapsed_secs":e,"limit_secs":l}));
            }
        } else {
            self.status_line(
                &format!(
                    "  [waiting {} of up to {}] {what}",
                    human_secs(e),
                    human_secs(l)
                ),
                false,
            );
        }
    }

    /// The progress of a byte phase in text mode: percent, bytes, rate, ETA.
    fn text_progress(&self, code: &str, done: u64, total: u64) {
        let (elapsed, known) = match self.phase.borrow().as_ref() {
            Some(p) if p.code == code => (p.started.elapsed().as_secs_f64(), true),
            _ => (0.0, false),
        };
        if !known {
            return;
        }
        let pct = (done * 100).checked_div(total).unwrap_or(100);
        let rate = done as f64 / elapsed.max(0.001);
        let eta = if rate > 1.0 && total > done {
            format!(
                "  ETA {}",
                human_secs(((total - done) as f64 / rate).round() as u64)
            )
        } else {
            String::new()
        };
        self.status_line(
            &format!(
                "  [{pct:>3}%] {} / {}  {:.1} MB/s{eta}",
                gb(done),
                gb(total),
                rate / 1e6
            ),
            false,
        );
    }

    fn line(&self, v: &Value) {
        let mut so = std::io::stdout().lock();
        let _ = writeln!(so, "{v}");
        let _ = so.flush();
    }

    pub fn info(&self, message: &str) {
        if self.json {
            self.line(&json!({"event":"info","message":message}));
        } else {
            self.say(message);
        }
    }

    /// An `info` with a stable code.
    pub fn info_c(&self, code: &str, message: &str) {
        if self.json {
            self.line(&json!({"event":"info","code":code,"message":message}));
        } else {
            self.say(message);
        }
    }

    /// An `info` with a code and more fields (`folder`...).
    pub fn info_with(&self, code: &str, message: &str, mut fields: Value) {
        if self.json {
            fields["event"] = json!("info");
            fields["code"] = json!(code);
            fields["message"] = json!(message);
            self.line(&fields);
        } else {
            self.say(message);
        }
    }

    pub fn warning_c(&self, code: &str, message: &str) {
        if self.json {
            self.line(&json!({"event":"warning","code":code,"message":message}));
        } else {
            self.say_err(&format!("warning: {message}"));
        }
    }

    pub fn warning(&self, message: &str) {
        if self.json {
            self.line(&json!({"event":"warning","message":message}));
        } else {
            self.say_err(&format!("warning: {message}"));
        }
    }

    /// A named event with fields (`backup_unexpected_overridden`...). Human mode shows nothing of its own: the caller warns.
    pub fn event(&self, name: &str, mut fields: Value) {
        if self.json {
            fields["event"] = json!(name);
            self.line(&fields);
        }
    }

    pub fn prompt(&self, code: &str, message: &str) {
        if self.json {
            self.line(&json!({"event":"prompt","code":code,"message":message}));
        } else {
            self.say(&format!("==> {message}"));
        }
    }

    /// The plan of a run, said before anything starts: `steps` are (stable code, sentence).
    pub fn run_plan(&self, intro: &str, steps: &[(&str, String)]) {
        if self.json {
            let items: Vec<Value> = steps
                .iter()
                .map(|(c, t)| json!({"code":c,"message":t}))
                .collect();
            self.line(&json!({"event":"run_plan","message":intro,"steps":items}));
        } else {
            self.say(intro);
            for (i, (_, t)) in steps.iter().enumerate() {
                self.say(&format!("  {}) {t}", i + 1));
            }
            self.say("");
        }
    }

    /// What to do after the run: `steps` are sentences (text mode numbers them; the JSON `next_steps` event carries them).
    /// Call it twice around `result`: the JSON event goes before the result (which stays the last event), the text after it.
    pub fn next_steps(&self, code: &str, intro: &str, steps: &[String], after_result: bool) {
        if self.json == after_result {
            return;
        }
        if self.json {
            self.line(&json!({"event":"next_steps","code":code,"message":intro,"steps":steps}));
        } else {
            self.say("");
            self.say(intro);
            for (i, t) in steps.iter().enumerate() {
                self.say(&format!("  {}) {t}", i + 1));
            }
        }
    }

    /// One plain line after a SkyCtl OS write: the phone apps (text mode only; the window draws its own card).
    pub fn phone_apps_hint(&self) {
        if self.json {
            return;
        }
        self.say("");
        self.say(&format!(
            "To control the box from your phone: the SkyCtl app finds it on your network, or through its hotspot. Android: {PHONE_APP_ANDROID_URL} (iPhone and iPad: coming soon)."
        ));
    }

    /// Seconds since the running step started.
    pub fn phase_elapsed(&self) -> Duration {
        self.phase
            .borrow()
            .as_ref()
            .map(|p| p.started.elapsed())
            .unwrap_or_default()
    }

    /// A prompt a window needs as an event; in text mode the step's own line says it.
    pub fn prompt_json_only(&self, code: &str, message: &str, seconds: Option<u64>) {
        if self.json {
            let mut v = json!({"event":"prompt","code":code,"message":message});
            if let Some(s) = seconds {
                v["seconds"] = json!(s);
            }
            self.line(&v);
        }
    }

    pub fn ack_required(&self, flag: &str, acks: &[(String, String)]) {
        if self.json {
            let items: Vec<Value> = acks
                .iter()
                .map(|(id, text)| json!({"id":id,"text":text}))
                .collect();
            self.line(&json!({"event":"ack_required","flag":flag,"acknowledgements":items}));
        } else {
            self.say("Before anything is written you must accept:");
            for (_, t) in acks {
                self.say(&format!("  - {t}"));
            }
        }
    }

    pub fn plan(&self, items: &[skyctl_imager_core::flash::PlanItem]) {
        if self.json {
            self.line(&json!({"event":"plan","items":items}));
        } else {
            self.say("Writes planned (all inside the allowed partitions):");
            for i in items {
                self.say(&format!(
                    "  {:<6} {:<8} {} ({} bytes)",
                    i.kind, i.partition, i.label, i.bytes
                ));
            }
        }
    }

    /// A progress update. Throttled; a change of part state always passes.
    pub fn progress(&mut self, p: &skyctl_imager_core::Progress) {
        let state = format!(
            "{}:{}",
            p.phase,
            p.parts
                .iter()
                .map(|x| x.state.as_str())
                .collect::<Vec<_>>()
                .join(",")
        );
        if p.phase.starts_with("write") && p.done_bytes > 0 {
            crate::cancel::mark_write_started();
        }
        if p.phase == "eject" {
            self.phase_begin(
                "eject",
                "Ejecting the disk (a few seconds)...",
                None,
                "a few seconds",
            );
            return;
        }
        self.track(&p.phase, p.done_bytes, p.total_bytes);
        let changed = state != self.last_state;
        let due = self
            .last_progress
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        if self.json && (changed || due) {
            self.last_state = state;
            self.last_progress = Some(Instant::now());
            self.line(&json!({"event":"progress","phase":p.phase,"done_bytes":p.done_bytes,"total_bytes":p.total_bytes,
                "bytes_per_sec":p.bytes_per_sec.round(),"parts":p.parts}));
        }
    }

    /// The step of a byte job starts by itself on its first progress (when the caller did not begin it), shows its progress in text mode, and ends when it is complete.
    fn track(&self, code: &str, done: u64, total: u64) {
        if self.phase_code().as_deref() != Some(code) {
            self.phase_bytes(code, total);
        }
        if !self.json {
            self.text_progress(code, done, total);
        }
        if done >= total && total > 0 {
            self.phase_end();
        }
    }

    /// A progress update of one number of bytes out of a total (fingerprint, bundle check).
    pub fn simple_progress(&mut self, phase: &str, done: u64, total: u64) {
        self.track(phase, done, total);
        if !self.json {
            return;
        }
        let due = self
            .last_progress
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        if !(due || done >= total) {
            return;
        }
        self.last_progress = Some(Instant::now());
        self.line(&json!({"event":"progress","phase":phase,"done_bytes":done,"total_bytes":total}));
    }

    pub fn result(&self, command: &str, mut fields: Value, human: &[String]) {
        if self.json {
            fields["event"] = json!("result");
            fields["command"] = json!(command);
            self.line(&fields);
        } else {
            self.phase_end();
            for l in human {
                self.say(l);
            }
        }
    }

    pub fn error(&self, code: &str, message: &str, next: Option<&str>, next_code: &str) {
        if self.json {
            let mut v =
                json!({"event":"error","code":code,"message":message,"next_code":next_code});
            if let Some(n) = next {
                v["next"] = json!(n);
            }
            self.line(&v);
        } else {
            self.clear_cr();
            self.phase.borrow_mut().take();
            eprintln!("error [{code}]: {message}");
            if let Some(n) = next {
                eprintln!("{n}");
            }
        }
    }
}

/// "19:12": the time of day of a Unix time, in this computer's local time where it can be told (UTC otherwise, and then it says so).
pub fn clock_hhmm(unix: u64) -> String {
    #[cfg(unix)]
    {
        let t = unix as libc::time_t;
        // SAFETY: localtime_r writes only into `tm`, which is ours.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if !unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
            return format!("{:02}:{:02}", tm.tm_hour, tm.tm_min);
        }
    }
    format!("{:02}:{:02} UTC", unix % 86400 / 3600, unix % 3600 / 60)
}
