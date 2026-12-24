//! `PERRY_VERIFY_FACTS=1` checks the kind of every located call's value. The
//! state of a rewritten hash chain is a number of the runtime where the facts
//! hold the Hash object; the check stopped every such program (exit 86).

use std::process::Command;

const SOURCE: &str = r#"
import { createHash, createHmac } from "node:crypto";
console.log(createHash("md5").update("a").digest("hex"));
const h = createHmac("md5", "k");
h.update("a");
h.update("b");
console.log(h.digest("hex"), createHash("sha1").update("a").update("b").digest().length);
"#;

#[test]
fn a_hash_chain_is_no_false_proof() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("hash.ts");
    std::fs::write(&entry, SOURCE).unwrap();
    let binary = dir.path().join("hash");
    let compiled = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_VERIFY_FACTS", "1")
        .env_remove("PERRY_FACTS_SABOTAGE")
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&compiled.stderr);
    assert!(compiled.status.success(), "{stderr}");
    let out = Command::new(&binary).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "0cc175b9c0f1b6a831c399e269772661\n3c09015047adcf83a96f5fdfa75fde59 20\n"
    );
}
