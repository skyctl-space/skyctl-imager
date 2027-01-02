//! `--elevate`: the command asks for administrator rights itself (owner, 2026-12-28), so a person
//! in a terminal and the window get the same prompt.
//!
//! How: the program writes a small script into a private folder (0700), asks the system to run
//! it with administrator rights (macOS: the authorization prompt of `osascript ... with
//! administrator privileges`; Linux: `pkexec`), and relays what the elevated copy prints, line by
//! line, on its own standard output, so a window keeps reading the same JSON stream. The
//! prompt is the system's: this program never sees a password. Stopping (`cancel`) reaches the
//! elevated copy through a file in the same folder. Files it makes (backups, boot files) are
//! given back to the person at the end. Nothing stays elevated: the elevated copy is the one run.
//!
//! The elevated copy is the whole disk step (it starts after `--elevate` is seen), not only
//! `open()`: the first prompt comes before the box is looked for. (The design asks for a prompt at
//! the moment the disk is opened; the prompt-per-run and the never-seeing-a-password parts hold.)
//!
//! Windows: the same shape with a different carrier. A small spec file (the program, its arguments,
//! the environment, the output and exit files) goes in the private folder; this program asks UAC
//! (`ShellExecuteExW` with the verb `runas`) to run ITSELF as `skyctl-imager --elevated-helper
//! <spec>`; the helper starts the real run as its child with stdout and stderr in the output file,
//! and writes its exit code to the exit file. The prompt is Windows' own; a "No" answers
//! `elevation_denied` with nothing read or written. The helper runs only this very program (a
//! changed spec cannot make it run another one). Files the elevated run makes are the person's
//! through the folders' inherited permissions; nothing is given back by hand.
//!
//! `SKYCTL_IMAGER_ELEVATE_WRAPPER` names a program run in place of `osascript` / `pkexec` / the UAC
//! call (tests).

use crate::out::Out;
use skyctl_imager_core::{Error, Result};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ENV_ELEVATED: &str = "SKYCTL_IMAGER_ELEVATED";

#[cfg(unix)]
pub fn is_root() -> bool {
    // SAFETY: getuid has no preconditions.
    unsafe { libc::getuid() == 0 }
}
/// Windows: the process runs with an elevated token (an administrator terminal, or the helper).
#[cfg(windows)]
pub fn is_root() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of this process; the out pointers are to locals of the right size.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut e as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && e.TokenIsElevated != 0
    }
}
#[cfg(not(any(unix, windows)))]
pub fn is_root() -> bool {
    false
}

/// `'...'` for a POSIX shell.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The script the elevated side runs. `args` are this program's arguments without `--elevate`.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(not(unix), allow(dead_code))]
pub fn script(
    exe: &Path,
    args: &[String],
    home: &Path,
    state: &Path,
    own: Option<(u32, u32)>,
    give_back: &[PathBuf],
    cancel_file: &Path,
    out_file: &Path,
    exit_file: &Path,
) -> String {
    let mut s = String::from("#!/bin/sh\n");
    s.push_str(&format!(
        "{ENV_ELEVATED}=1 SKYCTL_IMAGER_HOME={} SKYCTL_IMAGER_STATE={} SKYCTL_IMAGER_CANCEL_FILE={} {} </dev/null >>{} 2>&1\n",
        sh_quote(&home.to_string_lossy()),
        sh_quote(&state.to_string_lossy()),
        sh_quote(&cancel_file.to_string_lossy()),
        std::iter::once(sh_quote(&exe.to_string_lossy()))
            .chain(args.iter().map(|a| sh_quote(a)))
            .collect::<Vec<_>>()
            .join(" "),
        sh_quote(&out_file.to_string_lossy()),
    ));
    s.push_str("code=$?\n");
    if let Some((u, g)) = own {
        for p in [home.to_path_buf(), state.to_path_buf()]
            .iter()
            .chain(give_back.iter())
        {
            s.push_str(&format!(
                "[ -e {0} ] && chown -R {u}:{g} {0}\n",
                sh_quote(&p.to_string_lossy())
            ));
        }
    }
    s.push_str(&format!(
        "echo $code > {}\nexit 0\n",
        sh_quote(&exit_file.to_string_lossy())
    ));
    s
}

