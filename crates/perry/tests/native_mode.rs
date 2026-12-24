//! Files that start with `"use native"`, compiled to an object of their own.
//! Every program also runs in Node, so the expected output is Node's.

use std::path::Path;
use std::process::{Command, Output};

const HEADER: &str =
    "\"use native\"\nimport { type u8, type u32, type u64, type i64 } from \"@perryts/native\"\n";

fn compile(dir: &Path, files: &[(&str, &str)]) -> Output {
    for (name, source) in files {
        std::fs::write(dir.join(name), source).expect("write a source file");
    }
    Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .env("PERRY_NATIVE_MODE", "1")
        .args(["compile", "main.ts", "-o", "main_bin", "--no-cache"])
        .output()
        .expect("run perry compile")
}

fn run(files: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), files);
    assert!(compiled.status.success(), "{compiled:?}");
    let ran = Command::new(dir.path().join("main_bin"))
        .output()
        .expect("run the program");
    assert!(ran.status.success(), "{ran:?}");
    String::from_utf8_lossy(&ran.stdout).into_owned()
}

fn refusal(files: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), files);
    assert!(!compiled.status.success(), "{files:?} compiled");
    String::from_utf8_lossy(&compiled.stderr).into_owned()
        + &String::from_utf8_lossy(&compiled.stdout)
}

#[test]
fn regular_code_calls_native_functions() {
    let constants = format!(
        "{HEADER}export const PRIME = 0x100000001b3n, SHIFT = 3
        export {{ twice as double }}
        function twice(x: u32): u32 {{ return (x << 1) >>> 0 }}"
    );
    let hash = format!(
        "{HEADER}import {{ PRIME, SHIFT, double as times2 }} from \"./constants.ts\"
        let calls: u32 = 0
        export function hash(n: number, seed: u32): u64 {{
          let h: u64 = 0xcbf29ce484222325n ^ BigInt(seed)
          for (let i = 0; i < n; i++) h = BigInt.asUintN(64, (h ^ BigInt(i & 255)) * PRIME)
          calls++
          return h
        }}
        export function count(): u32 {{ return calls }}
        export function reset(): void {{ calls = 0 }}
        export function shift(x: u32): u32 {{ return (times2(x) << SHIFT) >>> 0 }}
        export function not(x: boolean): boolean {{ return !x }}
        export function same(x: number): number {{ return x }}"
    );
    let output = run(&[
        ("constants.ts", &constants),
        ("hash.ts", &hash),
        (
            "main.ts",
            r#"import { hash, count, reset, shift, not, same } from "./hash.ts"
import * as all from "./hash.ts"
import { SHIFT } from "./constants.ts"
console.log(hash(0, 0), all.hash(1, 0), count(), SHIFT)
reset()
console.log(count(), [1, 2].map(x => shift(x)), not(true), Object.is(same(-0), -0), same(NaN))
"#,
        ),
    ]);
    assert_eq!(
        output,
        "14695981039346656037n 12638153115695167455n 2 3\n0 [ 16, 32 ] false true NaN\n"
    );
}

#[test]
fn an_argument_of_another_type_throws() {
    let native = format!(
        "{HEADER}export function big(x: u64): u64 {{ return x }}
        export function signed(x: i64): i64 {{ return x }}
        export function byte(x: u8): u8 {{ return x }}"
    );
    let output = run(&[
        ("native.ts", &native),
        (
            "main.ts",
            r#"import { big, signed, byte } from "./native.ts"
const any = (x: unknown) => x as never
console.log(big(0n), big(2n ** 63n), big(2n ** 64n - 1n), signed(-(2n ** 63n)), signed(2n ** 63n - 1n), byte(255))
const calls = [() => big(any(1)), () => big(-1n), () => big(2n ** 64n), () => signed(2n ** 63n),
  () => signed(-(2n ** 63n) - 1n), () => byte(256), () => byte(0.5), () => byte(any("1"))]
for (const call of calls) {
  try { console.log("gave", call()) } catch (e) { console.log((e as Error).name) }
}
"#,
        ),
    ]);
    let values = "0n 9223372036854775808n 18446744073709551615n -9223372036854775808n 9223372036854775807n 255\n";
    assert_eq!(output, format!("{values}{}", "TypeError\n".repeat(8)));
}

#[test]
fn zero_divided_by_zero_stays_nan() {
    let native = format!(
        "{HEADER}export function constant(n: u32): number {{ return 0 / n * 5 }}
        function ratio(a: number, b: number): number {{ return a / b }}
        export function inlined(n: u32): number {{ return ratio(0, n) / 4 }}
        export function first(n: u32): number {{
          let last = 1
          for (let i = 0; i < 1; i++) last = i / n * 0
          return last
        }}
        export function any(a: number, b: number): number {{ return a / b * 5 }}"
    );
    let output = run(&[
        ("native.ts", &native),
        (
            "main.ts",
            r#"import { constant, inlined, first, any } from "./native.ts"
console.log(constant(0), inlined(0), first(0), any(0, 0), constant(3), inlined(3), first(3))
console.log(any(-0, 2), any(0, -2), any(6, 2), any(1, 0), any(-1, 0), any(NaN, 1))
"#,
        ),
    ]);
    assert_eq!(
        output,
        "NaN NaN NaN NaN 0 0 0\n-0 -0 15 Infinity -Infinity NaN\n"
    );
}

#[test]
fn native_code_does_not_call_regular_code() {
    let native = format!(
        "{HEADER}import {{ plus }} from \"./regular.ts\"\nexport function f(x: number): number {{\n  return plus(x)\n}}\n"
    );
    let message = refusal(&[
        (
            "regular.ts",
            "export function plus(x: number): number { return x + 1 }",
        ),
        ("native.ts", &native),
        (
            "main.ts",
            "import { f } from \"./native.ts\"\nconsole.log(f(1))",
        ),
    ]);
    assert!(
        message.contains("`plus` is not a function of a native file"),
        "{message}"
    );
    assert!(message.contains("native.ts:5"), "{message}");
}
