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
use std::path::Path;
use std::process::Command;

const MAIN: &str = include_str!("fixtures/native_library_call_flows/main.ts");
const MAIN_EXPECTED: &str = include_str!("fixtures/native_library_call_flows/main.expected");
const EXACT: &str = include_str!("fixtures/native_library_call_flows/exact.ts");
const EXACT_EXPECTED: &str = include_str!("fixtures/native_library_call_flows/exact.expected");

/// The compiler's output for `main.ts` of `root` when it refuses it.
fn compile_fails(root: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(root)
        .env(
            "PERRY_WORKSPACE_ROOT",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        )
        .env("PERRY_ALLOW_PERRY_FEATURES", "1")
        .args(["compile", "main.ts", "--no-cache", "-o"])
        .arg(root.join("refused"))
        .output()
        .expect("compile");
    assert!(!output.status.success(), "the compile is refused");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn check(main: &str, expected: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(root.join("main.ts"), main).unwrap();
    let (code, out) = compile_run(root, &[], &[], "on");
    assert_eq!(code, Some(0), "facts on: {out}");
    assert_eq!(out, expected, "facts on print what facts off print");
    let (code, out) = compile_run(root, &[], &[("PERRY_VERIFY_FACTS", "1")], "vf");
    assert_eq!(code, Some(0), "verify-facts finds no false fact: {out}");
    assert_eq!(out, expected);
}

#[test]
fn jsvalue_params_and_return_cross_in_float_registers() {
    check(
        include_str!("fixtures/native_library_call_flows/jsvalue_abi.ts"),
        include_str!("fixtures/native_library_call_flows/jsvalue_abi.expected"),
    );
}

/// The library may decode a value with a `perry-ffi` that does not know a
/// growing string, so no module of the program makes one.
#[test]
fn a_program_with_a_native_library_makes_no_growing_string() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(
        root.join("text.ts"),
        r#"
const o = { s: "" };
export function grow() { for (let i = 0; i < 200; i++) o.s += "piece"; return o.s; }
"#,
    )
    .unwrap();
    std::fs::write(
        root.join("main.ts"),
        r#"
import { word } from "natfix";
import { grow } from "./text";
console.log(word(grow).toString(16), word(() => grow() + "!").toString(16));
const text = grow();
console.log(text.length, text === "piece".repeat(600));
"#,
    )
    .unwrap();
    // `STRING_TAG >> 47`, with the bit that marks a growing word clear.
    let (code, out) = compile_run(root, &[], &[], "grow");
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(out, "fffe fffe\n3000 true\n");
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
        &[],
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
        &[],
        &[
            ("PERRY_VERIFY_FACTS", "1"),
            ("PERRY_FACTS_SABOTAGE", "nativeabi"),
        ],
        "bad",
    );
    assert_eq!(rc, Some(86));
}

/// R-EXT-RESULT / R-EXT-CALLEE on a library that declares the premise.
const BORN: &str = include_str!("fixtures/native_library_call_flows/born.ts");

#[test]
fn native_born_values_reach_no_program_object() {
    check(
        BORN,
        include_str!("fixtures/native_library_call_flows/born.expected"),
    );
}

/// A test of a field of a native-born value: present and truthy, absent,
/// and set to a falsy value by native code.
const TRUTHY: &str = include_str!("fixtures/native_library_call_flows/truthy.ts");

#[test]
fn a_field_test_on_a_native_born_value_takes_both_branches() {
    check(
        TRUTHY,
        include_str!("fixtures/native_library_call_flows/truthy.expected"),
    );
}

#[test]
fn nbtruthy_a_native_value_claimed_to_fail_its_field_test_stops() {
    if let Some(rc) = sabotage(TRUTHY, "nbtruthy") {
        assert_eq!(rc, 86);
    }
}

fn born_sabotage(kind: &str) -> Option<i32> {
    sabotage(BORN, kind)
}

fn sabotage(main: &str, kind: &str) -> Option<i32> {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    package(root)?;
    std::fs::write(root.join("main.ts"), main).unwrap();
    compile_run(
        root,
        &[],
        &[("PERRY_VERIFY_FACTS", "1"), ("PERRY_FACTS_SABOTAGE", kind)],
        "sab",
    )
    .0
}

