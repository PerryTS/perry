//! Every own key of a live native prototype has a declaration in the realm.
//!
//! The solver answers a read of a key no declaration on a native object's
//! chain has with `undefined`. That holds only when each prototype's
//! declaration lists every member the runtime installs on it, also the ones a
//! native payload's installer adds later. A member without effects is listed
//! too (`name = runtime(path, function)`, or `any` for an unknown value).
//! Symbol keys are not compared.

use perry_hir::realm_manifest::{RealmEffect, RealmEntry, RealmKind};
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// One instance of each native kind: an installer runs at the first birth.
const BIRTHS: &str = r#"
const keep: any[] = [];
const births: [string, () => any][] = [
  ["AbortController", () => new AbortController()],
  ["Blob", () => new Blob(["a"])],
  ["File", () => new File(["a"], "f")],
  ["FormData", () => new FormData()],
  ["Request", () => new Request("http://a.b/")],
  ["Response", () => new Response("a")],
  ["URL", () => new URL("http://a.b/?c=d").searchParams],
  ["CustomEvent", () => new CustomEvent("a")],
  ["DOMException", () => new DOMException("a", "b")],
  ["WeakRef", () => new WeakRef(keep)],
  ["Collator", () => new Intl.Collator("en")],
  ["ReadableStream", () => new ReadableStream({ start(c) { keep.push(c); } }).getReader()],
  ["byte stream", () => new ReadableStream({ type: "bytes", start(c: any) { keep.push(c); } } as any).getReader({ mode: "byob" } as any)],
  ["WritableStream", () => new WritableStream().getWriter()],
  ["TransformStream", () => new TransformStream()],
  ["MessageChannel", () => new MessageChannel()],
  ["performance", () => [perf_hooks.performance.mark("a"), perf_hooks.performance.measure("b", "a")]],
  ["AsyncLocalStorage", () => new async_hooks.AsyncLocalStorage()],
  ["AsyncResource", () => new async_hooks.AsyncResource("X")],
  ["Hash", () => crypto.createHash("sha256")],
  ["Hmac", () => crypto.createHmac("sha256", "k")],
  ["Cipheriv", () => crypto.createCipheriv("aes-128-cbc", Buffer.alloc(16), Buffer.alloc(16))],
  ["Decipheriv", () => crypto.createDecipheriv("aes-128-cbc", Buffer.alloc(16), Buffer.alloc(16))],
  ["Sign", () => crypto.createSign("sha256")],
  ["Verify", () => crypto.createVerify("sha256")],
  ["Session", () => new inspector.Session()],
  ["Socket", () => new net.Socket()],
  ["net.Server", () => net.createServer()],
  ["BlockList", () => new net.BlockList()],
  ["SocketAddress", () => new net.SocketAddress()],
  ["http.Server", () => http.createServer()],
  ["https.Server", () => https.createServer({})],
  ["Agent", () => new http.Agent()],
  ["PassThrough", () => new stream.PassThrough()],
  ["DatabaseSync", () => new sqlite.DatabaseSync(":memory:").prepare("select 1")],
  ["Gzip", () => zlib.createGzip()],
];
for (const [name, birth] of births) {
  try { keep.push(birth()); } catch (e) { console.log("birth\t" + name + "\t" + e); }
}
function keys(name: string, get: () => any) {
  let proto: any;
  try { proto = get(); } catch (e) { proto = undefined; }
  if (proto === undefined || proto === null) { console.log("absent\t" + name); return; }
  for (const k of Reflect.ownKeys(proto)) if (typeof k === "string") console.log("key\t" + name + "\t" + k);
  console.log("done\t" + name);
}
"#;

const MODULES: &[&str] = &[
    "async_hooks",
    "crypto",
    "http",
    "https",
    "inspector",
    "net",
    "perf_hooks",
    "sqlite",
    "stream",
    "zlib",
];

