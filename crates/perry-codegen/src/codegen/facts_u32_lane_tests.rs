//! R-U32-LANE: a local the facts prove a uint32 and the body writes as one is
//! an `i32` read unsigned (`expr::int64_local`), and `(a + b) >>> 0` over such
//! locals is a wrapping `add i32`, in ordinary code and in an indexed-owner
//! region (`stmt::indexed_owner_loop`). What wrapping would change is refused.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsRep, ProgramFactsView};
use crate::{CompileOptions, compile_module};
use perry_hir::Module;

const U32: (i64, i64) = (0, u32::MAX as i64);
const TO_INT32: [&str; 3] = ["toint32", "fjcvtzs", "fptosi"];

fn lower(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "u32.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "u32", "u32.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

/// The HIR id of the `let` named `name`.
fn let_id(m: &Module, name: &str) -> u32 {
    let text = format!("{m:?}");
    let mut rest = text.as_str();
    while let Some(i) = rest.find("Let { id: ") {
        rest = &rest[i + 10..];
        let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let j = rest.find("name: \"").expect("named let");
        if rest[j + 7..].starts_with(&format!("{name}\"")) {
            return num.parse().expect("id");
        }
    }
    panic!("no let {name}");
}

/// The IR of `src` with each named local `I64` in its interval.
fn ir(src: &str, locals: &[(&str, (i64, i64))]) -> String {
    ir_for(None, src, locals)
}

/// [`ir`] for `target` (`None`: the host).
fn ir_for(target: Option<&str>, src: &str, locals: &[(&str, (i64, i64))]) -> String {
    let m = lower(src);
    let mut elision = ElisionFacts::default();
    for (name, range) in locals {
        let id = let_id(&m, name);
        elision.number_inputs.insert(id);
        elision.local_reps.insert(id, FactsRep::I64);
        elision.int64_ranges.insert(id, *range);
    }
    let opts = CompileOptions {
        target: target.map(str::to_string),
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("compiles")).expect("UTF-8")
}

/// The blocks whose label starts with `prefix`, joined.
fn blocks(ir: &str, prefix: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in ir.lines() {
        if !line.starts_with(' ') && line.ends_with(':') {
            inside = line.starts_with(prefix);
        } else if line == "}" {
            inside = false;
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    assert!(!out.is_empty(), "no block {prefix}:\n{ir}");
    out
}

fn assert_no_fp(code: &str) {
    for op in ["double", "uitofp", "sitofp", "fadd", "fsub", "fmul"]
        .iter()
        .chain(&TO_INT32)
    {
        assert!(!code.contains(op), "{op}:\n{code}");
    }
}

fn sum(op: &str) -> String {
    format!(
        "export function f(u: Uint32Array, n: number): number {{\n\
         let s = 0;\n\
         for (let i = 0; i < n; i++) s = (s {op} u[i & 0xfffff]) >>> 0;\n\
         return s;\n}}\n"
    )
}

#[test]
fn an_unsigned_sum_has_no_fp_in_its_loop() {
    for (op, inst) in [("+", "add i32"), ("-", "sub i32")] {
        let ir = ir(&sum(op), &[("s", U32)]);
        let fast = blocks(&ir, "indexed.owner.fast");
        assert!(fast.contains(inst), "{fast}");
        assert_no_fp(&fast);
    }
}

#[test]
fn a_sum_entered_with_an_unproven_value_tests_it_unsigned() {
    // Without the facts `s` is a double local: the region checks that its
    // entry value is a uint32, and still carries an i32.
    let ir = ir(&sum("+"), &[]);
    assert_no_fp(&blocks(&ir, "indexed.owner.fast"));
    assert!(ir.contains("uitofp i32"), "{ir}");
}

#[test]
fn uint32_locals_add_and_compare_as_integers_outside_a_region() {
    let src = "export function f(p: number, q: number): number {\n\
               let a = 0; let b = 0; let c = 0;\n\
               a = p >>> 0; b = q >>> 0;\n\
               while (a < b) { c = (a + b + c) >>> 0; a = (b - c) >>> 1; }\n\
               return c;\n}\n";
    let ir = ir(src, &[("a", U32), ("b", U32), ("c", U32)]);
    assert!(ir.contains("add i32"), "{ir}");
    assert!(ir.contains("lshr i32"), "{ir}");
    let body = blocks(&ir, "while.body");
    for op in ["fadd", "fsub"].iter().chain(&TO_INT32) {
        assert!(!body.contains(op), "{op}:\n{body}");
    }
    assert!(!ir.contains("sitofp i32"), "a uint32 read signed:\n{ir}");
    assert!(!blocks(&ir, "while.cond").contains("fcmp"), "{ir}");
}

#[test]
fn a_product_past_2_to_the_53_is_no_wrapping_multiply() {
    let src = "export function f(u: Uint32Array, n: number): number {\n\
               let s = 1;\n\
               for (let i = 0; i < n; i++) s = (s * u[i & 1023]) >>> 0;\n\
               return s;\n}\n";
    let ir = ir(src, &[("s", U32)]);
    assert!(!ir.contains("mul i32"), "{ir}");
    assert!(ir.contains("fmul"), "{ir}");
}

#[test]
fn a_read_that_may_be_undefined_is_no_leaf() {
    let src = "export function f(u: Uint32Array, k: number): number {\n\
               let s = 0;\n\
               s = (s + u[k]) >>> 0;\n\
               return s;\n}\n";
    let ir = ir(src, &[("s", U32)]);
    assert!(!ir.contains("= add i32 %"), "{ir}");
}

#[test]
fn a_local_past_uint32_or_stepped_keeps_its_i64() {
    let src = "export function f(p: number): number {\n\
               let wide = 0;\n\
               wide = p >>> 0;\n\
               return wide;\n}\n";
    let slot = |ir: &str| {
        let f = ir
            .split("\ndefine")
            .find(|f| f.contains("lshr i32"))
            .expect("f")
            .to_string();
        (f.contains("store i32 0"), f.contains("store i64 0"))
    };
    assert_eq!(slot(&ir(src, &[("wide", U32)])), (true, false));
    assert_eq!(slot(&ir(src, &[("wide", (0, 1 << 32))])), (false, true));
    assert_eq!(slot(&ir(src, &[("wide", (-1, 5))])), (false, true));
    let stepped = src.replace("return wide", "wide++;\nreturn wide");
    assert_eq!(slot(&ir(&stepped, &[("wide", U32)])), (false, true));
}

#[test]
fn a_mixed_signed_and_unsigned_scalar_stays_a_double() {
    for target in crate::testing::NATIVE_TARGETS {
        a_mixed_scalar_stays_a_double(target);
    }
}

fn a_mixed_scalar_stays_a_double(target: &str) {
    let src = "export function f(u: Uint32Array, n: number): number {\n\
               let s = 0;\n\
               for (let i = 0; i < n; i++) {\n\
               s = (s + u[i & 1023]) >>> 0;\n\
               s = (s ^ u[i & 1023]) | 0;\n\
               }\n\
               return s;\n}\n";
    let ir = ir_for(Some(target), src, &[]);
    // ToInt32 is one instruction of the loop's block under jscvt (arm64
    // macOS) and a toint32.fast / .exact / .merge diamond elsewhere; `s` is
    // stored as a double in the merge block there.
    let mut fast = blocks(&ir, "indexed.owner.fast");
    if target.starts_with("arm64") {
        assert!(fast.contains("@llvm.aarch64.fjcvtzs(double"), "{fast}");
        assert!(!ir.contains("\ntoint32."), "{ir}");
    } else {
        fast.push_str(&blocks(&ir, "toint32."));
    }
    assert!(fast.contains("store double"), "{fast}");
    // Every store into the slot `s` is read from is a double (the counter's
    // `store i32` goes to its own slot).
    let slot = fast
        .lines()
        .find_map(|l| {
            l.trim()
                .split_once("load double, ptr ")
                .map(|(_, p)| p.to_string())
        })
        .expect("s is read as a double");
    let into_s: Vec<&str> = fast
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("store ") && l.ends_with(&format!(", ptr {slot}")))
        .collect();
    assert!(!into_s.is_empty(), "{fast}");
    assert!(
        into_s.iter().all(|l| l.starts_with("store double ")),
        "{fast}"
    );
    // `s` itself (`let s = 0`) is a double slot, not the i32 slot of an
    // unsigned local.
    let body = ir
        .split("\ndefine")
        .find(|f| f.contains("indexed.owner"))
        .expect("f");
    assert!(body.contains("store double 0.0, ptr"), "{body}");
}

/// A counter up to an array length is `I64` by its facts. The packed copy of
/// its loop counts in an i32, and every way out of the copy gives the i64
/// slot the counter's value.
#[test]
fn a_packed_copy_takes_an_i64_counter() {
    let ir = ir(
        "function f(arr: number[]): void {\n\
           for (let i = 0; i < arr.length; i++) arr[i] = arr[i] + 1;\n\
         }\n\
         console.log(f([1, 2, 3]));\n",
        &[("i", U32)],
    );
    let copy = blocks(&ir, "packed_f64.loop.fast");
    assert!(!copy.is_empty(), "no packed copy:\n{ir}");
    let slow = blocks(&ir, "packed_f64.loop.slow.preheader");
    assert!(slow.contains("load i32"), "stale counter:\n{slow}");
}
