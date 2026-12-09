//! #15932 review: `new Error(m, { … })` takes the compile-time `cause`
//! shortcut (`Expr::ErrorNewWithCause`) only for the cause-only literal.
//! Any other literal is read at run time like a variable options object,
//! so `new Error("m", { cause: 1, ...{ cause: 2 } }).cause` is 2, as in Node.

#![cfg(test)]

use super::*;

fn lowered(source: &str) -> String {
    let parsed =
        perry_parser::parse_typescript(source, "error-cause.ts").expect("source should parse");
    let module =
        lower_module(&parsed, "error-cause", "error-cause.ts").expect("source should lower");
    format!("{:?}", module.init)
}

#[test]
fn only_the_cause_only_literal_takes_the_compile_time_cause() {
    for source in [
        "const e = new Error(\"m\", { cause: 1 });",
        "const cause = 1; const e = new Error(\"m\", { cause });",
        "const e = new Error(\"m\", ({ \"cause\": 1 }));",
    ] {
        let hir = lowered(source);
        assert!(hir.contains("ErrorNewWithCause"), "{source}: {hir}");
    }
    for source in [
        "const e = new Error(\"m\", { cause: 1, ...{ cause: 2 } });",
        "const o = { cause: 2 }; const e = new Error(\"m\", { ...o, cause: 1 });",
        "const e = new Error(\"m\", { cause: 1, other: 2 });",
        "const e = new Error(\"m\", { other: 2, cause: 1 });",
    ] {
        let hir = lowered(source);
        assert!(!hir.contains("ErrorNewWithCause"), "{source}: {hir}");
        assert!(hir.contains("ErrorNewWithOptions"), "{source}: {hir}");
    }
}