#[test]
fn extresult_wrong_result_kind_stops_at_the_boundary() {
    if let Some(rc) = born_sabotage("extresult") {
        assert_eq!(rc, 86);
    }
}

/// ABI 0.6 `bytes` and `number?` hand nothing: plain == VF, TypeErrors at
/// the boundary, `undefined` and an omitted argument for `number?`.
#[test]
fn bytes_and_optional_number_hand_nothing() {
    check(
        include_str!("fixtures/native_library_call_flows/paykind.ts"),
        include_str!("fixtures/native_library_call_flows/paykind.expected"),
    );
}

/// `natx` declaring another `abiVersion`: what the compile says. `None`
/// when the fixture packages could not be built here.
fn natx_declaring(abi: &str) -> Option<String> {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    package(root)?;
    let manifest = root.join("node_modules/natx/package.json");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let declared = text.replace(
        r#""abiVersion": "0.6","#,
        &format!(r#""abiVersion": "{abi}","#),
    );
    assert_ne!(text, declared);
    std::fs::write(&manifest, declared).unwrap();
    std::fs::write(
        root.join("main.ts"),
        "import { sum } from \"natx\";\nconsole.log(sum(new Uint8Array([1, 2])));\n",
    )
    .unwrap();
    Some(compile_fails(root))
}

/// `bytes` and `number?` are ABI 0.6 kinds: a package declaring ABI 0.5 may
/// not use them.
#[test]
fn an_abi_0_6_kind_in_a_0_5_package_is_a_compile_error() {
    if let Some(out) = natx_declaring("0.5") {
        assert!(
            out.contains("native library `natx` function `js_natx_sum` uses `bytes`")
                && out.contains("declares ABI 0.5"),
            "{out}"
        );
    }
}

/// A package declaring an ABI newer than this build implements is refused.
#[test]
fn a_package_declaring_a_newer_abi_is_a_compile_error() {
    if let Some(out) = natx_declaring("0.7") {
        assert!(
            out.contains("native library `natx` declares native ABI \"0.7\"")
                && out.contains("implements native ABI 0.6"),
            "{out}"
        );
    }
}

/// Negative control: a `jsvalue` claimed a read-only span stops at the
/// verifier's boundary check.
#[test]
fn paykind_raw_slot_claimed_bytes_stops_at_the_boundary() {
    if let Some(rc) = born_sabotage("paykind") {
        assert_eq!(rc, 86);
    }
}

/// `natfix` writes a buffer and sets a property by name: its declaration of
/// the premise is refused at the link, naming an entry.
#[test]
fn a_false_program_access_declaration_is_a_compile_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    let manifest = root.join("node_modules/natfix/package.json");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let declared = text.replace(
        r#""abiVersion": "0.5","#,
        r#""abiVersion": "0.5", "programAccess": "handed","#,
    );
    assert_ne!(text, declared);
    std::fs::write(&manifest, declared).unwrap();
    std::fs::write(
        root.join("main.ts"),
        "import { num } from \"natfix\";\nconsole.log(num());\n",
    )
    .unwrap();
    let out = compile_fails(root);
    // The first refused entry in name order.
    assert!(
        out.contains("programAccess") && out.contains("imports the runtime entry `js_buffer_set`"),
        "{out}"
    );
}

/// The check follows references: `natind`'s manifest function calls a
/// function of a second object, which reads a property by name. Both are
/// entry points of the archive (global definitions).
#[test]
fn a_lookup_reached_through_another_object_is_a_compile_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(
        root.join("main.ts"),
        "import { get } from \"natind\";\nconsole.log(get({ a: 1 }));\n",
    )
    .unwrap();
    let out = compile_fails(root);
    assert!(
        out.contains("programAccess") && out.contains("`js_object_get_field_by_name`"),
        "{out}"
    );
    assert!(
        out.contains("(reached from `js_natind_get`)")
            || out.contains("(reached from `natind_helper`)"),
        "{out}"
    );
}

