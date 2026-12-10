//! Regression test for #5131: a `node:http` server that consumes the request
//! body (`req.on('data')` + `req.on('end')`) on a request that actually carries
//! a body segfaulted (SIGSEGV / exit 139).
//!
//! The crash was fixed on `main` by the http/stream work that landed after the
//! issue was filed (v0.5.1167); this test guards against a regression. It needs
//! the default (auto-optimize) build — `PERRY_NO_AUTO_OPTIMIZE=1` produces a
//! runtime-only binary where `node:http` dispatch is a no-op stub.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

/// The issue's repro: a POST whose body is consumed via `req.on('data')` /
/// `req.on('end')` must round-trip without crashing.
#[test]
fn http_server_consuming_post_body_does_not_segfault() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        r#"
import http from "node:http";
const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => { res.writeHead(200); res.end("len:" + body.length); });
});
server.listen(0, () => {
  const port = (server.address() as { port: number }).port;
  const r = http.request({ port, method: "POST" }, (res) => {
    let d = ""; res.on("data", (c) => (d += c));
    res.on("end", () => { console.log(d); server.close(); });
  });
  r.write("payload-bytes");
  r.end();
});
"#,
    );
    assert_eq!(stdout, "len:13\n");
}

/// A larger, chunk-collected body (`Buffer.concat`) must also round-trip — this
/// exercises the multi-chunk data path and more allocation pressure.
#[test]
fn http_server_consuming_large_post_body() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        r#"
import http from "node:http";
const big = "x".repeat(100000);
const server = http.createServer((req, res) => {
  const chunks: Buffer[] = [];
  req.on("data", (c) => chunks.push(c as Buffer));
  req.on("end", () => {
    const body = Buffer.concat(chunks).toString();
    res.writeHead(200);
    res.end("len:" + body.length);
  });
});
server.listen(0, () => {
  const port = (server.address() as { port: number }).port;
  const r = http.request({ port, method: "POST" }, (res) => {
    let d = ""; res.on("data", (c) => (d += c));
    res.on("end", () => { console.log(d); server.close(); });
  });
  r.write(big);
  r.end();
});
"#,
    );
    assert_eq!(stdout, "len:100000\n");
}
