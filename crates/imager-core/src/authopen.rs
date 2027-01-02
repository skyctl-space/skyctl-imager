//! macOS: opening a raw disk without running anything as root.
//!
//! `/usr/libexec/authopen` is Apple's own helper for exactly this (Raspberry Pi Imager and Etcher
//! use it). It asks for the right to open ONE device through the system's standard authorization
//! sheet ("... wants to make changes": password, or Touch ID on a Mac that has it), opens the
//! device itself, and hands the open file descriptor back over a socket (`-stdoutpipe`,
//! `SCM_RIGHTS`). This program then reads and writes that descriptor as the person: the image, the
//! checksums and every other file are read by the person's own process, so the privacy controls
//! (Removable Volumes, Full Disk Access) that stopped a root copy never come into it, and no
//! script runs with administrator rights (so no "Allow administrator access for a script" sheet).
//!
//! `SKYCTL_IMAGER_AUTHOPEN` names another program to run in place of `authopen` (tests).

use std::fs::File;
use std::io::Read;
use std::os::fd::{FromRawFd, RawFd};
use std::path::Path;
use std::process::{Command, Stdio};

pub const AUTHOPEN: &str = "/usr/libexec/authopen";
pub const ENV_AUTHOPEN: &str = "SKYCTL_IMAGER_AUTHOPEN";

/// What went wrong: the person said no (or the system did), with the words `authopen` gave.
#[derive(Debug)]
pub struct AuthopenError(pub String);

impl std::fmt::Display for AuthopenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Receives one file descriptor sent over a Unix socket.
fn recv_fd(sock: RawFd) -> std::io::Result<Option<RawFd>> {
    let mut data = [0u8; 16];
    let mut iov = libc::iovec {
        iov_base: data.as_mut_ptr() as *mut libc::c_void,
        iov_len: data.len(),
    };
    // Room for one control message that carries one int (aligned for cmsghdr).
    let mut ctl = [0u64; 8];
    // SAFETY: a zeroed msghdr is a valid empty one; the pointers are to locals that outlive the call.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = ctl.as_mut_ptr() as *mut libc::c_void;
    msg.msg_controllen = std::mem::size_of_val(&ctl) as _;
    loop {
        // SAFETY: `msg` points at live buffers of the lengths it states.
        let n = unsafe { libc::recvmsg(sock, &mut msg, 0) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        break;
    }
    // SAFETY: the control buffer was filled by the kernel for this msghdr.
    unsafe {
        let mut c = libc::CMSG_FIRSTHDR(&msg);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let p = libc::CMSG_DATA(c) as *const libc::c_int;
                return Ok(Some(std::ptr::read_unaligned(p)));
            }
            c = libc::CMSG_NXTHDR(&msg, c);
        }
    }
    Ok(None)
}

/// Runs `program -stdoutpipe -o <flags> <device>` and returns the descriptor it sends back.
/// `flags` are `open(2)` flags as a number (`O_RDONLY` 0, `O_RDWR` 2).
pub fn open_fd(program: &Path, device: &str, flags: libc::c_int) -> Result<File, AuthopenError> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` has room for the two descriptors.
    if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) } != 0 {
        return Err(AuthopenError(format!(
            "could not make a socket: {}",
            std::io::Error::last_os_error()
        )));
    }
    // SAFETY: both descriptors are fresh and owned here; one goes to the child, one is ours.
    let (ours, theirs) = unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1])) };
    let mut cmd = Command::new(program);
    cmd.arg("-stdoutpipe")
        .arg("-o")
        .arg(flags.to_string())
        .arg(device)
        .stdin(Stdio::null())
        .stdout(Stdio::from(theirs))
        .stderr(Stdio::piped());
    // "Text file busy" (ETXTBSY) means another thread's fork still holds the helper's file open
    // for writing (a stand-in script just written by a test): it clears in a moment, so try again.
    let mut tries = 0;
    let mut child = loop {
        match cmd.spawn() {
            Ok(c) => break c,
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(e) => {
                return Err(AuthopenError(format!(
                    "could not start {}: {e}",
                    program.display()
                )));
            }
        }
    };
    // The child holds its end now; ours must go, or a child that dies leaves us waiting forever.
    drop(cmd);
    use std::os::fd::AsRawFd;
    let got = recv_fd(ours.as_raw_fd());
    let mut err = String::new();
    if let Some(mut s) = child.stderr.take() {
        let _ = s.read_to_string(&mut err);
    }
    let status = child.wait().ok();
    match got {
        Ok(Some(fd)) => {
            // SAFETY: the kernel gave this process a new descriptor for the device.
            Ok(unsafe { File::from_raw_fd(fd) })
        }
        _ => {
            let why = err.trim();
            let code = status.and_then(|s| s.code());
            Err(AuthopenError(if why.is_empty() {
                format!("the system did not give access to {device} (exit code {code:?})")
            } else {
                format!("the system did not give access to {device}: {why}")
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;

    fn python() -> Option<&'static str> {
        ["python3", "python"].into_iter().find(|p| {
            Command::new(p)
                .arg("-c")
                .arg("import socket; socket.send_fds")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
    }

    /// A stand-in for authopen: opens the named file and sends the descriptor over stdout.
    fn fake(dir: &Path, py: &str, body: &str) -> std::path::PathBuf {
        let p = dir.join("fake-authopen");
        std::fs::write(
            &p,
            format!("#!/usr/bin/env {py}\nimport os, socket, sys\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    const SEND: &str = "a = sys.argv[1:]\nassert a[0] == '-stdoutpipe' and a[1] == '-o'\nflags = int(a[2])\nfd = os.open(a[3], flags)\nsocket.socket(fileno=os.dup(1)).sendmsg([b'x'], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, __import__('array').array('i', [fd]))])";

    #[test]
    fn the_descriptor_the_helper_sends_is_the_device_and_is_ours_to_use() {
        let Some(py) = python() else { return };
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("disk.img");
        std::fs::write(&target, vec![7u8; 1024]).unwrap();
        let prog = fake(d.path(), py, SEND);
        let mut f = open_fd(&prog, target.to_str().unwrap(), libc::O_RDWR).unwrap();
        let mut b = [0u8; 4];
        f.read_exact(&mut b).unwrap();
        assert_eq!(b, [7, 7, 7, 7]);
        f.write_all(&[9, 9]).unwrap();
        assert_eq!(std::fs::read(&target).unwrap()[4..6], [9, 9]);
    }

    #[test]
    fn a_read_only_request_gives_a_descriptor_that_cannot_write() {
        let Some(py) = python() else { return };
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("disk.img");
        std::fs::write(&target, vec![1u8; 512]).unwrap();
        let prog = fake(d.path(), py, SEND);
        let mut f = open_fd(&prog, target.to_str().unwrap(), libc::O_RDONLY).unwrap();
        assert!(f.write_all(&[1]).is_err());
    }

    #[test]
    fn a_refusal_is_an_error_with_the_helpers_words_and_never_hangs() {
        let Some(py) = python() else { return };
        let d = tempfile::tempdir().unwrap();
        let prog = fake(
            d.path(),
            py,
            "sys.stderr.write('authopen: Authorization denied\\n')\nsys.exit(1)",
        );
        let e = open_fd(&prog, "/dev/rdisk9", libc::O_RDWR).unwrap_err();
        assert!(e.0.contains("Authorization denied"), "{e}");
    }

    #[test]
    fn a_missing_helper_is_said_so() {
        let e = open_fd(Path::new("/nonexistent/authopen"), "/dev/rdisk9", 0).unwrap_err();
        assert!(e.0.contains("could not start"), "{e}");
    }
}