/// `natdead` names a lookup entry only from a unit no entry point reaches:
/// the declaration holds.
#[test]
fn a_lookup_in_an_unreached_unit_is_not_reached() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(
        root.join("main.ts"),
        "import { same } from \"natdead\";\nconsole.log(same(7));\n",
    )
    .unwrap();
    let (code, out) = compile_run(root, &[], &[("PERRY_VERIFY_FACTS", "1")], "dead");
    assert_eq!((code, out.as_str()), (Some(0), "7\n"));
}

/// VFPROM1: ABI 0.6 `promise<T>` payloads. Plain == VF; a rejection is not
/// checked (the ABI declares no rejection kind).
#[test]
fn promise_payloads_settle_with_the_declared_kind() {
    check(
        include_str!("fixtures/native_library_call_flows/promise.ts"),
        include_str!("fixtures/native_library_call_flows/promise.expected"),
    );
}

/// A library whose `promise<T>` is fulfilled with another kind stops at the
/// settlement under verify-facts, naming the predicate and the declared kind.
fn lying_promise(main: &str, declared: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(root.join("main.ts"), main).unwrap();
    let (rc, out) = compile_run(root, &[], &[("PERRY_VERIFY_FACTS", "1")], "lie");
    assert_eq!(rc, Some(86), "{out}");
    assert!(!out.contains("never"), "no reaction ran: {out}");
    let run = std::process::Command::new(root.join("lie"))
        .env("PERRY_VERIFY_FACTS", "1")
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&run.stderr);
    assert!(
        err.contains("native promise payload") && err.contains(declared),
        "{err}"
    );
}

#[test]
fn a_promise_string_fulfilled_with_a_number_stops() {
    lying_promise(
        "import { plie } from \"natx\";\nplie(2).then((s: string) => console.log(\"never\", s));\nconsole.log(\"sync\");\n",
        "promise<string>",
    );
}

#[test]
fn a_promise_json_fulfilled_with_an_error_stops() {
    lying_promise(
        "import { pjlie } from \"natx\";\nasync function f() { const v = await pjlie(1); console.log(\"never\", v); }\nf();\n",
        "promise<json>",
    );
}

/// R-EXT-BYTES: a `bytes` result is a fresh plain Uint8Array; another value
/// is a TypeError at the boundary.
const BYTES_RESULT: &str = include_str!("fixtures/native_library_call_flows/bytesret.ts");

#[test]
fn a_bytes_result_is_a_fresh_uint8array() {
    check(
        BYTES_RESULT,
        include_str!("fixtures/native_library_call_flows/bytesret.expected"),
    );
}

/// Negative control: a `jsvalue` result claimed `bytes` stops at the
/// verifier's boundary check.
#[test]
fn extbytes_a_raw_result_claimed_bytes_stops_at_the_boundary() {
    if let Some(rc) = born_sabotage("extbytes") {
        assert_eq!(rc, 86);
    }
}

#[test]
fn a_declared_rejection_is_an_error() {
    check(
        include_str!("fixtures/native_library_call_flows/rejects.ts"),
        include_str!("fixtures/native_library_call_flows/rejects.expected"),
    );
}

#[test]
fn a_declared_error_rejection_with_a_number_stops() {
    lying_promise(
        "import { prelie } from \"natx\";\nprelie(2).catch((e: any) => console.log(\"never\", e));\nconsole.log(\"sync\");\n",
        // the stderr line is JSON: the quotes of the declared kind are escaped
        "rejects \\\"error\\\"",
    );
}

/// `rejects: "error"` is checked in every build: a reason the manifest does
/// not declare reaches the program as a TypeError naming the function.
#[test]
fn an_undeclared_rejection_is_a_type_error_in_a_normal_build() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(
        root.join("main.ts"),
        include_str!("fixtures/native_library_call_flows/rejectslie.ts"),
    )
    .unwrap();
    for facts in ["production", "off"] {
        let (code, out) = compile_run(root, &["--facts", facts], &[], "lie");
        assert_eq!(code, Some(0), "facts {facts}: {out}");
        assert_eq!(
            out,
            include_str!("fixtures/native_library_call_flows/rejectslie.expected"),
            "facts {facts}"
        );
    }
}