fn private_dir() -> Result<PathBuf> {
    let base = std::env::temp_dir();
    let mut tries = 0;
    loop {
        let d = base.join(format!(
            "skyctl-imager-elevate-{}-{}",
            std::process::id(),
            skyctl_imager_core::util::now_unix() + tries
        ));
        match std::fs::create_dir(&d) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
                }
                return Ok(d);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 50 => tries += 1,
            Err(e) => return Err(e.into()),
        }
    }
}

/// What the person's copy waits for: the elevated run's carrier.
trait Carrier {
    /// `Some(description)` once it has ended.
    fn finished(&mut self) -> Result<Option<String>>;
    /// What the system said on its error output (the prompt's own words), when it ended.
    fn stderr(&mut self) -> String;
}

struct Proc(std::process::Child);

impl Carrier for Proc {
    fn finished(&mut self) -> Result<Option<String>> {
        Ok(self.0.try_wait()?.map(|s| s.to_string()))
    }
    fn stderr(&mut self) -> String {
        let mut err = String::new();
        if let Some(mut e) = self.0.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        err
    }
}

/// Starts the elevated run. Unix: `/bin/sh <script>` under the system's prompt.
#[cfg(unix)]
#[allow(clippy::too_many_arguments)]
fn launch(
    out: &Out,
    dir: &Path,
    exe: &Path,
    args: &[String],
    own: Option<(u32, u32)>,
    give_back: &[PathBuf],
    files: &Files,
) -> Result<Box<dyn Carrier>> {
    let script_path = dir.join("run.sh");
    std::fs::write(
        &script_path,
        script(
            exe,
            args,
            &crate::disk::app_home(),
            // The elevated side keeps this person's state folder: the identify token, the
            // write ledger and the checked-backups cache are the ones the window's own runs use.
            &crate::disk::state_dir(),
            own,
            give_back,
            &files.cancel,
            &files.out,
            &files.exit,
        ),
    )?;
    let mut cmd = if let Some(w) = std::env::var_os("SKYCTL_IMAGER_ELEVATE_WRAPPER") {
        let mut c = std::process::Command::new(w);
        c.arg("/bin/sh").arg(&script_path);
        c
    } else {
        #[cfg(target_os = "macos")]
        {
            let mut c = std::process::Command::new("/usr/bin/osascript");
            c.arg("-e").arg(osascript_source(&script_path));
            c
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut c = std::process::Command::new("pkexec");
            c.arg("/bin/sh").arg(&script_path);
            c
        }
    };
    out.event("elevate", serde_json::json!({"state":"asking"}));
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let child = cmd
        .spawn()
        .map_err(|e| Error::Elevation(format!("could not ask for administrator rights: {e}")))?;
    Ok(Box::new(Proc(child)))
}

/// Starts the elevated run on Windows: the helper, through UAC.
#[cfg(not(unix))]
#[allow(clippy::too_many_arguments)]
fn launch(
    out: &Out,
    dir: &Path,
    exe: &Path,
    args: &[String],
    _own: Option<(u32, u32)>,
    _give_back: &[PathBuf],
    files: &Files,
) -> Result<Box<dyn Carrier>> {
    let spec_path = dir.join("spec.json");
    let spec = helper_spec(
        exe,
        args,
        &crate::disk::app_home(),
        &crate::disk::state_dir(),
        files,
    );
    std::fs::write(
        &spec_path,
        serde_json::to_vec(&spec).map_err(std::io::Error::other)?,
    )?;
    out.event("elevate", serde_json::json!({"state":"asking"}));
    if let Some(w) = std::env::var_os("SKYCTL_IMAGER_ELEVATE_WRAPPER") {
        let child = std::process::Command::new(w)
            .arg(exe)
            .arg(HELPER_FLAG)
            .arg(&spec_path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| {
                Error::Elevation(format!("could not ask for administrator rights: {e}"))
            })?;
        return Ok(Box::new(Proc(child)));
    }
    #[cfg(windows)]
    {
        win::run_as(exe, &spec_path).map(|p| Box::new(p) as Box<dyn Carrier>)
    }
    #[cfg(not(windows))]
    {
        Err(Error::Unsupported(
            "--elevate is not available on this system".into(),
        ))
    }
}

