//! The walkthrough as a state machine. The screens (the web page in `ui/`) only render
//! [`View`] and send [`Act`]s; every rule (what is greyed, when a step moves on, what is
//! written) lives here, so the tests drive the whole walkthrough without a window.
//!
//! Every waiting step moves on when the app has seen the box itself; the person never has
//! to say "done" (mockup i03a).

use crate::backup::{self, BackupInfo, VerifiedBackup};
use crate::boxdef::{self, BoxDef};
use crate::bundle::{self, Bundle};
use crate::device::{Found, PersonStep, Transport, UsbMode};
use crate::guard::UnitLayout;
use crate::install::WriteReport;
use crate::seed::{self, Settings};
use crate::sim::SimTransport;
use crate::{Error, Progress};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Backup,
    Install,
    Restore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    ChooseBox,
    ChooseAction,
    // Back up
    BackupConnect,
    BackupCopy,
    BackupDone,
    BackupFailed,
    // Install
    ChooseSystem,
    WindowsDriver,
    ResetEnter,
    ResetLeave,
    Settings,
    Erase,
    EraseConnect,
    Writing,
    WriteFailed,
    FirstStart,
    Done,
    // Restore
    RestoreConfirm,
    RestoreConnect,
    Restoring,
    RestoreFailed,
    RestoreDone,
    // Anywhere
    NoBackupForUnit,
    Maskrom,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueEntry {
    /// `skyctl` or `base`.
    pub kind: String,
    pub title: String,
    pub version: String,
    pub base_version: String,
    pub size_bytes: u64,
    #[serde(skip)]
    pub path: Option<PathBuf>,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemChoice {
    /// `skyctl`, `base` or `file`.
    pub kind: String,
    pub title: String,
    pub version: String,
    pub base_version: String,
    pub size_bytes: u64,
    pub file_name: String,
    #[serde(skip)]
    pub path: PathBuf,
}

pub struct Config {
    pub backups_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub catalogue: Vec<CatalogueEntry>,
    /// `macos`, `windows` or `linux`.
    pub os: String,
    /// How long the box must stay away from USB after leaving download mode before the app
    /// counts it as started by itself (the reset button test).
    pub start_wait: Duration,
    pub probe_every: Duration,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ErrorView {
    pub code: String,
    pub message: String,
    /// Whether anything was written before it stopped.
    pub written_any: bool,
    pub percent: u32,
    /// The part being written or copied when it stopped.
    pub part_label: String,
    pub part_note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepView {
    pub label: String,
    /// done, now, todo, fail
    pub state: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckView {
    /// written, left_usb, network, app, bluetooth, data
    pub id: String,
    /// ok, wait, not_here (cannot be checked from this computer)
    pub state: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoxCard {
    pub id: String,
    pub card_title: String,
    pub name: String,
    pub supported: bool,
    pub drawing: String,
    pub summary: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SimView {
    pub present: Option<UsbMode>,
    pub auto: bool,
    pub read_limit: bool,
    pub fail_armed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub simulated: bool,
    pub os: String,
    pub screen: Screen,
    pub boxes: Vec<BoxCard>,
    pub box_id: Option<String>,
    pub box_name: Option<String>,
    pub action: Option<Action>,
    pub system: Option<SystemChoice>,
    pub system_error: Option<String>,
    pub custom_confirmed: bool,
    pub steps: Vec<StepView>,
    pub backups_dir: String,
    pub backups: Vec<BackupInfo>,
    pub has_checked_backup: bool,
    pub last_backup: Option<BackupInfo>,
    pub catalogue: Vec<CatalogueEntry>,
    pub settings: Settings,
    pub settings_error: Option<(String, String)>,
    pub countries: Vec<(String, String)>,
    pub erase_ticked: bool,
    pub restore_ticked: bool,
    /// The box is on USB now, in this mode (on the waiting screens).
    pub seen: Option<UsbMode>,
    pub reset_left: bool,
    pub reset_passed: bool,
    pub can_next: bool,
    pub next_reason: Option<String>,
    pub job_running: bool,
    pub progress: Option<Progress>,
    pub error: Option<ErrorView>,
    pub report: Option<WriteReport>,
    pub checks: Vec<CheckView>,
    pub data_bytes: Option<u64>,
    pub backup_bytes: Option<u64>,
    pub firmware_missing: Vec<String>,
    pub log_saved: Option<String>,
    pub sim: Option<SimView>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Act {
    ChooseBox { id: String },
    ChooseAction { action: Action },
    Next,
    Back,
    ToStart,
    Stop,
    StartBackup,
    ChooseSystem { kind: String, #[serde(default)] path: Option<String> },
    ConfirmCustom { on: bool },
    SetSettings { settings: Settings },
    TickErase { on: bool },
    StartInstall,
    WriteAgain,
    GoRestore,
    TickRestore { on: bool },
    StartRestore,
    SetBackupsDir { path: String },
    SaveLog,
    Sim { op: String },
}

struct Job {
    progress: Progress,
    outcome: Option<Result<JobDone, ErrorView>>,
}

enum JobDone {
    Backup(PathBuf),
    Write { report: WriteReport, firmware_missing: Vec<String> },
}

pub struct Session {
    cfg: Config,
    transport: Box<dyn Transport>,
    sim: Option<SimTransport>,
    boxdef: Option<&'static BoxDef>,
    action: Option<Action>,
    screen: Screen,
    system: Option<SystemChoice>,
    system_error: Option<String>,
    custom_confirmed: bool,
    settings: Settings,
    settings_error: Option<(String, String)>,
    erase_ticked: bool,
    restore_ticked: bool,
    seen: Option<Found>,
    unit: Option<UnitLayout>,
    reset_left_at: Option<Instant>,
    reset_passed: bool,
    job: Option<Arc<Mutex<Job>>>,
    cancel: Arc<AtomicBool>,
    last_progress: Option<Progress>,
    error: Option<ErrorView>,
    report: Option<WriteReport>,
    firmware_missing: Vec<String>,
    last_backup: Option<PathBuf>,
    left_usb: bool,
    network_ok: bool,
    last_probe: Option<Instant>,
    log: Vec<String>,
    log_saved: Option<String>,
}

impl Session {
    pub fn new(cfg: Config, transport: Box<dyn Transport>, sim: Option<SimTransport>) -> Session {
        let letters = crate::util::four_letters();
        let mut s = Session {
            cfg,
            transport,
            sim,
            boxdef: None,
            action: None,
            screen: Screen::ChooseBox,
            system: None,
            system_error: None,
            custom_confirmed: false,
            settings: Settings { country: String::new(), ..Default::default() },
            settings_error: None,
            erase_ticked: false,
            restore_ticked: false,
            seen: None,
            unit: None,
            reset_left_at: None,
            reset_passed: false,
            job: None,
            cancel: Arc::new(AtomicBool::new(false)),
            last_progress: None,
            error: None,
            report: None,
            firmware_missing: Vec::new(),
            last_backup: None,
            left_usb: false,
            network_ok: false,
            last_probe: None,
            log: Vec::new(),
            log_saved: None,
        };
        s.settings.wifi_name = format!("SkyCtl-{letters}");
        // One supported box: it is chosen already (mockup i01), the person only confirms.
        let supported: Vec<_> = boxdef::all().iter().filter(|b| b.supported).collect();
        if supported.len() == 1 {
            s.boxdef = Some(supported[0]);
        }
        s.log(format!(
            "SkyCtl Imager {} started ({}, {})",
            env!("CARGO_PKG_VERSION"),
            s.cfg.os,
            if s.transport.is_simulated() { "simulated box" } else { "real USB" }
        ));
        s
    }

    pub fn is_simulated(&self) -> bool {
        self.transport.is_simulated()
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    fn log(&mut self, m: impl Into<String>) {
        self.log.push(format!("{} {}", crate::util::utc_stamp(crate::util::now_unix()), m.into()));
    }

    fn backups(&self) -> Vec<BackupInfo> {
        let Some(b) = self.boxdef else { return Vec::new() };
        let sim = self.is_simulated();
        backup::list(&self.cfg.backups_dir, &b.id).into_iter().filter(|i| i.simulated == sim).collect()
    }

    /// The newest checked backup of the unit on USB (by identity).
    fn backup_for_unit(&self) -> Option<BackupInfo> {
        let unit = self.unit.as_ref()?;
        self.backups().into_iter().find(|i| i.checked && i.identity == unit.identity)
    }

    fn goto(&mut self, s: Screen) {
        self.log(format!("screen {s:?}"));
        self.screen = s;
        self.seen = None;
        let hint = match s {
            Screen::BackupConnect | Screen::ResetEnter | Screen::EraseConnect | Screen::RestoreConnect | Screen::WriteFailed => {
                PersonStep::EnterDownloadMode
            }
            Screen::ResetLeave | Screen::FirstStart => PersonStep::LeaveDownloadMode,
            _ => PersonStep::Nothing,
        };
        self.transport.hint(hint);
        if s == Screen::ResetLeave {
            self.reset_left_at = None;
            self.reset_passed = false;
        }
        if s == Screen::FirstStart {
            self.left_usb = false;
            self.network_ok = false;
        }
    }

    fn job_running(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.lock().unwrap().outcome.is_none())
    }

    /// Looks at USB (and the network) and moves the waiting steps on. Called on every view.
    pub fn tick(&mut self) {
        self.collect_job();
        let waiting_for_loader = matches!(
            self.screen,
            Screen::BackupConnect | Screen::ResetEnter | Screen::ResetLeave | Screen::EraseConnect | Screen::RestoreConnect | Screen::WriteFailed | Screen::FirstStart
        );
        if !waiting_for_loader || self.job_running() {
            return;
        }
        let found = self.transport.scan().unwrap_or_default();
        if found.iter().any(|f| f.mode == UsbMode::Maskrom) {
            self.log("a box answered in Maskrom mode: stopping");
            self.goto(Screen::Maskrom);
            return;
        }
        let loader = found.into_iter().find(|f| f.mode == UsbMode::Loader);
        match self.screen {
            Screen::BackupConnect | Screen::WriteFailed => {
                // Re-sent on every look, so a person who unplugs and tries again is followed.
                if loader.is_none() {
                    self.transport.hint(PersonStep::EnterDownloadMode);
                }
                self.seen = loader;
            }
            Screen::ResetEnter => {
                if let Some(f) = loader {
                    match self.read_unit(&f) {
                        Ok(()) => {
                            if self.backup_for_unit().is_none() {
                                self.goto(Screen::NoBackupForUnit);
                            } else {
                                self.goto(Screen::ResetLeave);
                                self.seen = Some(f);
                            }
                        }
                        Err(e) => self.log(format!("could not read the box: {e}")),
                    }
                } else {
                    self.transport.hint(PersonStep::EnterDownloadMode);
                }
            }
            Screen::ResetLeave => {
                if self.reset_passed {
                    return;
                }
                match (&loader, self.reset_left_at) {
                    (Some(_), _) => {
                        self.reset_left_at = None;
                        self.seen = loader;
                        self.transport.hint(PersonStep::LeaveDownloadMode);
                    }
                    (None, None) => {
                        self.reset_left_at = Some(Instant::now());
                        self.seen = None;
                    }
                    (None, Some(t)) => {
                        if t.elapsed() >= self.cfg.start_wait {
                            self.reset_passed = true;
                            self.log("the box left download mode and did not come back: the way back works");
                        }
                    }
                }
            }
            Screen::EraseConnect | Screen::RestoreConnect => {
                if let Some(f) = loader {
                    let restore = self.screen == Screen::RestoreConnect;
                    match self.read_unit(&f) {
                        Ok(()) if self.backup_for_unit().is_none() => self.goto(Screen::NoBackupForUnit),
                        Ok(()) => {
                            if restore {
                                self.start_restore_job(&f);
                            } else {
                                self.start_install_job(&f);
                            }
                        }
                        Err(e) => {
                            self.log(format!("could not read the box: {e}"));
                            self.fail_before_writing(&e);
                        }
                    }
                } else {
                    self.transport.hint(PersonStep::EnterDownloadMode);
                }
            }
            Screen::FirstStart => {
                if loader.is_some() {
                    self.left_usb = false;
                    self.transport.hint(PersonStep::LeaveDownloadMode);
                    return;
                }
                self.left_usb = true;
                if self.last_probe.is_none_or(|t| t.elapsed() >= self.cfg.probe_every) {
                    self.last_probe = Some(Instant::now());
                    let host = format!("{}.local", self.settings.hostname);
                    let port = if self.settings.system == "base" { 22 } else { 8080 };
                    if self.transport.probe(&host, port) {
                        self.network_ok = true;
                        self.log("the box answered on the network");
                        self.goto(Screen::Done);
                    }
                }
            }
            _ => {}
        }
    }

    fn read_unit(&mut self, f: &Found) -> crate::Result<()> {
        let b = self.boxdef.expect("box chosen");
        let mut dev = self.transport.open(&f.id)?;
        let unit = crate::guard::read_unit(dev.as_mut(), b)?;
        self.unit = Some(unit);
        Ok(())
    }

    fn fail_before_writing(&mut self, e: &Error) {
        self.error = Some(ErrorView { code: e.code().into(), message: e.to_string(), ..Default::default() });
        self.goto(if matches!(self.action, Some(Action::Restore)) { Screen::RestoreFailed } else { Screen::WriteFailed });
    }

    fn collect_job(&mut self) {
        let Some(job) = self.job.clone() else { return };
        let mut j = job.lock().unwrap();
        self.last_progress = Some(j.progress.clone());
        let Some(outcome) = j.outcome.take() else { return };
        drop(j);
        self.job = None;
        match (self.screen, outcome) {
            (Screen::BackupCopy, Ok(JobDone::Backup(folder))) => {
                self.log("backup copied and checked");
                self.last_backup = Some(folder);
                self.goto(Screen::BackupDone);
            }
            (Screen::BackupCopy, Err(e)) => {
                self.log(format!("backup stopped: {}", e.message));
                self.error = Some(e);
                self.goto(Screen::BackupFailed);
            }
            (Screen::Writing, Ok(JobDone::Write { report, firmware_missing })) => {
                self.log("install written and read back where the box allows");
                self.report = Some(report);
                self.firmware_missing = firmware_missing;
                self.goto(Screen::FirstStart);
            }
            (Screen::Writing, Err(e)) => {
                self.log(format!("install stopped: {}", e.message));
                self.error = Some(e);
                self.goto(Screen::WriteFailed);
            }
            (Screen::Restoring, Ok(JobDone::Write { report, .. })) => {
                self.log("restore written");
                self.report = Some(report);
                self.goto(Screen::RestoreDone);
            }
            (Screen::Restoring, Err(e)) => {
                self.log(format!("restore stopped: {}", e.message));
                self.error = Some(e);
                self.goto(Screen::RestoreFailed);
            }
            _ => {}
        }
    }

    fn spawn_job(&mut self, f: impl FnOnce(&dyn Fn() -> bool, &mut dyn FnMut(&Progress)) -> Result<JobDone, Error> + Send + 'static) {
        self.cancel = Arc::new(AtomicBool::new(false));
        self.error = None;
        let job = Arc::new(Mutex::new(Job { progress: Progress::default(), outcome: None }));
        self.job = Some(job.clone());
        self.last_progress = None;
        let cancel = self.cancel.clone();
        std::thread::spawn(move || {
            let is_cancelled = || cancel.load(Ordering::Relaxed);
            let j2 = job.clone();
            let mut on_progress = |p: &Progress| {
                j2.lock().unwrap().progress = p.clone();
            };
            let r = f(&is_cancelled, &mut on_progress);
            let mut j = job.lock().unwrap();
            let p = j.progress.clone();
            j.outcome = Some(r.map_err(|e| error_view(&e, &p)));
        });
    }

    fn start_backup_job(&mut self) {
        let Some(f) = self.seen.clone() else { return };
        let b = self.boxdef.unwrap();
        let mut dev = match self.transport.open(&f.id) {
            Ok(d) => d,
            Err(e) => {
                self.error = Some(error_view(&e, &Progress::default()));
                self.goto(Screen::BackupFailed);
                return;
            }
        };
        let root = self.cfg.backups_dir.clone();
        let simulated = self.is_simulated();
        self.goto(Screen::BackupCopy);
        self.spawn_job(move |cancel, progress| {
            let folder = backup::run(dev.as_mut(), backup::BackupJob { boxdef: b, root: &root, simulated, cancel, progress })?;
            Ok(JobDone::Backup(folder))
        });
    }

    fn start_install_job(&mut self, f: &Found) {
        let b = self.boxdef.unwrap();
        let Some(info) = self.backup_for_unit() else { return };
        let Some(system) = self.system.clone() else { return };
        let mut dev = match self.transport.open(&f.id) {
            Ok(d) => d,
            Err(e) => return self.fail_before_writing(&e),
        };
        let settings = self.settings.clone();
        self.goto(Screen::Writing);
        self.spawn_job(move |cancel, progress| {
            let mut pr = Progress { phase: "check_backup".into(), total_bytes: info.bytes, ..Default::default() };
            progress(&pr);
            let verified = backup::verify(&info.folder, cancel, |n| {
                pr.done_bytes += n;
                progress(&pr);
            })?;
            let bundle = Bundle::open(&system.path)?;
            let mut pr = Progress { phase: "check_image".into(), total_bytes: bundle.total_bytes(), ..Default::default() };
            progress(&pr);
            let vb = bundle::verify(&bundle, b, cancel, |n| {
                pr.done_bytes += n;
                progress(&pr);
            })?;
            let (firmware, missing) = seed::firmware_from_backup(b, &verified)?;
            let seed = seed::build(b, &settings, &firmware)?;
            let report = crate::install::run(
                dev.as_mut(),
                crate::install::InstallJob { boxdef: b, backup: &verified, bundle: &vb, seed: &seed, cancel, progress },
            )?;
            Ok(JobDone::Write { report, firmware_missing: missing })
        });
    }

    fn start_restore_job(&mut self, f: &Found) {
        let b = self.boxdef.unwrap();
        let Some(info) = self.backup_for_unit() else { return };
        let mut dev = match self.transport.open(&f.id) {
            Ok(d) => d,
            Err(e) => return self.fail_before_writing(&e),
        };
        self.goto(Screen::Restoring);
        self.spawn_job(move |cancel, progress| {
            let mut pr = Progress { phase: "check_backup".into(), total_bytes: info.bytes, ..Default::default() };
            progress(&pr);
            let verified: VerifiedBackup = backup::verify(&info.folder, cancel, |n| {
                pr.done_bytes += n;
                progress(&pr);
            })?;
            let report = crate::restore::run(dev.as_mut(), crate::restore::RestoreJob { boxdef: b, backup: &verified, cancel, progress })?;
            Ok(JobDone::Write { report, firmware_missing: Vec::new() })
        });
    }

    fn can_next(&self) -> (bool, Option<String>) {
        let no = |m: &str| (false, Some(m.to_string()));
        match self.screen {
            Screen::ChooseBox => match self.boxdef {
                Some(_) => (true, None),
                None => no("Pick the box in front of you."),
            },
            Screen::ChooseAction => match self.action {
                None => no("Pick what to do."),
                Some(a) if !self.action_open(a) => no("Back up this box first."),
                _ => (true, None),
            },
            Screen::BackupConnect => match self.seen {
                Some(_) => (true, None),
                None => no("Waiting for the box in download mode."),
            },
            Screen::ChooseSystem => match &self.system {
                None => no("Choose a system."),
                Some(s) if s.kind == "file" && !self.custom_confirmed => no("Confirm that you want to write this file."),
                _ => (true, None),
            },
            Screen::ResetLeave => {
                if self.reset_passed {
                    (true, None)
                } else {
                    no("Waiting for the box to start normally.")
                }
            }
            Screen::Settings => (true, None),
            // Windows only: the driver step cannot be done by the app yet, so it can be passed.
            Screen::WindowsDriver => (true, None),
            Screen::Erase => {
                if self.erase_ticked {
                    (true, None)
                } else {
                    no("Tick the box above first: the pictures on the box are erased.")
                }
            }
            Screen::RestoreConfirm => {
                if self.restore_ticked {
                    (true, None)
                } else {
                    no("Tick the box above first: what was installed on the box is erased.")
                }
            }
            Screen::WriteFailed => match self.seen {
                Some(_) => (true, None),
                None => no("Waiting for the box in download mode."),
            },
            _ => (false, None),
        }
    }

    fn action_open(&self, a: Action) -> bool {
        match a {
            Action::Backup => true,
            Action::Install | Action::Restore => self.backups().iter().any(|i| i.checked),
        }
    }

    pub fn act(&mut self, act: Act) -> Result<(), String> {
        self.tick();
        if self.job_running() && !matches!(act, Act::Stop | Act::Sim { .. } | Act::SaveLog) {
            return Err("a copy or write is running".into());
        }
        match act {
            Act::ChooseBox { id } => {
                let b = boxdef::find(&id).ok_or("unknown box")?;
                if !b.supported {
                    return Err("this box is not supported yet".into());
                }
                if self.boxdef.map(|x| &x.id) != Some(&b.id) {
                    self.boxdef = Some(b);
                    self.action = None;
                    self.unit = None;
                }
            }
            Act::ChooseAction { action } => {
                if self.screen != Screen::ChooseAction {
                    return Err("not now".into());
                }
                if !self.action_open(action) {
                    return Err("back up this box first".into());
                }
                self.action = Some(action);
            }
            Act::Next => {
                let (ok, why) = self.can_next();
                if !ok {
                    return Err(why.unwrap_or_else(|| "not now".into()));
                }
                self.next()?;
            }
            Act::Back => self.back(),
            Act::ToStart => {
                self.error = None;
                self.goto(if self.boxdef.is_some() { Screen::ChooseAction } else { Screen::ChooseBox });
            }
            Act::Stop => self.cancel.store(true, Ordering::Relaxed),
            Act::StartBackup => {
                if self.screen != Screen::BackupConnect || self.seen.is_none() {
                    return Err("waiting for the box".into());
                }
                self.start_backup_job();
            }
            Act::ChooseSystem { kind, path } => {
                self.system_error = None;
                self.custom_confirmed = false;
                match kind.as_str() {
                    "skyctl" | "base" => {
                        let e = self.cfg.catalogue.iter().find(|e| e.kind == kind).ok_or("not in the catalogue")?;
                        if !e.available {
                            return Err("not published yet".into());
                        }
                        self.system = Some(SystemChoice {
                            kind: kind.clone(),
                            title: e.title.clone(),
                            version: e.version.clone(),
                            base_version: e.base_version.clone(),
                            size_bytes: e.size_bytes,
                            file_name: String::new(),
                            path: e.path.clone().unwrap(),
                        });
                        self.settings.system = kind.clone();
                    }
                    "file" => {
                        let path = PathBuf::from(path.ok_or("no file")?);
                        match Bundle::open(&path) {
                            Ok(bu) if Some(bu.manifest.box_id.as_str()) != self.boxdef.map(|b| b.id.as_str()) => {
                                self.system_error = Some("This image is for another box.".into());
                                self.system = None;
                            }
                            Ok(bu) => {
                                let m = &bu.manifest;
                                self.settings.system = if m.kind == "skyctl" { "skyctl".into() } else { "base".into() };
                                self.system = Some(SystemChoice {
                                    kind: "file".into(),
                                    title: m.title.clone(),
                                    version: m.version.clone(),
                                    base_version: m.base_version.clone(),
                                    size_bytes: bu.total_bytes(),
                                    file_name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                                    path,
                                });
                            }
                            Err(e) => {
                                self.system_error = Some(e.to_string());
                                self.system = None;
                            }
                        }
                    }
                    _ => return Err("unknown system".into()),
                }
                self.apply_system_defaults();
            }
            Act::ConfirmCustom { on } => self.custom_confirmed = on,
            Act::SetSettings { settings } => {
                let system = self.settings.system.clone();
                self.settings = Settings { system, ..settings };
                self.settings_error = None;
            }
            Act::TickErase { on } => self.erase_ticked = on,
            Act::TickRestore { on } => self.restore_ticked = on,
            Act::StartInstall => {
                if self.screen != Screen::Erase || !self.erase_ticked {
                    return Err("tick the box first".into());
                }
                self.goto(Screen::EraseConnect);
            }
            Act::WriteAgain => {
                let Some(f) = self.seen.clone() else { return Err("waiting for the box".into()) };
                if self.screen != Screen::WriteFailed {
                    return Err("not now".into());
                }
                if self.read_unit(&f).is_err() || self.backup_for_unit().is_none() {
                    self.goto(Screen::NoBackupForUnit);
                } else {
                    self.start_install_job(&f);
                }
            }
            Act::GoRestore => {
                if !self.action_open(Action::Restore) {
                    return Err("no backup of this box".into());
                }
                self.action = Some(Action::Restore);
                self.restore_ticked = false;
                self.error = None;
                self.goto(Screen::RestoreConfirm);
            }
            Act::StartRestore => {
                if self.screen != Screen::RestoreConfirm || !self.restore_ticked {
                    return Err("tick the box first".into());
                }
                self.goto(Screen::RestoreConnect);
            }
            Act::SetBackupsDir { path } => {
                let p = PathBuf::from(path);
                if !p.is_absolute() {
                    return Err("not a folder".into());
                }
                self.cfg.backups_dir = p;
            }
            Act::SaveLog => {
                let _ = std::fs::create_dir_all(&self.cfg.logs_dir);
                let stamp = crate::util::utc_stamp(crate::util::now_unix()).replace(':', "-");
                let path = self.cfg.logs_dir.join(format!("skyctl-imager-{stamp}.log"));
                std::fs::write(&path, self.log.join("\n") + "\n").map_err(|e| e.to_string())?;
                self.log_saved = Some(path.display().to_string());
            }
            Act::Sim { op } => {
                let sim = self.sim.as_ref().ok_or("not simulated")?;
                sim.with(|w| match op.as_str() {
                    "plug_loader" => w.plug_loader(),
                    "plug_maskrom" => w.plug_maskrom(),
                    "unplug" => w.unplug(),
                    "power_cycle" => w.power_cycle(),
                    "auto_on" => w.auto = true,
                    "auto_off" => w.auto = false,
                    "read_limit_on" => w.read_limit = Some(0x10000),
                    "read_limit_off" => w.read_limit = None,
                    "fail_write" => w.fail_write_after = Some(4 << 20),
                    _ => {}
                });
                self.transport.hint(match self.screen {
                    Screen::BackupConnect | Screen::ResetEnter | Screen::EraseConnect | Screen::RestoreConnect | Screen::WriteFailed => {
                        PersonStep::EnterDownloadMode
                    }
                    Screen::ResetLeave | Screen::FirstStart => PersonStep::LeaveDownloadMode,
                    _ => PersonStep::Nothing,
                });
            }
        }
        self.tick();
        Ok(())
    }

    fn apply_system_defaults(&mut self) {
        let letters: String = self.settings.wifi_name.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        if self.settings.system == "base" {
            if self.settings.wifi_name.starts_with("SkyCtl-") {
                self.settings.wifi_name = format!("Base-{letters}");
            }
            if self.settings.hostname.is_empty() || self.settings.hostname == "skyctl" {
                self.settings.hostname = "astrobox".into();
            }
            if self.settings.user_name.is_empty() {
                self.settings.user_name = "astro".into();
            }
        } else {
            if self.settings.wifi_name.starts_with("Base-") {
                self.settings.wifi_name = format!("SkyCtl-{letters}");
            }
            if self.settings.hostname.is_empty() || self.settings.hostname == "astrobox" {
                self.settings.hostname = "skyctl".into();
            }
        }
    }

    fn next(&mut self) -> Result<(), String> {
        match self.screen {
            Screen::ChooseBox => self.goto(Screen::ChooseAction),
            Screen::ChooseAction => match self.action.unwrap() {
                Action::Backup => self.goto(Screen::BackupConnect),
                Action::Install => {
                    if self.system.is_none() {
                        if let Some(e) = self.cfg.catalogue.iter().find(|e| e.kind == "skyctl" && e.available).cloned() {
                            self.act(Act::ChooseSystem { kind: e.kind, path: None }).ok();
                        }
                    }
                    self.goto(Screen::ChooseSystem)
                }
                Action::Restore => {
                    self.restore_ticked = false;
                    self.goto(Screen::RestoreConfirm)
                }
            },
            Screen::BackupConnect => self.start_backup_job(),
            Screen::ChooseSystem => {
                if self.cfg.os == "windows" && !self.is_simulated() {
                    self.goto(Screen::WindowsDriver)
                } else {
                    self.goto(Screen::ResetEnter)
                }
            }
            Screen::WindowsDriver => self.goto(Screen::ResetEnter),
            Screen::ResetLeave => self.goto(Screen::Settings),
            Screen::Settings => {
                if let Err((f, m)) = seed::validate(&self.settings) {
                    self.settings_error = Some((f, m.clone()));
                    return Err(m);
                }
                self.erase_ticked = false;
                self.goto(Screen::Erase)
            }
            Screen::Erase => return self.act(Act::StartInstall),
            Screen::RestoreConfirm => return self.act(Act::StartRestore),
            Screen::WriteFailed => return self.act(Act::WriteAgain),
            _ => {}
        }
        Ok(())
    }

    fn back(&mut self) {
        let to = match self.screen {
            Screen::ChooseAction => Screen::ChooseBox,
            Screen::BackupConnect | Screen::BackupDone | Screen::BackupFailed => Screen::ChooseAction,
            Screen::ChooseSystem => Screen::ChooseAction,
            Screen::WindowsDriver => Screen::ChooseSystem,
            Screen::ResetEnter => {
                if self.cfg.os == "windows" && !self.is_simulated() {
                    Screen::WindowsDriver
                } else {
                    Screen::ChooseSystem
                }
            }
            Screen::ResetLeave => Screen::ResetEnter,
            Screen::Settings => Screen::ResetEnter,
            Screen::Erase => Screen::Settings,
            Screen::EraseConnect => Screen::Erase,
            Screen::RestoreConfirm => Screen::ChooseAction,
            Screen::RestoreConnect => Screen::RestoreConfirm,
            Screen::NoBackupForUnit | Screen::Maskrom | Screen::RestoreFailed | Screen::RestoreDone | Screen::Done | Screen::WriteFailed => {
                Screen::ChooseAction
            }
            s => s,
        };
        if to == Screen::ChooseAction && self.boxdef.is_none() {
            self.goto(Screen::ChooseBox);
        } else {
            self.goto(to);
        }
    }

    fn steps(&self) -> Vec<StepView> {
        let (labels, at, fail): (&[&str], usize, bool) = match (self.action, self.screen) {
            (_, Screen::ChooseBox) | (_, Screen::ChooseAction) | (None, _) => return Vec::new(),
            (Some(Action::Backup), s) => (
                &["Start in download mode", "Copy and check"],
                match s {
                    Screen::BackupConnect => 0,
                    Screen::BackupDone => 2,
                    _ => 1,
                },
                matches!(s, Screen::BackupFailed | Screen::Maskrom),
            ),
            (Some(Action::Install), s) => (
                &["Back up this box", "Choose the system", "Test the reset button", "Your settings", "Erase and install", "First start"],
                match s {
                    Screen::ChooseSystem => 1,
                    Screen::WindowsDriver | Screen::ResetEnter | Screen::ResetLeave => 2,
                    Screen::Settings => 3,
                    Screen::Erase | Screen::EraseConnect | Screen::Writing | Screen::WriteFailed | Screen::NoBackupForUnit | Screen::Maskrom => 4,
                    Screen::FirstStart => 5,
                    Screen::Done => 6,
                    _ => 1,
                },
                matches!(s, Screen::WriteFailed | Screen::Maskrom | Screen::NoBackupForUnit),
            ),
            (Some(Action::Restore), s) => (
                &["Read this first", "Download mode", "Write the backup back"],
                match s {
                    Screen::RestoreConfirm => 0,
                    Screen::RestoreConnect => 1,
                    Screen::RestoreDone => 3,
                    _ => 2,
                },
                matches!(s, Screen::RestoreFailed | Screen::Maskrom | Screen::NoBackupForUnit),
            ),
        };
        labels
            .iter()
            .enumerate()
            .map(|(i, l)| StepView {
                label: l.to_string(),
                state: if i < at {
                    "done"
                } else if i == at {
                    if fail { "fail" } else { "now" }
                } else {
                    "todo"
                }
                .into(),
            })
            .collect()
    }

    fn checks(&self) -> Vec<CheckView> {
        let sim = self.is_simulated();
        let at_done = self.screen == Screen::Done;
        let net = if self.network_ok || at_done { "ok" } else { "wait" };
        let mut v = vec![
            CheckView { id: "written".into(), state: "ok".into() },
            CheckView { id: "left_usb".into(), state: if self.left_usb || at_done { "ok" } else { "wait" }.into() },
            CheckView { id: "network".into(), state: net.into() },
            CheckView { id: "app".into(), state: net.into() },
        ];
        if self.settings.system != "base" {
            v.push(CheckView { id: "bluetooth".into(), state: if !sim { "not_here" } else { net }.into() });
        }
        v.push(CheckView { id: "data".into(), state: if !sim { "not_here" } else { net }.into() });
        v
    }

    pub fn view(&mut self) -> View {
        self.tick();
        let backups = self.backups();
        let (can_next, next_reason) = self.can_next();
        let last_backup = self
            .last_backup
            .as_ref()
            .and_then(|p| backups.iter().find(|b| &b.folder == p).cloned())
            .or_else(|| backups.iter().find(|b| b.checked).cloned());
        let data_bytes = match (self.boxdef, &self.unit) {
            (Some(b), Some(u)) => u.part(&b.install().data).ok().map(|p| p.bytes()),
            _ => None,
        };
        let sim = self.sim.as_ref().map(|s| {
            s.with(|w| SimView { present: w.present, auto: w.auto, read_limit: w.read_limit.is_some(), fail_armed: w.fail_write_after.is_some() })
        });
        View {
            simulated: self.is_simulated(),
            os: self.cfg.os.clone(),
            screen: self.screen,
            boxes: boxdef::all()
                .iter()
                .map(|b| BoxCard {
                    id: b.id.clone(),
                    card_title: b.card_title.clone(),
                    name: b.name.clone(),
                    supported: b.supported,
                    drawing: b.drawing.clone(),
                    summary: b.summary.clone(),
                    detail: b.detail.clone(),
                })
                .collect(),
            box_id: self.boxdef.map(|b| b.id.clone()),
            box_name: self.boxdef.map(|b| b.name.clone()),
            action: self.action,
            system: self.system.clone(),
            system_error: self.system_error.clone(),
            custom_confirmed: self.custom_confirmed,
            steps: self.steps(),
            backups_dir: self.cfg.backups_dir.display().to_string(),
            has_checked_backup: backups.iter().any(|b| b.checked),
            backup_bytes: last_backup.as_ref().map(|b| b.bytes),
            last_backup,
            backups,
            catalogue: self.cfg.catalogue.clone(),
            settings: self.settings.clone(),
            settings_error: self.settings_error.clone(),
            countries: seed::COUNTRIES.iter().map(|(c, n)| (c.to_string(), n.to_string())).collect(),
            erase_ticked: self.erase_ticked,
            restore_ticked: self.restore_ticked,
            seen: self.seen.as_ref().map(|f| f.mode),
            reset_left: self.reset_left_at.is_some() || self.reset_passed,
            reset_passed: self.reset_passed,
            can_next,
            next_reason,
            job_running: self.job_running(),
            progress: self.last_progress.clone(),
            error: self.error.clone(),
            report: self.report.clone(),
            checks: self.checks(),
            data_bytes,
            firmware_missing: self.firmware_missing.clone(),
            log_saved: self.log_saved.clone(),
            sim,
        }
    }
}

fn error_view(e: &Error, p: &Progress) -> ErrorView {
    let current = p.parts.iter().find(|r| r.state == "writing" || r.state == "copying" || r.state == "checking");
    ErrorView {
        code: e.code().into(),
        message: e.to_string(),
        written_any: p.phase == "write" && p.done_bytes > 0 || p.phase == "read_back",
        percent: if p.total_bytes > 0 { (p.done_bytes * 100 / p.total_bytes) as u32 } else { 0 },
        part_label: current.map(|r| r.label.clone()).unwrap_or_default(),
        part_note: current.map(|r| r.note.clone()).unwrap_or_default(),
    }
}

/// The default folders: `Documents/SkyCtl Imager/Backups` (or `Simulated backups` for the
/// simulated box, so the two never mix) and `Documents/SkyCtl Imager/Logs`.
pub fn default_dirs(simulated: bool) -> (PathBuf, PathBuf) {
    let root = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir).join("SkyCtl Imager");
    (root.join(if simulated { "Simulated backups" } else { "Backups" }), root.join("Logs"))
}

/// Writes the simulator's two catalogue images (SkyCtl and the base) into `dir` once, and
/// returns the catalogue. Their content is a pattern, not a system.
pub fn sim_catalogue(dir: &std::path::Path) -> crate::Result<Vec<CatalogueEntry>> {
    let mut out = Vec::new();
    for (kind, title, version, base, tag) in [
        ("skyctl", "SkyCtl", "1.0", "2027.01", &b"SIM-SKYCTL-SYSTEM "[..]),
        ("base", "Base Linux (Nightbase)", "2027.01", "2027.01", &b"SIM-NIGHTBASE-SYSTEM "[..]),
    ] {
        let d = dir.join(kind);
        if !d.join(bundle::MANIFEST).exists() {
            let mut kernel: Vec<u8> = b"SIM-KERNEL ".iter().copied().cycle().take(2 << 20).collect();
            kernel[..8].copy_from_slice(b"ANDROID!");
            let system: Vec<u8> = tag.iter().copied().cycle().take(8 << 20).collect();
            bundle::write_dir(&d, "asiair-plus-rk3568", kind, title, version, base, &[("boot", "boot.img", kernel, false), ("rootfs", "rootfs.img.zst", system, true)])?;
        }
        let bu = Bundle::open(&d)?;
        out.push(CatalogueEntry {
            kind: kind.into(),
            title: title.into(),
            version: version.into(),
            base_version: base.into(),
            size_bytes: bu.total_bytes(),
            path: Some(d),
            available: true,
        });
    }
    Ok(out)
}

/// The catalogue with a real box: nothing is published yet (proposal 8.6).
pub fn real_catalogue() -> Vec<CatalogueEntry> {
    vec![
        CatalogueEntry { kind: "skyctl".into(), title: "SkyCtl".into(), version: String::new(), base_version: String::new(), size_bytes: 0, path: None, available: false },
        CatalogueEntry { kind: "base".into(), title: "Base Linux (Nightbase)".into(), version: String::new(), base_version: String::new(), size_bytes: 0, path: None, available: false },
    ]
}

pub fn current_os() -> String {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
    .into()
}

/// Whether the person asked for the real USB back end: `SKYCTL_IMAGER_USB=rockusb` or
/// `--real-usb` on the command line. Off by default.
pub fn real_usb_requested() -> bool {
    std::env::var("SKYCTL_IMAGER_USB").is_ok_and(|v| v == "rockusb") || std::env::args().any(|a| a == "--real-usb")
}

/// The app's session. The simulated box unless the real back end was asked for (and compiled
/// in). `SKYCTL_IMAGER_HOME` moves every folder the app writes (backups, logs, the
/// simulator's images) under one folder.
pub fn build_session(real: bool) -> std::result::Result<Session, String> {
    let home = std::env::var_os("SKYCTL_IMAGER_HOME").map(PathBuf::from);
    let dirs_for = |simulated: bool| match &home {
        Some(h) => (h.join(if simulated { "Simulated backups" } else { "Backups" }), h.join("Logs")),
        None => default_dirs(simulated),
    };
    let os = current_os();
    if real {
        #[cfg(feature = "rockusb")]
        {
            let b = boxdef::find("asiair-plus-rk3568").expect("the RK3568 definition");
            let (backups_dir, logs_dir) = dirs_for(false);
            let cfg = Config {
                backups_dir,
                logs_dir,
                catalogue: real_catalogue(),
                os,
                start_wait: Duration::from_secs(40),
                probe_every: Duration::from_secs(2),
            };
            return Ok(Session::new(cfg, Box::new(crate::rockusb::RockusbTransport::new(b)), None));
        }
        #[cfg(not(feature = "rockusb"))]
        return Err("This build of SkyCtl Imager has no real USB support (built without the rockusb feature).".into());
    }
    let (backups_dir, logs_dir) = dirs_for(true);
    let images = match &home {
        Some(h) => h.join("Simulator images"),
        None => dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("SkyCtl Imager").join("Simulator images"),
    };
    let catalogue = sim_catalogue(&images).map_err(|e| format!("could not prepare the simulator's images: {e}"))?;
    let mut world = crate::sim::SimWorld::rk3568_small();
    world.auto = true;
    world.throttle = Some(12 << 20);
    let t = SimTransport::new(world);
    let cfg = Config { backups_dir, logs_dir, catalogue, os, start_wait: Duration::from_millis(1500), probe_every: Duration::from_millis(500) };
    Ok(Session::new(cfg, Box::new(t.clone()), Some(t)))
}
