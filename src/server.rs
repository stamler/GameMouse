//! A minimal localhost-only HTTP server for the config page.

use crate::{PORT, Shared, config};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const PAGE: &str = include_str!("ui.html");

pub fn serve(shared: Arc<Shared>, listener: TcpListener) {
    for stream in listener.incoming().flatten() {
        let _ = handle(&shared, stream);
    }
}

fn respond(mut s: TcpStream, status: &str, ctype: &str, body: &str) -> std::io::Result<()> {
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn handle(shared: &Shared, mut s: TcpStream) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = s.read(&mut chunk)?;
        if n == 0 || buf.len() > 16384 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.lines();
    let mut request = lines.next().unwrap_or("").split(' ');
    let (method, path) = (request.next().unwrap_or(""), request.next().unwrap_or(""));

    let (mut host, mut origin, mut length) = ("", None, 0usize);
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim();
            match k.to_ascii_lowercase().as_str() {
                "host" => host = v,
                "origin" => origin = Some(v),
                "content-length" => length = v.parse().unwrap_or(0),
                _ => {}
            }
        }
    }

    // Only answer requests addressed to us by a page we served: this keeps
    // other websites from reading or changing settings through the browser.
    let ours = [format!("127.0.0.1:{PORT}"), format!("localhost:{PORT}")];
    let host_ok = ours.iter().any(|h| h == host);
    let origin_ok = origin.is_none_or(|o| ours.iter().any(|h| o.strip_prefix("http://") == Some(h)));
    if !host_ok || !origin_ok || length > 16384 {
        return respond(s, "403 Forbidden", "text/plain", "forbidden");
    }

    while buf.len() < head_end + length {
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = String::from_utf8_lossy(&buf[head_end..head_end + length]);
    const JSON: &str = "application/json";

    match (method, path) {
        ("GET", "/") => respond(s, "200 OK", "text/html; charset=utf-8", PAGE),
        ("GET", "/api/config") => {
            let c = *shared.cfg.lock().unwrap();
            let json = format!(
                "{{\"config\":{},\"defaults\":{},\"path\":\"{}\"}}",
                config::to_json(&c),
                config::to_json(&config::defaults()),
                escape(&config::path().to_string_lossy())
            );
            respond(s, "200 OK", JSON, &json)
        }
        ("GET", "/api/live") => {
            let l = shared.live.lock().unwrap().clone();
            let json = format!(
                "{{\"name\":\"{}\",\"connected\":{},\"trusted\":{},\"paused\":{},\"axes\":[{},{},{},{}],\"buttons\":{},\"held\":[{},{}],\"latch\":[{},{}]}}",
                escape(&l.name),
                l.connected,
                l.trusted,
                l.paused,
                l.axes[0],
                l.axes[1],
                l.axes[2],
                l.axes[3],
                l.buttons,
                l.held[0],
                l.held[1],
                l.latch[0],
                l.latch[1]
            );
            respond(s, "200 OK", JSON, &json)
        }
        ("POST", "/api/config") => {
            let c = {
                let mut c = shared.cfg.lock().unwrap();
                config::apply_json(&mut c, &body);
                *c
            };
            match config::save(&c) {
                Ok(()) => respond(s, "200 OK", JSON, &config::to_json(&c)),
                Err(e) => respond(s, "500 Internal Server Error", "text/plain", &e.to_string()),
            }
        }
        // Names for the "Open app" and "Run Shortcut" pickers.
        ("GET", "/api/apps") => respond(s, "200 OK", JSON, &json_list(app_names())),
        ("GET", "/api/shortcuts") => {
            let out = std::process::Command::new("/usr/bin/shortcuts").arg("list").output();
            let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            respond(s, "200 OK", JSON, &json_list(text.lines().map(str::to_string).collect()))
        }
        ("POST", "/api/resume") => {
            crate::PAUSED.store(false, std::sync::atomic::Ordering::SeqCst);
            respond(s, "200 OK", JSON, "{}")
        }
        ("POST", "/api/quit") => {
            crate::QUIT.store(true, std::sync::atomic::Ordering::SeqCst);
            respond(s, "200 OK", JSON, "{}")
        }
        _ => respond(s, "404 Not Found", "text/plain", "not found"),
    }
}

/// Names of the apps in the usual application folders.
fn app_names() -> Vec<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let dirs = [
        "/Applications".to_string(),
        "/Applications/Utilities".to_string(),
        "/System/Applications".to_string(),
        "/System/Applications/Utilities".to_string(),
        format!("{home}/Applications"),
    ];
    let mut names = Vec::new();
    for dir in dirs {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if let Some(name) = entry.file_name().to_string_lossy().strip_suffix(".app") {
                names.push(name.to_string());
            }
        }
    }
    names
}

fn json_list(mut names: Vec<String>) -> String {
    names.retain(|n| !n.trim().is_empty());
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    let items: Vec<String> = names.iter().map(|n| format!("\"{}\"", escape(n))).collect();
    format!("[{}]", items.join(","))
}

fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .flat_map(|c| if c == '"' || c == '\\' { vec!['\\', c] } else { vec![c] })
        .collect()
}
