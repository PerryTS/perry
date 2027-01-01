//! R2 (install by member): a program that calls crypto members by name links
//! none of the crypto name routers; one that can resolve a member by name at
//! run time links them. Values whose methods the runtime dispatches through
//! the crypto install (Sign/Verify handles, KeyObjects) install it at birth.
//! A Compression Streams codec is linked only with a constructor that can
//! select it.
#![cfg(target_os = "linux")]

use std::process::Command;
use tempfile::TempDir;

/// The folder that holds the program `main`, and what it printed.
fn compile_and_run(source: &str) -> (TempDir, String) {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    std::fs::write(dir.join("main.ts"), source).unwrap();
    let output = dir.join("main");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .env("PERRY_KEEP_SYMBOLS", "1")
        .arg("compile")
        .arg(dir.join("main.ts"))
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        .arg("--no-auto-optimize")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&output).output().expect("run binary");
    assert!(
        run.status.success(),
        "binary failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    (folder, String::from_utf8_lossy(&run.stdout).into_owned())
}

fn defines(folder: &TempDir, needle: &str) -> bool {
    let nm = Command::new("nm")
        .arg("--defined-only")
        .arg(folder.path().join("main"))
        .output()
        .expect("run nm");
    assert!(nm.status.success());
    String::from_utf8_lossy(&nm.stdout)
        .lines()
        .any(|line| line.contains(needle))
}

const HASH_ONLY: &str = r#"
import { createHash, randomBytes } from "node:crypto";
console.log(randomBytes(8).length);
console.log(createHash("sha256").update("abc").digest("hex"));
"#;

const COMPUTED_MEMBER: &str = r#"
import * as crypto from "node:crypto";
const name = process.argv.length > 100 ? "createHmac" : "createHash";
const make = (crypto as any)[name];
console.log(make("sha256").update("abc").digest("hex"));
"#;

const SIGN_BY_NAME: &str = r#"
import { createSign, createVerify, generateKeyPairSync } from "node:crypto";
const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const signer = createSign("SHA256");
signer.update("payload");
const signature = signer.sign(privateKey);
const verifier = createVerify("SHA256");
verifier.update("payload");
console.log(verifier.verify(publicKey, signature));
"#;

const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

#[test]
fn members_called_by_name_link_no_crypto_router() {
    let (folder, out) = compile_and_run(HASH_ONLY);
    assert_eq!(out, format!("8\n{ABC_SHA256}\n"));
    assert!(!defines(&folder, "js_crypto_native_dispatch"));
    assert!(!defines(&folder, "js_webcrypto_native_dispatch"));
}

#[test]
fn a_computed_member_links_the_crypto_router() {
    let (folder, out) = compile_and_run(COMPUTED_MEMBER);
    assert_eq!(out, format!("{ABC_SHA256}\n"));
    assert!(defines(&folder, "js_crypto_native_dispatch"));
}

#[test]
fn a_sign_handle_installs_its_arms_at_birth() {
    let (_, out) = compile_and_run(SIGN_BY_NAME);
    assert_eq!(out, "true\n");
}

#[test]
fn compression_codecs_follow_their_constructor() {
    let (folder, out) =
        compile_and_run("new Response(\"hello\").text().then((t) => console.log(t));\n");
    assert_eq!(out, "hello\n");
    assert!(!defines(&folder, "CompressorReader"));
    let (folder, out) = compile_and_run(
        r#"
async function roundTrip(input: Uint8Array): Promise<string> {
  const packer = new CompressionStream("brotli");
  const unpacker = new DecompressionStream("brotli");
  const writer = packer.writable.getWriter();
  writer.write(input);
  writer.close();
  const reader = packer.readable.pipeThrough(unpacker).getReader();
  let text = "";
  const decoder = new TextDecoder();
  while (true) {
    const chunk = await reader.read();
    if (chunk.done) break;
    text += decoder.decode(chunk.value, { stream: true });
  }
  return text;
}
roundTrip(new TextEncoder().encode("hello hello hello")).then((t) => console.log(t));
"#,
    );
    assert_eq!(out, "hello hello hello\n");
    assert!(defines(&folder, "CompressorReader"));
}
