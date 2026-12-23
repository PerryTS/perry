//! `PERRY_VERIFY_FACTS=1` checks the class of an awaited value. An object
//! literal that gets a key after its birth has class id 0 and names its class
//! by its layout word; the check stopped a correct program there (exit 86).

use std::path::Path;
use std::process::{Command, Output};

const SOURCE: &str = r#"
const w = async (v: any) => v;
class K { p = "K"; }
async function main() {
  const late = await w({}); late.p = 1;
  const gone: any = { a: 1, b: 2 }; delete gone.a;
  const kept = await w(gone); kept.p = 2;
  const defined: any = {}; defined.p = 0;
  Object.defineProperty(defined, "p", { value: 3, writable: true, enumerable: true, configurable: true });
  const own = await w(defined);
  console.log(late.p, kept.p, own.p, (await w(new K())).p);
}
main();
"#;

/// The same awaits with one class each, for the control.
const LITERAL: &str = "class K { p = 1; } const w = async (v: any) => v;\n\
async function main() { const r = await w({}); r.p = 1; console.log(r.p, new K().p); }\nmain();\n";
const CLASS: &str = "class K { p = 1; } const w = async (v: any) => v;\n\
async function main() { const r = await w(new K()); const o: any = {}; o.p = 1; console.log(r.p, o.p); }\nmain();\n";

fn run(dir: &Path, name: &str, source: &str, sabotage: Option<&str>) -> Output {
    let entry = dir.join(format!("{name}.ts"));
    std::fs::write(&entry, source).unwrap();
    let binary = dir.join(name);
    let mut compile = Command::new(env!("CARGO_BIN_EXE_perry"));
    compile
        .current_dir(dir)
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_VERIFY_FACTS", "1")
        .env_remove("PERRY_FACTS_SABOTAGE")
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&binary);
    if let Some(kind) = sabotage {
        compile.env("PERRY_FACTS_SABOTAGE", kind);
    }
    let out = compile.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Command::new(&binary).current_dir(dir).output().unwrap()
}

#[test]
fn an_awaited_literal_with_a_late_key_is_no_false_proof() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(dir.path(), "late", SOURCE, None);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1 2 3 K\n");
}

#[test]
fn a_claim_of_the_wrong_class_still_stops() {
    for (name, source) in [("literal", LITERAL), ("class", CLASS)] {
        let dir = tempfile::tempdir().unwrap();
        let right = run(dir.path(), name, source, None);
        assert!(right.status.success(), "{name}: {right:?}");
        let wrong = run(dir.path(), name, source, Some("awaitsite-class"));
        let stderr = String::from_utf8_lossy(&wrong.stderr);
        assert_eq!(wrong.status.code(), Some(86), "{name}: {stderr}");
        assert!(stderr.contains("\"awaitsite\""), "{name}: {stderr}");
    }
}