/// The files of one elevated run, in its private folder.
struct Files {
    out: PathBuf,
    exit: PathBuf,
    cancel: PathBuf,
}

// ------------------------------------------------------------------------------ the helper

/// The flag of the helper mode. It is the first argument and nothing else follows but the spec.
pub const HELPER_FLAG: &str = "--elevated-helper";

/// What the person's copy tells the helper to run.
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
struct HelperSpec {
    exe: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
    out: PathBuf,
    exit: PathBuf,
}

#[cfg_attr(unix, allow(dead_code))]
fn helper_spec(exe: &Path, args: &[String], home: &Path, state: &Path, f: &Files) -> HelperSpec {
    HelperSpec {
        exe: exe.to_path_buf(),
        args: args.to_vec(),
        env: vec![
            (ENV_ELEVATED.into(), "1".into()),
            ("SKYCTL_IMAGER_HOME".into(), home.to_string_lossy().into()),
            ("SKYCTL_IMAGER_STATE".into(), state.to_string_lossy().into()),
            (
                "SKYCTL_IMAGER_CANCEL_FILE".into(),
                f.cancel.to_string_lossy().into(),
            ),
        ],
        out: f.out.clone(),
        exit: f.exit.clone(),
    }
}

/// The helper's whole job (`skyctl-imager --elevated-helper <spec>`): run the program of the spec,
/// which must be this very program, with the arguments and the environment of the spec, its output
/// appended to the output file, then write its exit code (`-1` if it could not run).
pub fn helper_main(spec_path: &Path) -> i32 {
    let run = || -> std::io::Result<i32> {
        let spec: HelperSpec = serde_json::from_slice(&std::fs::read(spec_path)?)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let me = std::env::current_exe()?.canonicalize()?;
        if spec.exe.canonicalize()? != me {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the helper runs only the program that started it",
            ));
        }
        let out = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&spec.out)?;
        let code = std::process::Command::new(&me)
            .args(&spec.args)
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .stdin(std::process::Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(out)
            .status()
            .map(|s| s.code().unwrap_or(-1))
            .unwrap_or(-1);
        std::fs::write(&spec.exit, format!("{code}\n"))?;
        Ok(code)
    };
    match run() {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
    use windows_sys::Win32::System::Threading::GetExitCodeProcess;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };

    const ERROR_CANCELLED: u32 = 1223;

    pub struct Elevated(HANDLE);
    // SAFETY: a process handle is usable from any thread.
    unsafe impl Send for Elevated {}

    impl Drop for Elevated {
        fn drop(&mut self) {
            // SAFETY: the handle ShellExecuteExW gave us, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Carrier for Elevated {
        fn finished(&mut self) -> Result<Option<String>> {
            // SAFETY: a valid process handle.
            if unsafe { WaitForSingleObject(self.0, 0) } != 0 {
                return Ok(None);
            }
            let mut code = 0u32;
            // SAFETY: as above; `code` is a local.
            unsafe { GetExitCodeProcess(self.0, &mut code) };
            Ok(Some(format!("exit code {code}")))
        }
        fn stderr(&mut self) -> String {
            String::new()
        }
    }

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Asks UAC to run `exe --elevated-helper <spec>`, hidden. "No" at the prompt is
    /// `ERROR_CANCELLED`.
    pub fn run_as(exe: &Path, spec: &Path) -> Result<Elevated> {
        let verb = wide("runas".as_ref());
        let file = wide(exe.as_os_str());
        let params = wide(format!("{HELPER_FLAG} \"{}\"", spec.display()).as_ref());
        // SAFETY: an all-zero SHELLEXECUTEINFOW is valid; the pointers stay alive over the call.
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = 0; // SW_HIDE
        // SAFETY: as above.
        let ok = unsafe { ShellExecuteExW(&mut info) };
        if ok == 0 {
            // SAFETY: reads the thread's last error.
            let e = unsafe { GetLastError() };
            return Err(if e == ERROR_CANCELLED {
                Error::Elevation(
                    "the administrator prompt was cancelled. Nothing was read or written. ()"
                        .into(),
                )
            } else {
                Error::Elevation(format!(
                    "could not ask for administrator rights (Windows error {e}). Nothing was read or written."
                ))
            });
        }
        if info.hProcess.is_null() {
            return Err(Error::Elevation(
                "Windows started the helper but gave no handle to wait for".into(),
            ));
        }
        Ok(Elevated(info.hProcess))
    }
}

