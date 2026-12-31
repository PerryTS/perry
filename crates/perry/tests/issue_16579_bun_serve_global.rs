//! #16579 — a program whose only server is the free `Bun.serve` global.
//!
//! No import names `node:http` or `bun`, so nothing but the `Bun.serve` call
//! itself reaches the node:http constructors its server mints: the listen's
//! `net.Server` (an EventEmitter, born at startup) and each request's
//! `IncomingMessage` / `ServerResponse` (born at the first request). Before
//! the fix the program aborted with "runtime layout NATIVE_CTOR_... is born,
//! but the program's realm does not reach it": at startup with a literal port,
//! at the first request when the port came from `process.env`.
//!
//! Node cannot run Bun code, so the expected output is written here, as Bun
//! prints it. The test is the HTTP client: it binds nothing itself, reads the
//! port the server prints, sends one request over loopback and stops the
//! server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn compile_with(dir: &Path, source: &str, flags: &[&str]) -> PathBuf {
    let entry = dir.join("main.ts");
    let output = dir.join("main_bin");
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(perry_bin())
        .current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .args(flags)
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    output
}

fn compile(dir: &Path, source: &str) -> PathBuf {
    compile_with(dir, source, &[])
}

/// Kills the server when the test ends, also on a failed assertion.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start the binary, read its first stdout line, and return the server with
/// that line. A server that exits first fails the test with its stderr.
fn start(bin: &Path, env: &[(&str, &str)]) -> (Server, String) {
    let mut child = Command::new(bin)
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn compiled binary");
    let stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(Duration::from_secs(30)).unwrap_or_default();
    if line.is_empty() {
        let _ = child.kill();
        let _ = child.wait();
        let mut err = String::new();
        let _ = stderr.read_to_string(&mut err);
        panic!("server printed nothing before exiting or timing out\nstderr:\n{err}");
    }
    // Keep stderr drained so the server never blocks on a full pipe.
    std::thread::spawn(move || {
        let mut sink = Vec::new();
        let _ = stderr.read_to_end(&mut sink);
    });
    (Server(child), line.trim_end().to_string())
}

/// One `GET /` over loopback; the status line and body of the response.
fn get(port: u16) -> (String, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to the server");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("the server answers and closes");
    let status = response.lines().next().unwrap_or_default().to_string();
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    (status, body)
}

#[test]
fn literal_port_global_serve_starts_and_answers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = compile(
        dir.path(),
        r#"
const server = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("ok") });
console.log("up " + server.port);
"#,
    );
    let (_server, line) = start(&bin, &[]);
    let port: u16 = line
        .strip_prefix("up ")
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("unexpected first line {line:?}"));
    assert!(port > 0, "{line}");
    let (status, body) = get(port);
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert_eq!(body, "ok");
}

#[test]
fn env_port_global_serve_answers_the_first_request() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = compile(
        dir.path(),
        r#"
const server = Bun.serve({
  port: Number(process.env.PORT || 0),
  hostname: "127.0.0.1",
  async fetch(req: Request, srv: any) {
    const ip = srv.requestIP(req);
    const url = new URL(req.url);
    return new Response(`${req.method} ${url.pathname} ${ip ? ip.address : "none"}\n`);
  },
});
console.log("listening " + server.port);
"#,
    );
    let (_server, line) = start(&bin, &[("PORT", "0")]);
    let port: u16 = line
        .strip_prefix("listening ")
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("unexpected first line {line:?}"));
    let (status, body) = get(port);
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert_eq!(body, "GET / 127.0.0.1\n");
}

/// A server that is reached through a value of `Bun` instead of a direct call.
#[track_caller]
fn check_served_through(flags: &[&str], serve: &str) {
    check_served_through_modules(flags, &[], serve);
}

/// The same with other modules of the program: `(file name, source)`.
#[track_caller]
fn check_served_through_modules(flags: &[&str], modules: &[(&str, &str)], serve: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, source) in modules {
        std::fs::write(dir.path().join(name), source).expect("write module");
    }
    let source = format!(
        r#"
{serve}
const server = serve({{ hostname: "127.0.0.1", port: 0, fetch: () => new Response("ok") }});
console.log("up " + server.port);
"#
    );
    let bin = compile_with(dir.path(), &source, flags);
    let (_server, line) = start(&bin, &[]);
    let port: u16 = line
        .strip_prefix("up ")
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("unexpected first line {line:?}"));
    assert_eq!(get(port), ("HTTP/1.1 200 OK".into(), "ok".into()));
}

#[test]
fn an_alias_of_bun_serves() {
    check_served_through(&[], "const B = Bun; const serve = (o: any) => B.serve(o);");
}

#[test]
fn an_alias_of_bun_serves_on_the_bun_platform() {
    check_served_through(
        &["--platform", "bun"],
        "const B = Bun; const serve = (o: any) => B.serve(o);",
    );
}

#[test]
fn a_member_taken_from_bun_serves() {
    check_served_through(&[], "const { serve } = Bun as any;");
}

#[test]
fn bun_as_a_shorthand_property_serves() {
    check_served_through(
        &[],
        "const o = { Bun }; const serve = (options: any) => o.Bun.serve(options);",
    );
}

#[test]
fn a_dynamic_import_of_bun_serves() {
    check_served_through(
        &[],
        "const bun: any = await import(\"bun\"); const serve = (o: any) => bun.serve(o);",
    );
}

#[test]
fn a_serve_exported_again_by_another_module_serves() {
    check_served_through_modules(
        &[],
        &[("again.ts", "export { serve } from \"bun\";\n")],
        "import { serve } from \"./again\";",
    );
}

#[test]
fn an_imported_serve_kept_in_a_variable_serves() {
    check_served_through(
        &[],
        "import { serve as imported } from \"bun\"; const serve: any = [imported][0];",
    );
}

#[test]
fn bun_of_the_global_object_serves_on_the_bun_platform() {
    check_served_through(
        &["--platform", "bun"],
        "const serve = (o: any) => (globalThis as any).Bun.serve(o);",
    );
}
