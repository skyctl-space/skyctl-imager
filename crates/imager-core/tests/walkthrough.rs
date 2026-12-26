//! The whole walkthrough on the simulated box, screen by screen, as the window drives it:
//! choose box, back up, install (SkyCtl and the base), first start, restore, and the
//! failures (a pulled cable, Maskrom, a box without a backup, a loader that will not read).

mod common;

use common::*;
use skyctl_imager_core::flow::{self, Act, Action, Config, Screen, Session};
use skyctl_imager_core::seed::Settings;
use skyctl_imager_core::sim::{self, SimTransport, SimWorld};
use std::path::Path;
use std::time::{Duration, Instant};

fn session(dir: &Path, t: &SimTransport) -> Session {
    let cfg = Config {
        backups_dir: dir.join("backups"),
        logs_dir: dir.join("logs"),
        catalogue: flow::sim_catalogue(&dir.join("images")).unwrap(),
        os: "macos".into(),
        start_wait: Duration::ZERO,
        probe_every: Duration::ZERO,
    };
    t.with(|w| w.delay = Duration::ZERO);
    Session::new(cfg, Box::new(t.clone()), Some(t.clone()))
}

fn sim() -> SimTransport {
    SimTransport::new(SimWorld::rk3568_small())
}

/// Polls until the screen is `want` (a job runs on its own thread).
fn until(s: &mut Session, want: Screen) {
    let t = Instant::now();
    loop {
        let v = s.view();
        if v.screen == want {
            return;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "stuck on {:?} waiting for {want:?}; error {:?}", v.screen, v.error);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ok(s: &mut Session, a: Act) {
    s.act(a.clone()).unwrap_or_else(|e| panic!("{a:?}: {e}"));
}

fn back_up(s: &mut Session, t: &SimTransport) {
    ok(s, Act::ChooseAction { action: Action::Backup });
    ok(s, Act::Next);
    assert_eq!(s.view().screen, Screen::BackupConnect);
    let v = s.view();
    assert!(!v.can_next, "Next is greyed until the box is seen");
    assert_eq!(v.steps[0].state, "now");
    t.with(|w| w.plug_loader());
    assert!(s.view().can_next);
    ok(s, Act::StartBackup);
    until(s, Screen::BackupDone);
    t.with(|w| w.unplug());
}

fn choose_box(s: &mut Session) {
    let v = s.view();
    assert_eq!(v.screen, Screen::ChooseBox);
    assert_eq!(v.boxes.iter().filter(|b| b.supported).count(), 1);
    assert!(s.act(Act::ChooseBox { id: "asiair-plus-cm4".into() }).is_err(), "an unsupported box cannot be chosen");
    ok(s, Act::ChooseBox { id: "asiair-plus-rk3568".into() });
    ok(s, Act::Next);
    assert_eq!(s.view().screen, Screen::ChooseAction);
}

fn settings_for(system: &str) -> Settings {
    Settings {
        system: system.into(),
        wifi_name: "SkyCtl-TEST".into(),
        wifi_password: "a-long-password".into(),
        country: "UY".into(),
        hostname: if system == "base" { "astrobox" } else { "skyctl" }.into(),
        user_name: "astro".into(),
        user_password: "another-password".into(),
        ..Default::default()
    }
}

/// From the action screen to Done.
fn install(s: &mut Session, t: &SimTransport, system: &str) {
    ok(s, Act::ChooseAction { action: Action::Install });
    ok(s, Act::Next);
    assert_eq!(s.view().screen, Screen::ChooseSystem);
    assert_eq!(s.view().system.unwrap().kind, "skyctl", "SkyCtl is preselected");
    ok(s, Act::ChooseSystem { kind: system.into(), path: None });
    ok(s, Act::Next);

    // The reset button test: enter download mode, then leave it.
    assert_eq!(s.view().screen, Screen::ResetEnter);
    assert!(!s.view().can_next);
    t.with(|w| w.plug_loader());
    assert_eq!(s.view().screen, Screen::ResetLeave);
    assert!(!s.view().can_next, "waits for the box to leave download mode");
    t.with(|w| w.power_cycle());
    s.view();
    assert!(s.view().can_next);
    ok(s, Act::Next);

    assert_eq!(s.view().screen, Screen::Settings);
    let mut bad = settings_for(system);
    bad.wifi_password = "short".into();
    ok(s, Act::SetSettings { settings: bad });
    assert!(s.act(Act::Next).is_err());
    assert_eq!(s.view().settings_error.unwrap().0, "wifi_password");
    ok(s, Act::SetSettings { settings: settings_for(system) });
    ok(s, Act::Next);

    assert_eq!(s.view().screen, Screen::Erase);
    let v = s.view();
    assert!(!v.can_next, "greyed until the tick");
    assert!(v.next_reason.unwrap().contains("pictures"));
    assert!(s.act(Act::StartInstall).is_err());
    ok(s, Act::TickErase { on: true });
    ok(s, Act::StartInstall);
    assert_eq!(s.view().screen, Screen::EraseConnect);
    t.with(|w| w.plug_loader());
    s.view();
    until(s, Screen::FirstStart);
    let v = s.view();
    assert!(v.report.unwrap().read_back_bytes > 0);
    assert!(v.firmware_missing.is_empty());
    assert_eq!(v.checks[0].state, "ok");
    t.with(|w| w.power_cycle());
    until(s, Screen::Done);
    assert!(s.view().steps.iter().all(|st| st.state == "done"));
}

#[test]
fn back_up_then_install_skyctl_then_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);

    // First visit: only Back up opens.
    let v = s.view();
    assert!(!v.has_checked_backup);
    assert!(s.act(Act::ChooseAction { action: Action::Install }).is_err());
    assert!(s.act(Act::ChooseAction { action: Action::Restore }).is_err());

    back_up(&mut s, &t);
    let v = s.view();
    let lb = v.last_backup.unwrap();
    assert!(lb.checked && lb.folder_name.starts_with("ASIAIR Plus (RK3568) "));
    assert!(v.progress.unwrap().parts.iter().all(|p| p.state == "checked"));
    assert!(t.with(|w| w.writes.is_empty()), "a backup writes nothing");

    ok(&mut s, Act::ToStart);
    assert!(s.view().has_checked_backup, "Install opens after a checked backup");
    install(&mut s, &t, "skyctl");
    assert_writes_in_floor(&t);

    // Restore the box's own software.
    ok(&mut s, Act::ToStart);
    ok(&mut s, Act::ChooseAction { action: Action::Restore });
    ok(&mut s, Act::Next);
    assert_eq!(s.view().screen, Screen::RestoreConfirm);
    assert!(s.act(Act::Next).is_err(), "greyed until the tick");
    ok(&mut s, Act::TickRestore { on: true });
    ok(&mut s, Act::Next);
    assert_eq!(s.view().screen, Screen::RestoreConnect);
    t.with(|w| w.plug_loader());
    s.view();
    until(&mut s, Screen::RestoreDone);
    assert_writes_in_floor(&t);
    let stock_kernel = disk(&t, 0x8000, 1);
    assert_eq!(&stock_kernel[..8], b"ANDROID!");
    assert_eq!(&disk(&t, 0x8000, 1)[17..34], b"SIM-STOCK-KERNEL ", "the stock kernel is back");
}

