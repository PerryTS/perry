//! A sum over array elements inside the guarded fast copy of a loop.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::{CompileOptions, compile_module};

/// The code of `src`, whose element reads the facts prove a Number, or
/// `undefined` where the index is past the end.
fn ir(src: &str) -> String {
    let src = src.to_string();
    let module = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "sum.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "sum", "sum.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let mut elision = ElisionFacts::default();
    let text = format!("{module:?}");
    for part in text.split("element_offset: ").skip(1) {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        elision
            .number_element_reads
            .insert(digits.parse().expect("offset"), true);
    }
    assert!(!elision.number_element_reads.is_empty(), "{text}");
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, opts).expect("compiles")).expect("UTF-8")
}

/// The block of the first `fadd` after the range guard admitted the loop.
fn fast_sum_block(ir: &str) -> String {
    let guarded = ir
        .find("call i32 @js_typed_feedback_packed_f64_range_loop_guard")
        .unwrap_or_else(|| panic!("the loop has a guarded copy:\n{ir}"));
    let add = guarded + ir[guarded..].find(" fadd ").expect("the copy adds");
    let end = add + ir[add..].find("\n\n").unwrap_or(ir.len() - add);
    ir[add..end].to_string()
}

/// The guard proved the elements numbers and a hole leaves the copy, so the
/// sum is a plain double. A test of it would sit in the chain from one
/// addition to the next.
#[test]
fn a_sum_in_the_guarded_copy_is_not_tested_for_undefined() {
    for sum in ["s += a[i]", "s = s + a[i]", "s = a[i] + s", "s -= a[i]"] {
        let ir = ir(&format!(
            "export function sum(a: number[]) {{\n  let s = 0;\n  \
             for (let i = 0; i < 1000; i++) {sum};\n  return s;\n}}\n"
        ));
        let block = if sum.contains('-') {
            fast_sum_block(&ir.replace(" fsub ", " fadd "))
        } else {
            fast_sum_block(&ir)
        };
        assert!(
            !block.contains("0x7FF8000000000000") && !block.contains("9221120237041090560"),
            "{sum}:\n{block}"
        );
    }
}

/// In every copy of the loop the element is tested, never the sum: the next
/// addition would wait for that test.
#[test]
fn no_copy_of_the_loop_tests_the_running_sum() {
    for bound in ["n", "1000", "a.length"] {
        for sum in ["s += a[i]", "s = a[i] + s", "s -= a[i]", "s += a[i] * a[i]"] {
            let ir = ir(&format!(
                "export function sum(a: number[], n: number) {{\n  let s = 0;\n  \
                 for (let i = 0; i < {bound}; i++) {sum};\n  return s;\n}}\n"
            ));
            let mut sums = 0;
            // A register names a value within its own function only.
            for function in ir.split("\ndefine ").skip(1) {
                for line in function.lines() {
                    let Some((dst, op)) = line.trim().split_once(" = ") else {
                        continue;
                    };
                    if op.starts_with("fadd ") || op.starts_with("fsub ") {
                        sums += 1;
                        let tested = format!("bitcast double {dst} to i64");
                        assert!(
                            !function.lines().any(|l| l.ends_with(&tested)),
                            "{bound}, {sum}:\n{function}"
                        );
                    }
                }
            }
            assert!(sums > 0, "{bound}, {sum}:\n{ir}");
        }
    }
}

/// `(s + a[i]) | 0` in the guarded copy: an int32 element adds as an integer,
/// and only any other element takes the double sum and its ToInt32.
#[test]
fn an_int32_sum_in_the_guarded_copy_adds_integers() {
    for (sum, op) in [
        ("(s + a[i]) | 0", "add i32"),
        ("(a[i] + s) | 0", "add i32"),
        ("(s - a[i]) | 0", "sub i32"),
    ] {
        let ir = ir(&format!(
            "export function sum(a: number[]) {{\n  let s = 0;\n  \
             for (let i = 0; i < 1000; i++) s = {sum};\n  return s;\n}}\n"
        ));
        let guarded = ir
            .find("call i32 @js_typed_feedback_packed_f64_range_loop_guard")
            .unwrap_or_else(|| panic!("the loop has a guarded copy:\n{ir}"));
        let start = guarded
            + ir[guarded..]
                .find("\nintsum.int32.")
                .unwrap_or_else(|| panic!("{sum} has an integer arm:\n{}", &ir[guarded..]));
        let end = start + ir[start..].find("  br ").expect("the arm ends");
        let arm = &ir[start..end];
        assert!(arm.contains(op) && !arm.contains("double"), "{sum}:\n{arm}");
        // The other arm stays out of the chain: LLVM may not select between
        // the two.
        let start = guarded
            + ir[guarded..]
                .find("\nintsum.double.")
                .expect("a double arm");
        let end = start + ir[start..].find("  br ").expect("the arm ends");
        let arm = &ir[start..end];
        assert!(arm.contains("asm sideeffect"), "{sum}:\n{arm}");
    }
}

/// A bit operator on an element the guard proved a Number needs neither a test
/// of it nor the dynamic operator, which keeps the running value an integer.
#[test]
fn a_bit_operator_in_the_guarded_copy_calls_nothing() {
    for (step, op) in [
        ("s ^= a[i]", "xor i32"),
        ("s = s & a[i]", "and i32"),
        ("s = a[i] | s", "or i32"),
    ] {
        let ir = ir(&format!(
            "export function sum(a: number[]) {{\n  let s = 0;\n  \
             for (let i = 0; i < 1000; i++) {step};\n  return s;\n}}\n"
        ));
        let guarded = ir
            .find("call i32 @js_typed_feedback_packed_f64_range_loop_guard")
            .unwrap_or_else(|| panic!("the loop has a guarded copy:\n{ir}"));
        let start = guarded
            + ir[guarded..]
                .find("\nfor.packed_f64_range_fast.body.")
                .expect("the copy has a body");
        let end = start
            + ir[start..]
                .find("\nfor.packed_f64_range_slow.cond.")
                .expect("the other copy follows");
        let copy = &ir[start..end];
        assert!(copy.contains(op), "{step}:\n{copy}");
        assert!(!copy.contains("js_dynamic_bit"), "{step}:\n{copy}");
    }
}

/// Without a guarded copy, too, and with one read of the element.
#[test]
fn an_int32_sum_adds_integers_whatever_the_bound() {
    for bound in ["n", "a.length"] {
        for sum in ["(s + a[i]) | 0", "(a[i] + s) | 0", "(s - a[i]) | 0"] {
            let ir = ir(&format!(
                "export function sum(a: number[], n: number) {{\n  let s = 0;\n  \
                 for (let i = 0; i < {bound}; i++) s = {sum};\n  return s;\n}}\n"
            ));
            let start = ir
                .find("\nintsum.double.")
                .unwrap_or_else(|| panic!("{bound}, {sum}:\n{ir}"));
            let end = start + ir[start + 1..].find("\n\n").expect("the arm ends");
            let arm = &ir[start..end];
            assert!(!arm.contains("load double"), "{bound}, {sum}:\n{arm}");
        }
    }
}
