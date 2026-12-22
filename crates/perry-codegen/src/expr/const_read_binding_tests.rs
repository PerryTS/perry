//! #10777: a `const` bound to a typed-array element read.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::{compile_module, CompileOptions};
use perry_hir::Module;

const SRC: &str = "export function boundTa(a: Float64Array, n: number) {\n\
                   const v = a[0];\n\
                   let h = 0;\n\
                   for (let k = 0; k < n; k++) h += v;\n\
                   return h;\n\
                   }\n";

fn lower(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "crb.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "crb", "crb.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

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

fn ir(facts: bool) -> String {
    let m = lower(SRC);
    let mut elision = ElisionFacts::default();
    if facts {
        elision.undef_number_inputs.insert(let_id(&m, "v"));
        elision.number_inputs.insert(let_id(&m, "h"));
        elision.undef_number_inputs.insert(let_id(&m, "h"));
    }
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("compiles")).expect("UTF-8")
}

/// The `define`s of `boundTa`'s bodies, one string each.
fn bodies(ir: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<Vec<&str>> = None;
    for l in ir.lines() {
        if l.starts_with("define") && l.contains("@perry_fn_crb__boundTa$") {
            cur = Some(Vec::new());
        }
        if let Some(body) = cur.as_mut() {
            body.push(l);
            if l == "}" {
                out.push(cur.take().unwrap().join("\n"));
            }
        }
    }
    assert!(!out.is_empty(), "boundTa bodies defined:\n{ir}");
    out
}

/// The loop-body blocks of `body`: each clone's body and the blocks its
/// statement opens, up to the clone's update.
fn loop_body_blocks(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<Vec<&str>> = None;
    for l in body.lines() {
        if !l.starts_with(' ') && l.ends_with(':') {
            if l.starts_with("for.") && l.contains(".body.") {
                if let Some(b) = cur.take() {
                    out.push(b.join("\n"));
                }
                cur = Some(Vec::new());
            } else if l.starts_with("for.") {
                if let Some(b) = cur.take() {
                    out.push(b.join("\n"));
                }
            }
        }
        if let Some(b) = cur.as_mut() {
            b.push(l);
        }
    }
    out.extend(cur.map(|b| b.join("\n")));
    out
}

/// The plain-number test (`emit_plain_number_bits_test`): the magnitude
/// compared with the top of the plain-double range.
const PLAIN_NUMBER_TEST: &str = "icmp ule i64 %";
const CANONICAL_NAN: &str = "double 0x7FF8000000000000";

#[test]
fn proven_number_or_undefined_const_adds_with_a_bare_fadd() {
    let ir = ir(true);
    for body in bodies(&ir) {
        let blocks = loop_body_blocks(&body);
        assert!(!blocks.is_empty(), "the loop body is emitted:\n{body}");
        for block in &blocks {
            assert!(
                block.contains("fadd double"),
                "the loop body adds inline:\n{block}"
            );
            assert!(
                !block.contains(PLAIN_NUMBER_TEST)
                    && !block.contains("js_dynamic_string_or_number_add"),
                "the loop body tests no tag and keeps no dynamic `+`:\n{block}"
            );
        }
        assert!(
            !body.contains("guarded_add."),
            "no guarded `+` diamond is left:\n{body}"
        );
        // `undefined` (an out-of-bounds read) still becomes NaN: the binding
        // converts it once, on a branch the plain-number test takes, to the
        // canonical NaN.
        let nan = CANONICAL_NAN.trim_start_matches("double ");
        assert!(
            body.lines().any(|l| l.contains(" = phi double ")
                && l.contains(&format!("[ {nan}, %facts_num.undef."))),
            "the binding converts `undefined` to the canonical NaN:\n{body}"
        );
    }
}

#[test]
fn unproven_const_read_keeps_the_guarded_add() {
    // Without the facts, `a` may be anything an `as any` passed, so `v` may
    // be a string and `h += v` must still be able to concatenate.
    let ir = ir(false);
    for body in bodies(&ir) {
        assert!(
            body.contains("guarded_add.dynamic")
                && body.contains("call double @js_dynamic_string_or_number_add("),
            "an unproven value keeps JavaScript `+` dispatch:\n{body}"
        );
        assert!(
            !body.contains("facts_num.undef."),
            "no binding conversion without the facts:\n{body}"
        );
    }
}
