//! #9603 — Bun.serve facade backed by Perry's native HTTP server.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn compile(dir: &std::path::Path, source: &str) -> PathBuf {
    let entry = dir.join("main.ts");
    let output = dir.join("main_bin");
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(perry_bin())
        .current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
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

fn run_with_timeout(bin: &std::path::Path, secs: u64) -> (String, String) {
    run(Command::new(bin), secs)
}

fn run(mut command: Command, secs: u64) -> (String, String) {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn compiled binary");
    let mut stdout_pipe = child.stdout.take().expect("piped stdout");
    let mut stderr_pipe = child.stderr.take().expect("piped stderr");
    let stdout_reader = std::thread::spawn(move || {
        let mut output = String::new();
        let _ = stdout_pipe.read_to_string(&mut output);
        output
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut output = String::new();
        let _ = stderr_pipe.read_to_string(&mut output);
        output
    });

    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        match child.try_wait().expect("try_wait") {
            Some(status) => {
                let stdout = stdout_reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                assert!(
                    status.success(),
                    "compiled Bun.serve fixture failed\nstatus: {status:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
                return (stdout, stderr);
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let stdout = stdout_reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                panic!("Bun.serve fixture hung for >{secs}s\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[test]
fn named_serve_handles_fetch_responses_errors_and_lifecycle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = compile(
        dir.path(),
        r#"
import { serve } from "bun";

const server = serve({
  hostname: "127.0.0.1",
  port: 0,
  idleTimeout: 0,
  development: false,
  async fetch(request: Request, activeServer: any) {
    const url = new URL(request.url);
    if (url.pathname === "/error") {
      throw new Error("boom");
    }
    await new Promise<void>((resolve) => setTimeout(resolve, 5));
    const address = activeServer.requestIP(request)?.address ?? "unknown";
    return new Response(`${request.method}:${address}`, {
      status: 201,
      headers: { "x-bun": "perry" },
    });
  },
  async error(error: Error) {
    return new Response(error.message, { status: 503 });
  },
});

console.log(server.hostname, server.port > 0, server.development, server.protocol);
const response = await fetch(`http://127.0.0.1:${server.port}/`);
console.log(response.status, response.headers.get("x-bun"), await response.text());
const failed = await fetch(`http://127.0.0.1:${server.port}/error`);
console.log(failed.status, await failed.text());
server.unref();
server.ref();
await server.stop(true);
console.log("stopped");
"#,
    );
    let (stdout, stderr) = run_with_timeout(&bin, 30);
    assert_eq!(
        stdout, "127.0.0.1 true false http\n201 perry GET:127.0.0.1\n503 boom\nstopped\n",
        "unexpected stderr:\n{stderr}"
    );
}

/// `stop()` lets a large answer to a slow reader and a handler that still runs
/// finish, and its promise waits for both; `stop(true)` cuts them off. Windows
/// has taken the whole large answer from the server by then and still delivers
/// it, under Node too, so only the handler is cut off there.
#[test]
fn stop_waits_for_running_answers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = compile(
        dir.path(),
        r#"
import { serve } from "bun";
import { connect } from "node:net";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const size = 20000000;
for (const force of [false, true]) {
  const server = serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(request: Request) {
      if (new URL(request.url).pathname === "/big") return new Response("x".repeat(size));
      await wait(200);
      return new Response("late");
    },
  });
  const port = server.port;
  const open = (path: string) => {
    const socket = connect(port, "127.0.0.1");
    const client = { socket, received: 0, tail: "", closed: false, done: Promise.resolve() };
    client.done = new Promise<void>((resolve) => socket.on("close", () => {
      client.closed = true;
      resolve();
    }));
    socket.on("error", () => {});
    socket.on("data", (data) => {
      client.received += data.length;
      client.tail = String(data.subarray(-4));
      if (client.received === data.length && path === "/big") socket.pause();
    });
    socket.write(`GET ${path} HTTP/1.1\r\nHost: x\r\n\r\n`);
    return client;
  };
  const big = open("/big");
  while (big.received === 0) await wait(5);
  const late = open("/late");
  await wait(50);
  let resolved = false;
  const stopped = server.stop(force).then(() => {
    resolved = true;
  });
  await wait(20);
  console.log("resolved early", resolved);
  big.socket.resume();
  await Promise.all([big.done, late.done, stopped]);
  console.log("big", big.received > size, "late", late.tail === "late");
}
"#,
    );
    let (stdout, stderr) = run_with_timeout(&bin, 60);
    let forced_big = cfg!(windows);
    assert_eq!(
        stdout,
        format!(
            "resolved early false\nbig true late true\nresolved early true\nbig {forced_big} late false\n"
        ),
        "unexpected stderr:\n{stderr}"
    );
}

#[test]
fn tls_options_fail_with_an_explicit_diagnostic() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = compile(
        dir.path(),
        r#"
import { serve } from "bun";
try {
  serve({ port: 0, tls: { key: "x", cert: "x" }, fetch: () => new Response("x") });
} catch (error: any) {
  console.log(error.code, error.message);
}
"#,
    );
    let (stdout, stderr) = run_with_timeout(&bin, 30);
    assert_eq!(
        stdout, "ERR_NOT_SUPPORTED Bun.serve TLS options are not supported by Perry yet\n",
        "unexpected stderr:\n{stderr}"
    );
}