#[test]
fn install_the_base_system() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);
    back_up(&mut s, &t);
    ok(&mut s, Act::ToStart);
    install(&mut s, &t, "base");
    let swap = disk(&t, 0x3B000, 0x4000);
    let (seed, _) = skyctl_imager_core::seed::parse(&swap).unwrap();
    assert_eq!(seed.system, "base");
    assert_eq!(seed.user_name, "astro");
    // The base's system part is the one written.
    assert!(disk(&t, 0x33000, 1).starts_with(b"SIM-NIGHTBASE-SYSTEM "));
}

#[test]
fn a_pulled_cable_while_writing_shows_the_way_back_and_write_again_works() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);
    back_up(&mut s, &t);
    ok(&mut s, Act::ToStart);
    ok(&mut s, Act::ChooseAction { action: Action::Install });
    ok(&mut s, Act::Next);
    ok(&mut s, Act::Next);
    t.with(|w| w.plug_loader());
    s.view();
    t.with(|w| w.power_cycle());
    s.view();
    ok(&mut s, Act::Next);
    ok(&mut s, Act::SetSettings { settings: settings_for("skyctl") });
    ok(&mut s, Act::Next);
    ok(&mut s, Act::TickErase { on: true });
    ok(&mut s, Act::Next);
    t.with(|w| {
        w.fail_write_after = Some(3 << 20);
        w.plug_loader();
    });
    s.view();
    until(&mut s, Screen::WriteFailed);
    let v = s.view();
    let e = v.error.unwrap();
    assert_eq!(e.code, "disconnected");
    assert!(e.written_any);
    assert_eq!(e.part_label, "System");
    assert_eq!(v.steps[4].state, "fail");
    assert!(!v.can_next, "Write again waits for the box");
    assert_writes_in_floor(&t);

    t.with(|w| w.plug_loader());
    assert!(s.view().can_next);
    ok(&mut s, Act::WriteAgain);
    until(&mut s, Screen::FirstStart);
}

