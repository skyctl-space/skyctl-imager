//! Output: human text by default, or with `--json` one JSON object per line on stdout (the
//! event stream a window renders). Every event has an `event` field:
//!
//! - `info` / `warning`: `message`, and a stable `code` when the step has one (`rpiboot_rom_seen`, `disk_selected`, `backup_checked`...); a window decides by `code`, never by `message`
//! - `gate`: `passed`, `identity8`, `checks` (`id`, `ok`, `overridable`, `message`): the backup's check before anything is erased
//! - `elevate`: `state` (`asking`, `granted`, `denied`): the administrator prompt of `--elevate`
//! - `prompt`: `code`, `message`: something the person must do now (press the reset button...)
//! - `ack_required`: `flag`, `acknowledgements` (id and text): what must be accepted first
//! - `backup_unexpected_overridden`: `reasons`: a flash goes on over a backup that failed its "looks like stock" checks, because the person gave both override flags
//! - `plan`: `items`, the writes a flash would send
//! - `progress`: `phase`, `done_bytes`, `total_bytes`, `bytes_per_sec`, `parts`
//! - `result`: `command` and the command's fields; always the last event of a success
//! - `error`: `code` (stable), `message`, `next` (what to do), `next_code` (`retry`, `power_cycle_and_retry`, `make_backup`, `show_disks`, `contact_zwo`, `download_again`, `none`), always the last event of a failure
//!
//! Exit codes: 0 done, 1 failed, 2 not acknowledged or a bad command line, 3 no box (or Maskrom; or `rescue` on a box that is not in Maskrom).

use serde_json::{Value, json};
use std::io::Write;
use std::time::{Duration, Instant};

pub struct Out {
    pub json: bool,
    last_progress: Option<Instant>,
    last_state: String,
}

impl Out {
    pub fn new(json: bool) -> Out {
        Out {
            json,
            last_progress: None,
            last_state: String::new(),
        }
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
            println!("{message}");
        }
    }

    /// An `info` with a stable code.
    pub fn info_c(&self, code: &str, message: &str) {
        if self.json {
            self.line(&json!({"event":"info","code":code,"message":message}));
        } else {
            println!("{message}");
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
            println!("{message}");
        }
    }

    pub fn warning_c(&self, code: &str, message: &str) {
        if self.json {
            self.line(&json!({"event":"warning","code":code,"message":message}));
        } else {
            eprintln!("warning: {message}");
        }
    }

    pub fn warning(&self, message: &str) {
        if self.json {
            self.line(&json!({"event":"warning","message":message}));
        } else {
            eprintln!("warning: {message}");
        }
    }

    /// A named event with fields (`backup_unexpected_overridden`...). Human mode shows nothing of its own: the caller warns.
    pub fn event(&self, name: &str, mut fields: Value) {
        if self.json {
            fields["event"] = json!(name);
            self.line(&fields);
        }
    }

    /// A prompt with a number of seconds (`gate_pause`).
    pub fn prompt_seconds(&self, code: &str, message: &str, seconds: u64) {
        if self.json {
            self.line(&json!({"event":"prompt","code":code,"message":message,"seconds":seconds}));
        } else {
            println!("==> {message}");
        }
    }

    pub fn prompt(&self, code: &str, message: &str) {
        if self.json {
            self.line(&json!({"event":"prompt","code":code,"message":message}));
        } else {
            println!("==> {message}");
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
            println!("Before anything is written you must accept:");
            for (_, t) in acks {
                println!("  - {t}");
            }
        }
    }

    pub fn plan(&self, items: &[skyctl_imager_core::flash::PlanItem]) {
        if self.json {
            self.line(&json!({"event":"plan","items":items}));
        } else {
            println!("Writes planned (all inside the allowed partitions):");
            for i in items {
                println!(
                    "  {:<6} {:<8} {} ({} bytes)",
                    i.kind, i.partition, i.label, i.bytes
                );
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
        let changed = state != self.last_state;
        let due = self
            .last_progress
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        let finished = p.done_bytes >= p.total_bytes;
        if !(changed || due && (self.json || finished)) {
            return;
        }
        self.last_state = state;
        self.last_progress = Some(Instant::now());
        if self.json {
            self.line(&json!({"event":"progress","phase":p.phase,"done_bytes":p.done_bytes,"total_bytes":p.total_bytes,
                "bytes_per_sec":p.bytes_per_sec.round(),"parts":p.parts}));
        } else if changed {
            let pct = (p.done_bytes * 100)
                .checked_div(p.total_bytes)
                .unwrap_or(100);
            println!("  [{}] {pct}%", p.phase);
        }
    }

    /// A progress update of one number of bytes out of a total (fingerprint, bundle check).
    pub fn simple_progress(&mut self, phase: &str, done: u64, total: u64) {
        let due = self
            .last_progress
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        if !(due || done >= total) || (!self.json && done < total) {
            return;
        }
        self.last_progress = Some(Instant::now());
        if self.json {
            self.line(
                &json!({"event":"progress","phase":phase,"done_bytes":done,"total_bytes":total}),
            );
        }
    }

    pub fn result(&self, command: &str, mut fields: Value, human: &[String]) {
        if self.json {
            fields["event"] = json!("result");
            fields["command"] = json!(command);
            self.line(&fields);
        } else {
            for l in human {
                println!("{l}");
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
            eprintln!("error [{code}]: {message}");
            if let Some(n) = next {
                eprintln!("{n}");
            }
        }
    }
}