/// An input the person's own copy has read and checked, and gives the elevated copy as a copy in
/// the private folder (small files only: the boot files, the settings).
pub struct Stage {
    pub flag: &'static str,
    pub src: PathBuf,
    pub kind: StageKind,
}

pub enum StageKind {
    /// The pinned boot files of a folder.
    BootFiles,
    File,
}

/// Puts `value` after `flag` (`--flag value` or `--flag=value`) where it stands; at the front when it is not given.
pub fn set_flag(args: &mut Vec<String>, flag: &str, value: &str) {
    let eq = format!("{flag}=");
    for i in 0..args.len() {
        if args[i] == flag && i + 1 < args.len() {
            args[i + 1] = value.to_string();
            return;
        }
        if args[i].starts_with(&eq) {
            args[i] = format!("{eq}{value}");
            return;
        }
    }
    args.insert(0, value.to_string());
    args.insert(0, flag.to_string());
}

fn stage_into(dir: &Path, st: &Stage) -> Result<PathBuf> {
    let to = match st.kind {
        StageKind::BootFiles => {
            let d = dir.join("boot-files");
            std::fs::create_dir_all(&d)?;
            for p in skyctl_imager_core::bootfiles::FILES {
                std::fs::copy(st.src.join(p.name), d.join(p.name)).map_err(|e| {
                    Error::unreadable(
                        &format!("the boot file {}", p.name),
                        &st.src.join(p.name),
                        &e,
                    )
                })?;
            }
            d
        }
        StageKind::File => {
            let name = st
                .src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "input".into());
            let f = dir.join(format!("staged-{name}"));
            std::fs::copy(&st.src, &f).map_err(|e| Error::unreadable("the file", &st.src, &e))?;
            f
        }
    };
    Ok(to)
}

/// The AppleScript `osascript -e` runs: `/bin/sh <script>` with administrator privileges. The
/// script path is shell-quoted, then escaped for AppleScript's own string (backslash and quote).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn osascript_source(script_path: &Path) -> String {
    let cmd = format!("/bin/sh {}", sh_quote(&script_path.to_string_lossy()));
    let esc = cmd.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "do shell script \"{esc}\" with prompt \"SkyCtl Imager needs to read and write the disk of your box.\" with administrator privileges"
    )
}

