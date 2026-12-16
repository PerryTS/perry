//! DFPROXY1 (2026-12-16): InstallErrorCause (ECMA-262 20.5.8.1) and
//! ToPropertyDescriptor (6.2.6.5) test each key with HasProperty before
//! they Get it: on a Proxy options / descriptor object that is the `has`
//! trap (10.5.7). The trap body must be reachable.
use super::*;

fn has_trap_inactive(call: &str) -> bool {
    let src = format!(
        "function hasTrap(t: any, k: any): boolean {{ return Reflect.has(t, k); }}\n\
const px: any = new Proxy({{ value: 1, cause: 2 }} as any, {{ has: hasTrap }});\n\
const key = String(process.argv[2]);\n\
console.log({call});\n"
    );
    let m = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&m, "t", "t.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hasTrap")
        .expect("hasTrap")
        .id;
    let pf = facts(&src);
    assert!(pf.body_reach.complete, "{call}");
    pf.body_reach
        .inactive(&("t.ts".to_string(), id, String::new()))
}

#[test]
fn error_cause_and_descriptors_run_the_has_trap() {
    for call in [
        "new TypeError(key, px).cause",
        "Error(key, px)",
        "new AggregateError([], key, px)",
        "Object.defineProperty({}, key, px)",
        "Object.defineProperties({}, { a: px })",
        "Reflect.defineProperty({}, key, px)",
        "Object.create(null, { a: px })",
    ] {
        assert!(!has_trap_inactive(call), "has trap unreachable for {call}");
    }
}

// The control: plain reads of the same keys are [[Get]]s only.
#[test]
fn plain_reads_run_no_has_trap() {
    assert!(has_trap_inactive("[px.cause, px.value, px[key]]"));
}
