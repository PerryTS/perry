//! A copied wrapper must bind the same manifest symbol as the original.
#![cfg(any(target_os = "linux", target_os = "macos"))]

#[path = "fixtures/native_library_call_flows/mod.rs"]
mod natfix;

fn check(lib: &str, main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    if natfix::package(root).is_none() {
        return;
    }
    std::fs::write(root.join("lib.ts"), lib).unwrap();
    std::fs::write(
        root.join("barrel.ts"),
        r#"export { wrap as through } from "./lib.ts";"#,
    )
    .unwrap();
    std::fs::write(root.join("main.ts"), main).unwrap();
    for (mode, args, env) in [
        ("off", &["--facts", "off"][..], &[][..]),
        ("on", &[][..], &[][..]),
        ("verify", &[][..], &[("PERRY_VERIFY_FACTS", "1")][..]),
    ] {
        let (code, out) = natfix::compile_run(root, args, env, mode);
        assert_eq!(code, Some(0), "{mode}: {out}");
        assert_eq!(out, expected, "{mode}");
    }
}

const WRAPPER: &str = r#"
import { echo } from "natfix";
export function wrap(s: any): number { return echo(s); }
"#;

#[test]
fn importing_a_wrapper_without_calling_it() {
    check(
        WRAPPER,
        r#"import { wrap } from "./lib.ts"; console.log("built", typeof wrap);"#,
        "built function\n",
    );
}

#[test]
fn reexported_wrapper() {
    check(
        WRAPPER,
        r#"import { through } from "./barrel.ts"; console.log(through(17));"#,
        "17\n",
    );
}

#[test]
fn multiple_symbols_and_callback() {
    check(
        r#"
import { call as invoke, echo, js_natfix_num, later, js_natfix_firen } from "natfix";
export function wrap(f: (x: number) => number): number {
    return echo(invoke(f, js_natfix_num()));
}
export function keep(f: (x: number) => number): void { later(f); }
export function run(v: number): number { return js_natfix_firen(v); }
"#,
        r#"
import { wrap, keep, run } from "./lib.ts";
let seen = 0;
console.log(wrap((x: number) => { seen = x; return x + 1; }));
console.log(seen);
keep((x: number) => { seen = x; return 7; });
console.log(run(9));
console.log(seen);
"#,
        "4294967297\n4294967296\n7\n9\n",
    );
}

#[test]
fn default_namespace_and_static_method() {
    check(
        r#"
import { echo } from "natfix";
export default function identity(v: any): number { return echo(v); }
export function wrap(v: any): number { return echo(v); }
export class Views {
    static get(v: any): number { return echo(v); }
}
"#,
        r#"
import identity, * as lib from "./lib.ts";
import { Views } from "./lib.ts";
console.log(identity(1), lib.wrap(2), Views.get(3));
"#,
        "1 2 3\n",
    );
}
