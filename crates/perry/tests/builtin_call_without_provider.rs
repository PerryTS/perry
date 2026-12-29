//! A builtin that no literal load links has no implementation of the exports
//! that live outside the runtime. A call of one gave
//! `undefined`: every id from `crypto.randomUUID()` was the same. It throws an
//! error that names the module, and reading the export still works.

use std::process::Command;

fn run(source: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    std::fs::write(&entry, source).expect("write");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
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
    let run = Command::new(&output).output().expect("run");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8_lossy(&run.stdout).into_owned()
}

const LOADS: &str = r#"
const name = (...parts: string[]) => ["node", parts.join("")].join(":");
const load = (...parts: string[]): any => process.getBuiltinModule(name(...parts));
const c = load("cry", "pto");
const z = load("zl", "ib");
const e = load("eve", "nts");
const n = load("n", "et");
const d = load("dgr", "am");
const h = load("ht", "tp");
const r = load("read", "line");
"#;

const IMPORTS: &str = r#"
import * as c from "node:crypto";
import * as z from "node:zlib";
"#;

/// Calls that a literal import links. No text here may name a module after
/// `node:` or use the identifiers of CommonJS: either one links more.
const CALLS: &str = r#"
const show = (path: string, object: any, call: () => any, message?: string) => {
  const [owner, ...names] = path.split(".");
  let result: string;
  try {
    call();
    result = "returned";
  } catch (error: any) {
    const hint = message ?? `${path} is not linked into this program. Import it by name: import { ${names[0]} } from "node:${owner}"`;
    result = error.message === hint ? error.code : error.message;
  }
  console.log(path, typeof object, result);
};
const bytes = Buffer.from("abcd");
show("crypto.randomUUID", c.randomUUID, () => c.randomUUID());
show("crypto.randomInt", c.randomInt, () => c.randomInt(0, 5, () => {}));
show("crypto.timingSafeEqual", c.timingSafeEqual, () => c.timingSafeEqual(bytes, bytes));
show("crypto.subtle.digest", c.subtle.digest, () => c.subtle.digest("SHA-1", bytes));
show("zlib.gzipSync", z.gzipSync, () => z.gzipSync("a"));
show("zlib.gzip", z.gzip, () => z.gzip("a", () => {}));
show("zlib.Gzip", z.Gzip, () => new z.Gzip());
const { crc32 } = z;
show("zlib.crc32", crc32, () => crc32("a"));
"#;

const MORE_CALLS: &str = r#"
show("crypto.setFips", c.setFips, () => c.setFips(true));
show("net.createServer", n.createServer, () => n.createServer());
show("http.Agent", h.Agent, () => new h.Agent());
show("dgram.createSocket", d.createSocket, () => d.createSocket("udp4"));
show("dgram.Socket", d.Socket, () => new d.Socket("udp4"));
const direct = "readline.createInterface is not available in this form. Use: "
  + 'import { createInterface } from "node:' + 'readline"; createInterface(...)';
const { createInterface } = r;
show("readline.createInterface", createInterface, () => createInterface({ input: process.stdin }), direct);
"#;

const NAMES: [&str; 8] = [
    "crypto.randomUUID",
    "crypto.randomInt",
    "crypto.timingSafeEqual",
    "crypto.subtle.digest",
    "zlib.gzipSync",
    "zlib.gzip",
    "zlib.Gzip",
    "zlib.crc32",
];
const MORE_NAMES: [&str; 6] = [
    "crypto.setFips",
    "net.createServer",
    "http.Agent",
    "dgram.createSocket",
    "dgram.Socket",
    "readline.createInterface",
];

fn lines(names: &[&str], result: &str) -> String {
    names
        .iter()
        .map(|name| format!("{name} function {result}\n"))
        .collect()
}

#[test]
fn a_call_without_a_provider_throws_and_names_the_module() {
    assert_eq!(
        run(&format!("{LOADS}{CALLS}{MORE_CALLS}")),
        lines(&NAMES, "ERR_BUILTIN_NOT_LINKED") + &lines(&MORE_NAMES, "ERR_BUILTIN_NOT_LINKED")
    );
}

#[test]
fn the_same_calls_return_when_the_source_names_the_modules() {
    assert_eq!(run(&format!("{IMPORTS}{CALLS}")), lines(&NAMES, "returned"));
}

/// These return `undefined` in Node too, and programs call them at start.
#[test]
fn a_setting_returns_without_a_provider() {
    let settings = r#"
console.log(e.setMaxListeners(20), n.setDefaultAutoSelectFamily(true));
console.log(n.setDefaultAutoSelectFamilyAttemptTimeout(500), c.setFips(false), c.setFips(0));
console.log(h.setMaxIdleHTTPParsers(10), h.OutgoingMessage.call({}), e.EventEmitter.call({}));
"#;
    assert_eq!(
        run(&format!("{LOADS}{settings}")),
        "undefined undefined\nundefined undefined undefined\nundefined undefined undefined\n"
    );
}

/// No load by a computed name here: the base class of streams has the static
/// functions of `events`, and `node:stream` alone links none of them.
#[test]
fn set_max_listeners_of_the_stream_class_returns() {
    let source = r#"
import { Stream } from "node:stream";
console.log((Stream as any).setMaxListeners(50));
"#;
    assert_eq!(run(source), "undefined\n");
}