/// The body arrives after the headers, in parts, or not at all: the handler
/// reads all of it, and the connection stays usable when it reads none.
#[test]
fn a_body_that_arrives_after_the_headers_is_complete() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = compile(
        dir.path(),
        r#"
import { serve } from "bun";
import { connect } from "node:net";

let handled = 0;
const server = serve({
  hostname: "127.0.0.1",
  port: 0,
  maxRequestBodySize: 200000,
  async fetch(request: Request) {
    handled++;
    const path = new URL(request.url).pathname;
    if (path === "/ignore") return new Response("ignored");
    if (path === "/null") return new Response(String(request.body === null));
    if (path === "/json") return new Response(JSON.stringify(await request.json()));
    if (path === "/copy") return new Response(String((await new Request(request).text()).length));
    if (path === "/form") {
      const file: any = (await request.formData()).get("file");
      return new Response(`${file.name} ${file.size}`);
    }
    if (path === "/clone") {
      const copy = request.clone();
      return new Response(`${(await copy.text()).length} ${(await request.arrayBuffer()).byteLength}`);
    }
    return new Response(String((await request.text()).length));
  },
});

// Sends each part on its own turn and prints the status and the body of
// every response.
async function send(label: string, parts: string[], leave = false) {
  const socket = connect(server.port, "127.0.0.1");
  let received = "";
  socket.on("data", (data) => (received += data));
  socket.on("error", () => {});
  const closed = new Promise<void>((resolve) => socket.on("close", () => resolve()));
  for (const part of parts) {
    socket.write(part);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  if (leave) socket.destroy();
  await closed;
  const answers = received.split("HTTP/1.1 ").slice(1)
    .map((r) => `${r.slice(0, 3)}:${r.split("\r\n\r\n").slice(1).join("")}`);
  console.log(label, answers.join(" | "));
}
const head = (path: string, more: string) => `POST ${path} HTTP/1.1\r\nHost: x\r\n${more}\r\n`;
const sized = (n: number, close = true) =>
  `Content-Length: ${n}\r\n${close ? "Connection: close\r\n" : ""}`;
const big = "x".repeat(60000);

for (const n of [1, 1000, 65536, 200000]) {
  const body = "x".repeat(n);
  await send(`late ${n}`, [head("/", sized(n)), body]);
  await send(`together ${n}`, [head("/", sized(n)) + body]);
}
await send("in parts", [head("/", sized(180000)) + big, big, big]);
await send("json", [head("/json", sized(9)), '{"a"', ":[1]}"]);
await send("copy", [head("/copy", sized(60000)), big]);
await send("clone", [head("/clone", sized(60000)), big]);
for (const n of [65536, 150000]) {
  const form = `--B\r\nContent-Disposition: form-data; name="file"; filename="f"\r\n\r\n${"f".repeat(n)}\r\n--B--\r\n`;
  await send(`form ${n}`, [head("/form", sized(form.length) + "Content-Type: multipart/form-data; boundary=B\r\n"), form]);
}
await send("chunked", [head("/", "Transfer-Encoding: chunked\r\nConnection: close\r\n"), "3\r\nabc\r\n", "2\r\nde\r\n0\r\n\r\n"]);
await send("ignored, then another", [head("/ignore", sized(60000, false)), big, head("/", sized(2)) + "ok"]);
await send("length 0", [head("/null", sized(0))]);
await send("get", ["GET /null HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"]);
await send("expect", [head("/", sized(2) + "Expect: 100-continue\r\n"), "ok"]);
await send("too large", [head("/", sized(200001))]);
const before = handled;
await send("client leaves", [head("/", sized(60000)), "x"], true);
await send("after it", [head("/", sized(2)) + "ok"]);
console.log(handled - before);
await server.stop(true);
"#,
    );
    let (stdout, _) = run_with_timeout(&bin, 60);
    let expected = r#"late 1 200:1
together 1 200:1
late 1000 200:1000
together 1000 200:1000
late 65536 200:65536
together 65536 200:65536
late 200000 200:200000
together 200000 200:200000
in parts 200:180000
json 200:{"a":[1]}
copy 200:60000
clone 200:60000 60000
form 65536 200:f 65536
form 150000 200:f 150000
chunked 200:5
ignored, then another 200:ignored | 200:2
length 0 200:true
get 200:true
expect 100: | 200:2
too large 413:
client leaves 
after it 200:2
1
"#;
    assert_eq!(stdout, expected);
}

