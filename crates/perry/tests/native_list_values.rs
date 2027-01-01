//! Values that a native call keeps in a list of its own stay alive while the
//! call goes on allocating. Each program runs with a collection at every birth.

#[path = "support/gc_stress.rs"]
mod gc_stress;

fn stdout_of(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let run = gc_stress::compile_and_run(dir.path(), source, &[]);
    String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n")
}

#[test]
fn append_header_keeps_the_elements_that_getters_made() {
    let source = r#"
import * as http from "node:http";
const list: any = [];
for (let i = 0; i < 12; i++) {
  Object.defineProperty(list, i, { enumerable: true, get: () => "value-" + "x".repeat(40) + "-" + i });
}
const req: any = http.request({ host: "127.0.0.1", port: 1 });
req.on("error", () => {});
req.setHeader("x-list", "first");
req.appendHeader("x-list", list);
const got = req.getHeader("x-list");
const right = got.filter((s: string, i: number) => i > 0 && s === "value-" + "x".repeat(40) + "-" + (i - 1));
console.log(got[0], right.length);
req.destroy();
"#;
    assert_eq!(stdout_of(source), "first 12\n");
}

#[test]
fn a_session_keeps_the_stream_listeners_that_ran_once() {
    let source = r#"
import * as http2 from "node:http2";
const server = http2.createServer();
const seen: string[] = [];
let made = 0;
server.on("session", (session: any) => {
  const at = made++;
  for (let k = 0; k < 6; k++) {
    const tag = at + "-" + k + "-" + "y".repeat(30);
    session.once("stream", (_: any, headers: any) => { seen.push(tag + headers[":path"]); });
  }
});
server.on("request", (req: any, res: any) => { req.resume(); res.end("ok"); });
const total = 10;
server.listen(0, () => {
  let left = total;
  for (let i = 0; i < total; i++) {
    const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
    const req = client.request({ ":path": "/p", ":method": "POST" });
    req.resume();
    req.on("close", () => {
      client.close();
      if (--left === 0) {
        server.close();
        console.log(seen.length, seen.filter((x) => x.endsWith("y".repeat(30) + "/p")).length);
      }
    });
    req.end("body");
  }
});
"#;
    assert_eq!(stdout_of(source), "60 60\n");
}

#[test]
fn raw_listeners_keeps_every_wrapper_it_makes() {
    let source = r#"
import * as readline from "node:readline";
import { PassThrough } from "node:stream";
const rl: any = readline.createInterface({ input: new PassThrough() });
let sum = 0;
for (let i = 0; i < 30; i++) {
  const text = "t" + i;
  rl.once("custom", (x: number) => { sum += x + text.length; });
}
const raw = rl.rawListeners("custom");
console.log(raw.filter((w: any) => typeof w.listener === "function").length);
for (const wrapper of raw) wrapper(1);
console.log(sum, rl.listenerCount("custom"));
rl.close();
"#;
    assert_eq!(stdout_of(source), "30\n110 0\n");
}

#[test]
fn a_build_keeps_every_output_it_makes() {
    let source = r#"
import { build } from "bun";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const dir = mkdtempSync(join(tmpdir(), "bun-outputs-"));
const entrypoints: string[] = [];
for (let i = 0; i < 12; i++) {
  const path = join(dir, "e" + i + ".js");
  writeFileSync(path, "export const v = \"text number " + i + "\";\n");
  entrypoints.push(path);
}
const result: any = await build({ entrypoints });
let right = 0;
for (const output of result.outputs) if ((await output.text()).includes("text number")) right++;
console.log(result.success, right);
rmSync(dir, { recursive: true });
"#;
    assert_eq!(stdout_of(source), "true 12\n");
}
