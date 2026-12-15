//! A loopback static-file server for `perry run web-runtime`.
//!
//! Only `127.0.0.1`, only GET and HEAD, and only files whose canonical path
//! lies under the served directory. The `Host` header must name the loopback
//! address and port, which keeps a page on another origin from reaching the
//! server through a rebinding DNS name.

use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

const MAX_REQUEST_HEAD: usize = 16 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct StaticServer {
    addr: SocketAddr,
}

impl StaticServer {
    pub(super) fn start(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        thread::Builder::new()
            .name("perry-run-static".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let root = root.clone();
                    let _ = thread::Builder::new()
                        .name("perry-run-conn".into())
                        .spawn(move || {
                            let _ = serve_connection(stream, &root, addr.port());
                        });
                }
            })?;
        Ok(Self { addr })
    }

    pub(super) fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.addr.port())
    }
}

fn serve_connection(mut stream: TcpStream, root: &Path, port: u16) -> io::Result<()> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let mut head = Vec::new();
    let mut chunk = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk)?;
        if n == 0 || head.len() + n > MAX_REQUEST_HEAD {
            return write_response(&mut stream, &Response::status(431), true);
        }
        head.extend_from_slice(&chunk[..n]);
    }
    let (response, head_only) = respond(root, &head, port);
    write_response(&mut stream, &response, head_only)
}

pub(super) struct Response {
    pub(super) status: u16,
    pub(super) content_type: &'static str,
    pub(super) allow: bool,
    pub(super) body: Vec<u8>,
}

impl Response {
    fn status(status: u16) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            allow: false,
            body: Vec::new(),
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    }
}

fn write_response(stream: &mut TcpStream, response: &Response, head_only: bool) -> io::Result<()> {
    let mut out = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        response.status,
        reason(response.status),
        response.content_type,
        response.body.len(),
    );
    if response.allow {
        out.push_str("Allow: GET, HEAD\r\n");
    }
    out.push_str("\r\n");
    stream.write_all(out.as_bytes())?;
    if !head_only {
        stream.write_all(&response.body)?;
    }
    stream.flush()
}

/// The response to a request head, and whether only its head is sent.
pub(super) fn respond(root: &Path, head: &[u8], port: u16) -> (Response, bool) {
    let Ok(text) = std::str::from_utf8(head) else {
        return (Response::status(400), true);
    };
    let mut lines = text.split("\r\n");
    let mut request = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(target), Some(version), None) = (
        request.next(),
        request.next(),
        request.next(),
        request.next(),
    ) else {
        return (Response::status(400), true);
    };
    if !version.starts_with("HTTP/1.") {
        return (Response::status(400), true);
    }
    let head_only = method == "HEAD";
    if method != "GET" && !head_only {
        return (
            Response {
                allow: true,
                ..Response::status(405)
            },
            true,
        );
    }
    let host = lines.take_while(|line| !line.is_empty()).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    });
    let allowed = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !host.is_some_and(|host| allowed.iter().any(|a| a.eq_ignore_ascii_case(host))) {
        return (Response::status(403), head_only);
    }
    let path = match resolve(root, target) {
        Ok(path) => path,
        Err(status) => return (Response::status(status), head_only),
    };
    match fs::read(&path) {
        Ok(body) => (
            Response {
                status: 200,
                content_type: content_type(&path),
                allow: false,
                body,
            },
            head_only,
        ),
        Err(_) => (Response::status(404), head_only),
    }
}

/// Map a request target to a file under `root` (already canonical), or the
/// status that refuses it.
pub(super) fn resolve(root: &Path, target: &str) -> Result<PathBuf, u16> {
    if !target.starts_with('/') {
        return Err(400);
    }
    let path = target.split(['?', '#']).next().unwrap_or("");
    let decoded = percent_decode(path).ok_or(400u16)?;
    if decoded.contains('\0') {
        return Err(400);
    }
    let mut file = root.to_path_buf();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(403),
            part if cfg!(windows) && part.contains(['\\', ':']) => return Err(403),
            part => file.push(part),
        }
    }
    let mut real = file.canonicalize().map_err(|_| 404u16)?;
    if !real.starts_with(root) {
        return Err(403);
    }
    if real.is_dir() {
        real.push("index.html");
        real = real.canonicalize().map_err(|_| 404u16)?;
        if !real.starts_with(root) {
            return Err(403);
        }
    }
    real.is_file().then_some(real).ok_or(404)
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let pair = text.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(pair, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub(super) fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" | "map" => "application/json",
        "css" => "text/css; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests;