#[test]
fn a_box_in_maskrom_stops_the_app() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);
    ok(&mut s, Act::ChooseAction { action: Action::Backup });
    ok(&mut s, Act::Next);
    t.with(|w| w.plug_maskrom());
    assert_eq!(s.view().screen, Screen::Maskrom);
    assert!(s.act(Act::StartBackup).is_err());
    assert!(t.with(|w| w.writes.is_empty()));
}

#[test]
fn another_box_without_a_backup_on_this_computer_is_stopped_before_anything_is_written() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);
    back_up(&mut s, &t);
    ok(&mut s, Act::ToStart);
    ok(&mut s, Act::ChooseAction { action: Action::Install });
    ok(&mut s, Act::Next);
    ok(&mut s, Act::Next);
    // A different unit is plugged in for the reset test.
    t.with(|w| {
        let other = SimWorld::with_layout(*b"ANOTHER-UNIT-002", sim::SIM_CAPACITY, sim::SIM_LAYOUT);
        w.disk = other.disk;
        w.plug_loader();
    });
    assert_eq!(s.view().screen, Screen::NoBackupForUnit);
    assert!(t.with(|w| w.writes.is_empty()));
}

#[test]
fn a_loader_that_will_not_read_the_whole_system_fails_the_backup_plainly() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);
    ok(&mut s, Act::Sim { op: "read_limit_on".into() });
    ok(&mut s, Act::ChooseAction { action: Action::Backup });
    ok(&mut s, Act::Next);
    t.with(|w| w.plug_loader());
    s.view();
    ok(&mut s, Act::StartBackup);
    until(&mut s, Screen::BackupFailed);
    let v = s.view();
    assert_eq!(v.error.unwrap().code, "read_limit");
    assert!(!v.has_checked_backup);
    assert_eq!(v.steps[1].state, "fail");
}

#[test]
fn a_stopped_backup_leaves_no_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    t.with(|w| w.throttle = Some(20 << 20));
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);
    ok(&mut s, Act::ChooseAction { action: Action::Backup });
    ok(&mut s, Act::Next);
    t.with(|w| w.plug_loader());
    s.view();
    ok(&mut s, Act::StartBackup);
    assert!(s.act(Act::Back).is_err(), "nothing else while it copies");
    ok(&mut s, Act::Stop);
    until(&mut s, Screen::BackupFailed);
    assert_eq!(s.view().error.unwrap().code, "cancelled");
    assert!(!s.view().has_checked_backup);
}

#[test]
fn a_local_image_needs_a_second_confirmation_and_a_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);
    back_up(&mut s, &t);
    ok(&mut s, Act::ToStart);
    ok(&mut s, Act::ChooseAction { action: Action::Install });
    ok(&mut s, Act::Next);
    std::fs::write(tmp.path().join("bare.img"), [0u8; 512]).unwrap();
    ok(&mut s, Act::ChooseSystem { kind: "file".into(), path: Some(tmp.path().join("bare.img").display().to_string()) });
    let v = s.view();
    assert!(v.system.is_none() && v.system_error.is_some());
    let dir = tmp.path().join("images").join("base");
    ok(&mut s, Act::ChooseSystem { kind: "file".into(), path: Some(dir.display().to_string()) });
    let v = s.view();
    assert_eq!(v.system.unwrap().kind, "file");
    assert!(!v.can_next);
    ok(&mut s, Act::ConfirmCustom { on: true });
    assert!(s.view().can_next);
}

#[test]
fn the_log_holds_no_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let t = sim();
    let mut s = session(tmp.path(), &t);
    choose_box(&mut s);
    back_up(&mut s, &t);
    ok(&mut s, Act::SaveLog);
    let path = s.view().log_saved.unwrap();
    let log = std::fs::read_to_string(path).unwrap();
    let m = skyctl_imager_core::backup::list(&tmp.path().join("backups"), "asiair-plus-rk3568");
    assert!(!log.contains(&m[0].identity));
    assert!(log.contains("backup copied and checked"));
}
