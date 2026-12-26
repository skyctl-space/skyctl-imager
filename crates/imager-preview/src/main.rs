//! The window's page and the core's session over plain HTTP on 127.0.0.1, simulated box only.
//! `GET /api/view`, `POST /api/act`. For the browser tests (e2e/) and for a look at the
//! screens without the desktop app. Never offers the real USB back end.
//!
//! Usage: skyctl-imager-preview [port]   (default 8790; SKYCTL_IMAGER_HOME sets its folders)

use skyctl_imager_core::flow::{self, Act};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

const FILES: &[(&str, &str, &[u8])] = &[
    ("/", "text/html; charset=utf-8", include_bytes!("../../../ui/index.html")),
    ("/index.html", "text/html; charset=utf-8", include_bytes!("../../../ui/index.html")),
    ("/app.js", "text/javascript; charset=utf-8", include_bytes!("../../../ui/app.js")),
    ("/imager.css", "text/css; charset=utf-8", include_bytes!("../../../ui/imager.css")),
    ("/logo-mark.svg", "image/svg+xml", include_bytes!("../../../ui/logo-mark.svg")),
];

const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; connect-src 'self'";

fn main() {
    let port: u16 = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(8790);
    let mut session = flow::build_session(false).expect("the simulated session");
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind 127.0.0.1");
    eprintln!("SkyCtl Imager preview (simulated box) on http://127.0.0.1:{port}/");
    for stream in listener.incoming().flatten() {
        if let Err(e) = handle(stream, &mut session) {
            eprintln!("request: {e}");
        }
    }
}

fn handle(mut s: TcpStream, session: &mut flow::Session) -> std::io::Result<()> {
    let mut r = BufReader::new(s.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").split('?').next().unwrap_or("/").to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0).min(1 << 20);
            }
        }
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let (status, ctype, out): (&str, &str, Vec<u8>) = match (method.as_str(), path.as_str()) {
        ("GET", "/api/view") => ("200 OK", "application/json", serde_json::to_vec(&session.view()).unwrap()),
        ("POST", "/api/act") => match serde_json::from_slice::<Act>(&body) {
            Ok(a) => match session.act(a) {
                Ok(()) => ("200 OK", "application/json", serde_json::to_vec(&session.view()).unwrap()),
                Err(e) => ("409 Conflict", "application/json", serde_json::to_vec(&serde_json::json!({ "error": e })).unwrap()),
            },
            Err(e) => ("400 Bad Request", "application/json", serde_json::to_vec(&serde_json::json!({ "error": e.to_string() })).unwrap()),
        },
        ("GET", p) => match FILES.iter().find(|f| f.0 == p) {
            Some((_, t, b)) => ("200 OK", *t, b.to_vec()),
            None => ("404 Not Found", "text/plain", b"not found".to_vec()),
        },
        _ => ("405 Method Not Allowed", "text/plain", b"no".to_vec()),
    };
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nContent-Security-Policy: {CSP}\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        out.len()
    )?;
    s.write_all(&out)
}