/// Runs this program again with rights and relays its output. Returns its exit code.
pub fn relaunch(out: &Out, args: &[String], give_back: &[PathBuf], stage: &[Stage]) -> Result<i32> {
    let exe = std::env::current_exe()?;
    let dir = private_dir()?;
    let mut args = args.to_vec();
    for st in stage {
        match stage_into(&dir, st) {
            Ok(to) => set_flag(&mut args, st.flag, &to.to_string_lossy()),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(e);
            }
        }
    }
    let args = &args[..];
    let files = Files {
        out: dir.join("out"),
        exit: dir.join("exit"),
        cancel: dir.join("cancel"),
    };
    let (out_file, exit_file, cancel_file) = (&files.out, &files.exit, &files.cancel);
    std::fs::write(out_file, b"")?;
    #[cfg(unix)]
    let own = {
        // SAFETY: getuid/getgid have no preconditions.
        Some(unsafe { (libc::getuid(), libc::getgid()) })
    };
    #[cfg(not(unix))]
    let own = None;
    let mut child = match launch(out, &dir, &exe, args, own, give_back, &files) {
        Ok(c) => c,
        Err(e) => {
            if e.to_string().contains("cancelled") {
                out.event("elevate", serde_json::json!({"state":"denied"}));
            }
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
    };
    let mut pos = 0u64;
    let mut pending = Vec::new();
    let mut granted = false;
    let mut cancel_sent = false;
    let status = loop {
        if crate::cancel::requested() && !cancel_sent {
            let _ = std::fs::write(cancel_file, b"cancel");
            cancel_sent = true;
        }
        relay(out_file, &mut pos, &mut pending, &mut granted);
        if let Some(st) = child.finished()? {
            break st;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    relay(out_file, &mut pos, &mut pending, &mut granted);
    if !pending.is_empty() {
        raw_line(&pending);
    }
    let err = child.stderr();
    let code = std::fs::read_to_string(exit_file)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok());
    let _ = std::fs::remove_dir_all(&dir);
    match code {
        Some(c) => Ok(c),
        None if !granted => {
            out.event("elevate", serde_json::json!({"state":"denied"}));
            let why = if err.contains("-128") || err.to_lowercase().contains("cancel") {
                "the administrator prompt was cancelled"
            } else {
                "administrator rights were not granted"
            };
            Err(Error::Elevation(format!(
                "{why}. Nothing was read or written. ({})",
                err.trim()
            )))
        }
        None => Err(Error::Elevation(format!(
            "the elevated run ended without saying how (status {status}); {}",
            err.trim()
        ))),
    }
}

fn raw_line(bytes: &[u8]) {
    use std::io::Write;
    let mut so = std::io::stdout().lock();
    let _ = so.write_all(bytes);
    if !bytes.ends_with(b"\n") {
        let _ = so.write_all(b"\n");
    }
    let _ = so.flush();
}

/// Forwards complete new lines of the elevated copy's output.
fn relay(path: &Path, pos: &mut u64, pending: &mut Vec<u8>, granted: &mut bool) {
    let Ok(mut f) = std::fs::File::open(path) else {
        return;
    };
    if f.seek(SeekFrom::Start(*pos)).is_err() {
        return;
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() || buf.is_empty() {
        return;
    }
    *pos += buf.len() as u64;
    pending.extend_from_slice(&buf);
    while let Some(i) = pending.iter().position(|b| *b == b'\n') {
        let line: Vec<u8> = pending.drain(..=i).collect();
        *granted = true;
        raw_line(&line);
    }
}

/// Called first thing in the elevated copy.
pub fn announce_if_elevated(out: &Out) {
    if std::env::var_os(ENV_ELEVATED).is_some() {
        out.event("elevate", serde_json::json!({"state":"granted"}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_staged_file_that_is_gone_is_missing_never_a_privacy_problem() {
        let d = tempfile::tempdir().unwrap();
        let st = Stage {
            flag: "--settings",
            src: d.path().join("gone").join("settings.json"),
            kind: StageKind::File,
        };
        let e = stage_into(d.path(), &st).unwrap_err();
        assert_eq!(e.code(), "missing", "{e}");
        assert!(!e.is_permission(), "{e}");
        assert!(e.to_string().contains("try again"), "{e}");
    }

    #[test]
    fn quoting_survives_spaces_and_apostrophes() {
        assert_eq!(sh_quote("a b"), "'a b'");
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn the_script_runs_the_program_once_and_gives_the_files_back() {
        let s = script(
            Path::new("/Applications/SkyCtl Imager.app/skyctl-imager"),
            &[
                "--json".into(),
                "--backup-to".into(),
                "/Users/a b/Backups".into(),
            ],
            Path::new("/Users/a b/Documents/SkyCtl Imager"),
            Path::new("/Users/a b/Library/Application Support/skyctl-imager"),
            Some((501, 20)),
            &[PathBuf::from("/Users/a b/Backups")],
            Path::new("/tmp/x/cancel"),
            Path::new("/tmp/x/out"),
            Path::new("/tmp/x/exit"),
        );
        assert_eq!(s.matches("SkyCtl Imager.app/skyctl-imager'").count(), 1);
        assert!(s.contains("'/Users/a b/Backups'"));
        assert!(s.contains("chown -R 501:20 '/Users/a b/Backups'"));
        // The elevated copy uses this person's state folder (the identify token lives there)
        // and gives it back to them.
        assert!(s.contains(
            "SKYCTL_IMAGER_STATE='/Users/a b/Library/Application Support/skyctl-imager'"
        ));
        assert!(
            s.contains("chown -R 501:20 '/Users/a b/Library/Application Support/skyctl-imager'")
        );
        assert!(s.contains("SKYCTL_IMAGER_ELEVATED=1"));
        assert!(!s.contains("--elevate"));
        assert!(s.contains("echo $code > '/tmp/x/exit'"));
    }

    #[test]
    fn the_applescript_survives_spaces_quotes_and_backslashes_in_the_script_path() {
        let src = osascript_source(Path::new("/var/folders/a b/it's \"x\"/y\\z/run.sh"));
        // The shell quoting first (`'it'\''s`), then AppleScript's own escaping of `\` and `"`.
        assert!(
            src.starts_with(
                "do shell script \"/bin/sh '/var/folders/a b/it'\\\\''s \\\"x\\\"/y\\\\z/run.sh'\" with prompt"
            ),
            "{src}"
        );
        assert!(src.ends_with("with administrator privileges"));
        // No unescaped quote inside the command string: exactly the four that open and close the two strings.
        let inner = src
            .trim_start_matches("do shell script \"")
            .split("\" with prompt")
            .next()
            .unwrap();
        let mut prev = ' ';
        for c in inner.chars() {
            assert!(c != '"' || prev == '\\', "{inner}");
            prev = c;
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_script_delivers_every_argument_whole_to_the_program_when_a_shell_runs_it() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let spaced = d.path().join("Extreme Pro").join("it's here");
        std::fs::create_dir_all(&spaced).unwrap();
        // A stub program that writes one line per argument it received.
        let out = d.path().join("args.txt");
        let exe = spaced.join("skyctl imager stub");
        std::fs::write(
            &exe,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> '{}'; done\n",
                out.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let args: Vec<String> = [
            "--boot-files",
            "/Volumes/Extreme Pro/imager-testkit/boot-files",
            "flash",
            "/Volumes/Extreme Pro/my \"bundle\" $HOME `x`",
            "--settings",
            "/Volumes/Extreme Pro/it's mine.json",
        ]
        .map(String::from)
        .to_vec();
        let sh = script(
            &exe,
            &args,
            &d.path().join("home dir"),
            &d.path().join("state dir"),
            None,
            &[],
            &d.path().join("cancel"),
            &d.path().join("out"),
            &d.path().join("exit"),
        );
        let p = d.path().join("run.sh");
        std::fs::write(&p, sh).unwrap();
        let st = std::process::Command::new("/bin/sh")
            .arg(&p)
            .status()
            .unwrap();
        assert!(st.success());
        let got: Vec<String> = std::fs::read_to_string(&out)
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        assert_eq!(got, args);
        assert_eq!(
            std::fs::read_to_string(d.path().join("exit"))
                .unwrap()
                .trim(),
            "0"
        );
    }

    #[test]
    fn a_staged_input_replaces_the_flag_where_it_stands_or_is_added_in_front() {
        let mut a: Vec<String> = ["--boot-files", "/x y", "flash", "--settings=/a b", "b"]
            .map(String::from)
            .to_vec();
        set_flag(&mut a, "--boot-files", "/p/q r");
        set_flag(&mut a, "--settings", "/p/s");
        assert_eq!(
            a,
            ["--boot-files", "/p/q r", "flash", "--settings=/p/s", "b"]
        );
        let mut b: Vec<String> = vec!["flash".into()];
        set_flag(&mut b, "--boot-files", "/p");
        assert_eq!(b, ["--boot-files", "/p", "flash"]);
    }
}