/// `node:net.Socket.prototype` as (module, export path); `None` for an
/// intrinsic no program names (`%ArrayIteratorPrototype%`).
fn path(name: &str) -> Option<(Option<&str>, &str)> {
    let path = name.strip_suffix(".prototype")?;
    let (module, path) = match path.strip_prefix("node:") {
        Some(rest) => {
            let (module, path) = rest.split_once('.')?;
            (Some(module), path)
        }
        None => (None, path),
    };
    let named = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    path.chars().all(named).then_some((module, path))
}

fn realm() -> BTreeMap<&'static str, &'static RealmEntry> {
    perry_realm_table::REALM
        .iter()
        .map(|e| (e.name, e))
        .collect()
}

/// The prototypes on the chain of an object some declaration makes
/// (`fresh(P)`): the ones whose lookup may answer "absent".
fn born(realm: &BTreeMap<&'static str, &'static RealmEntry>) -> BTreeSet<&'static str> {
    fn effects(effects: &[RealmEffect]) -> String {
        format!("{effects:?}")
    }
    let text: String = realm.values().map(|e| effects(e.effects)).collect();
    let mut out = BTreeSet::new();
    for (&name, e) in realm {
        if e.kind != RealmKind::Prototype || !text.contains(&format!("{name:?}")) {
            continue;
        }
        let mut at = Some(name);
        while let Some(entry) = at.and_then(|n| realm.get(n)) {
            out.insert(entry.name);
            at = entry.proto;
        }
    }
    out
}

#[test]
fn every_live_prototype_key_has_a_declaration() {
    let realm = realm();
    // better-sqlite3 is a package: its objects need it installed.
    let named: Vec<_> = realm
        .values()
        .filter(|e| e.kind == RealmKind::Prototype && !e.name.starts_with("node:better-sqlite3."))
        .filter_map(|e| path(e.name).map(|p| (e.name, p)))
        .collect();
    let mut modules: BTreeSet<&str> = MODULES.iter().copied().collect();
    modules.extend(named.iter().filter_map(|(_, (m, _))| *m));
    let ident = |m: &str| m.replace(['/', '-'], "_");
    let mut source: String = modules
        .iter()
        .map(|m| format!("import * as {} from \"node:{m}\";\n", ident(m)))
        .collect();
    source.push_str(BIRTHS);
    for (name, (module, path)) in &named {
        let root = module.map_or("globalThis".into(), ident);
        source.push_str(&format!(
            "keys({name:?}, () => ({root} as any).{path}.prototype);\n"
        ));
    }
    source.push_str("process.exit(0);\n");

    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let binary = dir.path().join("main_bin");
    std::fs::write(&entry, source).expect("write fixture");
    // The facts are what is under test: the program runs without them.
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .args([
            "compile",
            entry.to_str().unwrap(),
            "--no-cache",
            "--facts",
            "off",
            "-o",
        ])
        .arg(&binary)
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "compile failed\n{}\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(binary).output().expect("run the program");
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );

    let mut undeclared = Vec::new();
    let mut read = BTreeSet::new();
    for line in stdout.lines() {
        let row: Vec<&str> = line.split('\t').collect();
        match row[..] {
            ["key", proto, key] if !realm[proto].own.iter().any(|p| !p.symbol && p.key == key) => {
                undeclared.push(format!("{proto}: {key}"))
            }
            ["key", ..] => {}
            ["done", proto] => {
                read.insert(proto);
            }
            ["absent", _] => {}
            _ => panic!("{line}"),
        }
    }
    assert!(
        undeclared.is_empty(),
        "the runtime installs members their prototype's declaration does not list \
         (add them to its `members`, `name = runtime(path, any)` for one without effects):\n{}",
        undeclared.join("\n")
    );
    let missing: Vec<_> = born(&realm)
        .into_iter()
        .filter(|name| path(name).is_some() && !name.starts_with("node:better-sqlite3."))
        .filter(|name| !read.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "a declaration makes objects of these prototypes, but the program cannot read them: {missing:?}"
    );
}
