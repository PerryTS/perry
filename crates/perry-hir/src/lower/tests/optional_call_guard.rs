//! The guard of `recv.m?.(args)`: ECMA-262 13.3.9.1 tests the member read, for
//! every receiver, and evaluates a computed key once.

use super::*;

fn lower(source: &str) -> String {
    let module = perry_parser::parse_typescript(source, "optcall.ts").expect("source parses");
    let hir = super::lower_module(&module, "optcall", "optcall.ts").expect("source lowers");
    format!("{:?}", hir.functions)
}

/// The receiver's type is no part of the guard: a string without the member
/// short-circuits like a number or an object.
#[test]
fn an_optional_call_guard_does_not_ask_for_the_receiver_type() {
    for call in [
        "s.nope?.(1)",
        "s?.nope?.(1)",
        "s.a?.b?.nope?.(1)",
        "s[k]?.(1)",
        "s.nope?.(...k)",
        "\"abc\".nope?.(1)",
    ] {
        let hir = lower(&format!("function f(s: any, k: any) {{ return {call}; }}"));
        assert!(hir.contains("LooseEq"), "{call}: {hir}");
        assert!(!hir.contains("TypeOf"), "{call}: {hir}");
    }
}

/// `o[k++]?.()` names the member twice (guard and call); the key is bound once,
/// and a `?.` before the key guards the key too.
#[test]
fn an_optional_call_evaluates_its_computed_key_once() {
    for call in ["o[k++]?.(1)", "o?.[k++]?.(1)", "o?.a?.[k++]?.(...o)"] {
        let hir = lower(&format!("function f(o: any, k: any) {{ return {call}; }}"));
        assert_eq!(hir.matches("Update").count(), 1, "{call}: {hir}");
        if call.starts_with("o?.") {
            assert!(
                hir.find("LooseEq").unwrap() < hir.find("Update").unwrap(),
                "a nullish receiver skips the key: {call}: {hir}"
            );
        }
    }
}

/// A spread after two `?.` links stays a spread: the array is not passed as
/// one argument.
#[test]
fn a_nested_chain_call_keeps_its_spread() {
    for call in ["o?.a?.m(...k)", "o?.a?.m?.(1, ...k)", "o?.a?.[k]?.(...k)"] {
        let hir = lower(&format!("function f(o: any, k: any) {{ return {call}; }}"));
        assert!(hir.contains("CallSpread"), "{call}: {hir}");
    }
}
