//! What a native-library function hands back, and what it does with what it
//! is handed, reaches the program (NATRET1). The package's entry declares its
//! functions as body-less `export declare function` (as @perryts/webgpu
//! does); an import of one is foreign code for the whole-program facts: its
//! result is unknown, the callbacks it is handed run, now or later, and what
//! it is handed may be written. Each program runs with the facts on and under
//! `PERRY_VERIFY_FACTS=1` (a false fact exits 86) and prints what it prints
//! with the facts off.
#![cfg(any(target_os = "linux", target_os = "macos"))]

#[path = "fixtures/native_library_call_flows/mod.rs"]
mod natfix;
use natfix::{compile_run, package};

const MAIN: &str = include_str!("fixtures/native_library_call_flows/main.ts");
const MAIN_EXPECTED: &str = include_str!("fixtures/native_library_call_flows/main.expected");
const EXACT: &str = include_str!("fixtures/native_library_call_flows/exact.ts");
const EXACT_EXPECTED: &str = include_str!("fixtures/native_library_call_flows/exact.expected");

fn check(main: &str, expected: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(root.join("main.ts"), main).unwrap();
    let (code, out) = compile_run(root, &[], "on");
    assert_eq!(code, Some(0), "facts on: {out}");
    assert_eq!(out, expected, "facts on print what facts off print");
    let (code, out) = compile_run(root, &[("PERRY_VERIFY_FACTS", "1")], "vf");
    assert_eq!(code, Some(0), "verify-facts finds no false fact: {out}");
    assert_eq!(out, expected);
}

#[test]
fn native_library_call_flows_reach_the_program() {
    check(MAIN, MAIN_EXPECTED);
}

#[test]
fn all_primitive_symbol_import_runs_kept_callbacks() {
    check(EXACT, EXACT_EXPECTED);
}

#[test]
fn nativeabi_wrong_primitive_result_stops_at_the_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(
        root.join("main.ts"),
        r#"
import {num as read} from "natfix";
console.log(read());
"#,
    )
    .unwrap();
    let (rc, _) = compile_run(
        root,
        &[
            ("PERRY_VERIFY_FACTS", "1"),
            ("PERRY_FACTS_SABOTAGE", "nativeabi"),
        ],
        "bad",
    );
    assert_eq!(rc, Some(86));
}

#[test]
fn nativeabi_json_hooks_and_promise() {
    check(
        r#"
import {readJson as encode, done} from "natfix";
const item = { get n() { console.log("getter"); return 17; } };
const outer = { toJSON() { console.log("toJSON"); return item; } };
console.log(encode(outer));
done(23).then((n:number) => console.log(n));
"#,
        "toJSON\ngetter\n{\"n\":17}\n23\n",
    );
}

#[test]
fn nativeabi_wrong_result_stops_at_the_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(
        root.join("main.ts"),
        r#"
import {readJson as encode} from "natfix";
console.log(encode({ n: 17 }));
"#,
    )
    .unwrap();
    let (rc, _) = compile_run(
        root,
        &[
            ("PERRY_VERIFY_FACTS", "1"),
            ("PERRY_FACTS_SABOTAGE", "nativeabi"),
        ],
        "bad",
    );
    assert_eq!(rc, Some(86));
}
