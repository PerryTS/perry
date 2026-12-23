//! R-UPDATE-NUM: the value of `x++` / `x--` / `++x` / `--x` is a Number where
//! a read of `x` is one, on either side of the write, and nowhere else.
use crate::compile_module;

fn body(source: &str) -> String {
    let mut cache = perry_diagnostics::SourceCache::new();
    let parsed =
        perry_parser::parse_typescript_with_cache(source, "update.ts", &mut cache).unwrap();
    let m = perry_hir::lower_module(&parsed.module, "update", "update.ts").unwrap();
    let ir = String::from_utf8(compile_module(&m, super::ir_opts()).unwrap()).unwrap();
    let start = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains("__run("))
        .unwrap();
    ir[ir.find(start).unwrap()..]
        .split("\n}")
        .next()
        .unwrap()
        .to_string()
}

/// The comparison of a value that is no proven Number: its cold arm calls the
/// relational helper.
fn tag_tested_compare(ir: &str) -> bool {
    ir.contains("@js_rel_")
}

/// `x` is a Number at every write (`Math.sqrt`, the update) and in no integer
/// set, so only the Number proof can answer.
#[test]
fn a_compare_of_a_number_local_update_is_one_fcmp() {
    for test in ["x-- > 0", "x++ < 9", "--x > 0", "++x <= 9", "x-- >= 1"] {
        let ir = body(&format!(
            "function run(k: number) {{ let x = Math.sqrt(k); let n = 0; while ({test}) n++; return n; }}"
        ));
        assert!(ir.contains("fcmp o"), "{test}: {ir}");
        assert!(!tag_tested_compare(&ir), "{test}: {ir}");
        assert!(!ir.contains("@js_to_numeric("), "{test}: {ir}");
    }
}

#[test]
fn arithmetic_and_bitwise_over_a_number_update_are_inline() {
    for (e, helper) in [
        ("x-- * 2", "@js_dynamic_mul("),
        ("x-- + 1", "@js_dynamic_string_or_number_add("),
        ("++x & 7", "@js_dynamic_bitand("),
        ("x-- | 0", "@js_dynamic_bitor("),
    ] {
        let ir = body(&format!(
            "function run(k: number) {{ let x = Math.sqrt(k); const r = {e}; return r + x; }}"
        ));
        assert!(!ir.contains(helper), "{e}: {ir}");
    }
}

/// A parameter of any kind, a local a string or a BigInt reaches, a local a
/// closure writes: a read is no Number, so neither is the update.
#[test]
fn an_unproven_local_keeps_the_dynamic_update_and_compare() {
    for source in [
        "function run(x: any) { let n = 0; while (x-- > 0) n++; return n; }",
        "function run(k: any) { let x: any = Math.sqrt(4); if (k) x = k; let n = 0; while (x-- > 0) n++; return n; }",
        "function run(k: any) { let x: any = 4; const w = () => { x = k; }; w(); let n = 0; while (x-- > 0) { n++; w(); } return n; }",
    ] {
        let ir = body(source);
        assert!(tag_tested_compare(&ir), "{source}: {ir}");
    }
    for (e, helper) in [
        ("x-- * 2", "@js_dynamic_mul("),
        ("x-- & 7", "@js_dynamic_bitand("),
    ] {
        let ir = body(&format!(
            "function run(k: any) {{ let x = k; return {e}; }}"
        ));
        assert!(ir.contains(helper), "{e}: {ir}");
    }
}
