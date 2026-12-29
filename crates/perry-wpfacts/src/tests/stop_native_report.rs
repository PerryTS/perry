//! STOP report lines (PERRY_FACTS_STOP_ON_TOP only): when a native hands a
//! value to unknown code (`escape_at` inside a native call), the S block
//! names the native call and its callee (`native:`) and the value handed
//! with the escape reason (`hands:`); a copy edge with no program position
//! names its source and the solver line that made it (`nopos:`).
use super::*;

fn first_block(src: &str) -> String {
    blocks(src).swap_remove(0)
}

fn blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let v = crate::topstop::take_captured();
    assert!(!v.is_empty(), "no STOP block");
    v
}

/// B.2.2.2 `__defineGetter__` called (through `Function.prototype.call`, a
/// native frame) on a builtin prototype: the native hands the getter, which
/// any lookup that reaches the prototype may run, to unknown code.
const NATIVE_HANDS: &str = "function k(h: any): void { Object.prototype.__defineGetter__.call(h, \"map\", function () { return 1; }); }\nk(Array.prototype);\n";

#[test]
fn stop_report_names_the_native_and_the_handed_value() {
    let b = first_block(NATIVE_HANDS);
    assert!(b.contains("a native hands a value to unknown code"), "{b}");
    assert!(
        b.lines().any(|l| l.starts_with("  native:  call #")
            && l.ends_with(" of builtin-fn:Object.prototype.__defineGetter__")),
        "no native line:\n{b}"
    );
    assert!(
        b.lines()
            .any(|l| l.starts_with("  hands:   fn:t.ts:closure1 (accessor under a computed key")),
        "no hands line:\n{b}"
    );
}

/// A native called through a parameter: the binding of a parameter
/// (`run_unsummarized`'s `param-bind` edge) stands at the function's
/// declaration, so the edge into the handed value's node has a program
/// position. The call's unknown result is a block of its own, which one
/// order of the solve makes first.
#[test]
fn stop_report_parameter_binding_has_a_position() {
    let all = blocks(
        "function k(h: any, y: any): void { Function.prototype.call.call(y, h, \"map\"); }\nk(Array.prototype, structuredClone);\n",
    );
    // One order (lifo) stops at the unknown result alone.
    let hands = (all.iter()).find(|b| b.contains("a native hands a value to unknown code"));
    if let Some(b) = hands {
        assert!(b.contains("  fed by:  "), "no fed-by line:\n{b}");
    }
    let b = hands.unwrap_or(&all[0]);
    assert!(
        !b.contains("(no program position recorded)"),
        "edge without a position:\n{b}"
    );
    assert!(!b.contains("  nopos:   "), "edge without a position:\n{b}");
}
