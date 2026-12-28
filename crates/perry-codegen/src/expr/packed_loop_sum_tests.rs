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
            for line in ir.lines() {
                let Some((dst, op)) = line.trim().split_once(" = ") else {
                    continue;
                };
                if op.starts_with("fadd ") || op.starts_with("fsub ") {
                    sums += 1;
                    let tested = format!("bitcast double {dst} to i64");
                    assert!(
                        !ir.lines().any(|l| l.ends_with(&tested)),
                        "{bound}, {sum}:\n{ir}"
                    );
                }
            }
            assert!(sums > 0, "{bound}, {sum}:\n{ir}");
        }
    }
}