/// 20,000 requests on one connection under a small nursery: a collection falls
/// in every part of an exchange, and a finished one keeps nothing alive while
/// the connection stays open.
#[test]
fn a_long_lived_connection_stays_correct_and_small() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = compile(
        dir.path(),
        r#"
import { serve } from "bun";
import { connect } from "node:net";

const server = serve({
  hostname: "127.0.0.1",
  port: 0,
  async fetch(request: Request): Promise<any> {
    const path = new URL(request.url).pathname;
    const { byteLength } = await request.arrayBuffer();
    if (path === "/nothing") return undefined;
    if (path === "/later") await new Promise((resolve) => setImmediate(resolve));
    return new Response(`<${path}:${byteLength}>`);
  },
  error: (error: any) => new Response(`<${error.name}>`, { status: 503 }),
});

const paths = ["/a", "/nothing", "/later", "/b"];
const batch = 100;
const request = Array.from({ length: batch }, (_, i) =>
  `GET ${paths[i % 4]} HTTP/1.1\r\nHost: x\r\n\r\n`).join("");
const expected = Array.from({ length: batch }, (_, i) =>
  ["</a:0>", "<TypeError>", "</later:0>", "</b:0>"][i % 4]).join("");

const socket = connect(server.port, "127.0.0.1");
let received = "";
let wake = () => {};
socket.on("data", (data) => {
  received += data;
  if (received.split(">").length > batch) wake();
});
let wrong = 0;
let early = 0;
for (let round = 1; round <= 200; round++) {
  const answered = new Promise<void>((resolve) => (wake = resolve));
  socket.write(request);
  await answered;
  if (received.match(/<[^>]*>/g)!.join("") !== expected) wrong++;
  received = "";
  if (round === 60) early = process.memoryUsage().rss;
}
// 14,000 exchanges later. Kept alive, they were about 6 KB each.
const grown = (process.memoryUsage().rss - early) / 1048576;
console.log("wrong", wrong, grown < 40 ? "small" : `grew ${grown} MiB`);
socket.destroy();
await server.stop(true);
"#,
    );
    let mut command = Command::new(&bin);
    command.env("PERRY_GC_SCAVENGE_NURSERY_MB", "1");
    let (stdout, stderr) = run(command, 120);
    assert_eq!(stdout, "wrong 0 small\n", "unexpected stderr:\n{stderr}");
}

/// A large answer read slowly arrives in full, and one the client leaves in
/// the middle does not disturb the server.
#[test]
fn a_large_answer_survives_a_slow_reader_and_a_leaving_client() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = compile(
        dir.path(),
        r#"
import { serve } from "bun";
import { connect } from "node:net";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
let handled = 0;
const server = serve({
  hostname: "127.0.0.1",
  port: 0,
  async fetch(request: Request) {
    handled++;
    await wait(1);
    return new Response(new URL(request.url).pathname === "/big" ? "x".repeat(8000000) : "small");
  },
});
const get = (path: string) => `GET ${path} HTTP/1.1\r\nHost: x\r\n\r\n`;
function client() {
  const socket = connect(server.port, "127.0.0.1");
  // `n` and `tail` cover the body alone.
  const c: any = { socket, head: "", body: false, n: 0, tail: "" };
  socket.on("error", () => {});
  socket.on("data", (d: any) => {
    let text = String(d);
    if (!c.body) {
      c.head += text;
      const end = c.head.indexOf("\r\n\r\n");
      if (end < 0) return;
      c.body = true;
      text = c.head.slice(end + 4);
    }
    c.n += text.length;
    c.tail = (c.tail + text).slice(-5);
  });
  c.ask = async (path: string, until: number) => {
    c.head = "";
    c.body = false;
    c.n = 0;
    c.tail = "";
    socket.write(get(path));
    while (c.n < until) await wait(1);
    while (path === "/" && !c.tail.endsWith("small")) await wait(1);
  };
  return c;
}
const slow = client();
await slow.ask("/", 1);
const answer = slow.ask("/big", 8000000);
await wait(20);
slow.socket.pause();
await wait(100);
slow.socket.resume();
await answer;
await slow.ask("/", 1);
console.log("a slow reader has all of it");
slow.socket.destroy();
for (let i = 0; i < 20; i++) {
  const leaving = client();
  await leaving.ask("/", 1);
  await leaving.ask("/big", 1000);
  leaving.socket.destroy();
}
const last = client();
await last.ask("/", 1);
console.log("20 clients left", handled);
last.socket.destroy();
await server.stop(true);
console.log("stopped");
"#,
    );
    let (stdout, stderr) = run_with_timeout(&bin, 60);
    assert_eq!(
        stdout, "a slow reader has all of it\n20 clients left 44\nstopped\n",
        "unexpected stderr:\n{stderr}"
    );
}
