//! R-ARGS-REP (`arguments_rep`): a local the facts prove arguments-only
//! (`ElisionFacts::arguments_locals`) reads `length` and `[i]` through the
//! birth-word arm, in front of the unchanged site; a plain `any` local gets
//! exactly the site it got before. Each test fails if the pick is ignored
//! or applied without the fact.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::{CompileOptions, compile_module};

const SRC: &str = "export function g(a: any): any { return a.length + a[1]; }\n\
                   export function h(a: any): number { return a[0] * 2; }\n";

/// IR of `SRC`; `fact`: the parameters of `g` and `h` hold only arguments objects.
fn ir(fact: bool) -> String {
    let src = SRC.to_string();
    let m = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "ar.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "ar", "ar.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let mut elision = ElisionFacts::default();
    if fact {
        for name in ["g", "h"] {
            let f = m.functions.iter().find(|f| f.name == name).expect(name);
            elision.arguments_locals.insert(f.params[0].id);
        }
    }
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

/// The birth word compare: `ARGUMENTS` and `ARGUMENTS_STRICT` differ in bit 0.
fn birth_word() -> String {
    let w = perry_abi::native_layout_word("ARGUMENTS", 0);
    assert_eq!(w ^ perry_abi::native_layout_word("ARGUMENTS_STRICT", 0), 1);
    ((w & !1) as i32).to_string()
}

#[test]
fn a_plain_any_local_gets_no_arm() {
    let without = ir(false);
    assert!(!without.contains("argsrep."), "{without}");
    assert!(!without.contains(&birth_word()), "{without}");
}

#[test]
fn an_arguments_local_reads_through_the_birth_word() {
    let with = ir(true);
    // `a.length`, `a[1]` and the Number-context `a[0]`: three arms, each
    // in front of the site it falls back to.
    let arms = with
        .lines()
        .filter(|l| l.starts_with("argsrep.merge.") && l.contains(':'));
    assert_eq!(arms.count(), 3, "{with}");
    assert!(with.contains(&birth_word()), "{with}");
    assert!(with.contains("@js_packed_arraylike_index_get"), "{with}");
    assert!(with.contains("@perry_probe_get_length"), "{with}");
}

/// A local typed `__perry_arguments_object` by HIR (a call to a function
/// returning `arguments`): the declared type does not veto the facts' pick.
const TYPED: &str = "function f(x: any, y: any) { return arguments; }\n\
                     function cmp(x: any, y: any): any { return x === y; }\n";

/// IR of `TYPED` + `body` (one exported `t`); `fact`: every `const a` of `t`
/// holds only arguments objects. Asserts HIR gave `a` the synthetic type.
fn typed_ir(body: &str, fact: bool) -> String {
    let src = format!("{TYPED}export function t(i: number): any {{ {body} }}\n");
    let m = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "at.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "at", "at.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let t = m.functions.iter().find(|f| f.name == "t").expect("t");
    let mut elision = ElisionFacts::default();
    for stmt in &t.body {
        if let perry_hir::Stmt::Let { id, name, ty, .. } = stmt
            && name == "a"
        {
            assert!(
                matches!(ty, perry_hir::types::Type::Named(n) if n == "__perry_arguments_object"),
                "HIR type of `a`: {ty:?}"
            );
            if fact {
                elision.arguments_locals.insert(*id);
            }
        }
    }
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

/// Per emitted copy of `t` (the export and its `$spec_i32` clone): the
/// element test each arm's `argsrep.elem` block makes. `number`: the plain
/// Number bits test of a Number-context site; `value`: the hole and pointer
/// test of a value site.
fn arms_of_t(ir: &str) -> Vec<&'static str> {
    let (mut out, mut in_t, mut elem) = (Vec::new(), false, false);
    for l in ir.lines() {
        if l.starts_with("define ") {
            in_t = l.contains("__t(") || l.contains("__t$");
            elem = false;
            continue;
        }
        if !in_t {
            continue;
        }
        if l.starts_with("argsrep.merge.") && l.ends_with(':') {
            out.push("arm");
        } else if l.starts_with("argsrep.elem.") {
            elem = true;
        } else if elem && l.contains("9223372036854775807") {
            out.push("number");
            elem = false;
        } else if elem && l.contains(", 32765") {
            out.push("value");
            elem = false;
        }
    }
    out
}

/// Each shape: the copies of `t` that carry an arm each hold one arm with the
/// fact, none without (the typed route as before); `form`: the element test
/// every arm makes.
fn one_arm_only_with_the_fact(body: &str, form: Option<&str>) -> String {
    let without = typed_ir(body, false);
    assert!(arms_of_t(&without).is_empty(), "{without}");
    let with = typed_ir(body, true);
    let found = arms_of_t(&with);
    let mut unit = Vec::new();
    unit.extend(form);
    unit.push("arm");
    assert!(
        !found.is_empty() && found.len().is_multiple_of(unit.len()),
        "{found:?}\n{with}"
    );
    assert!(
        found.chunks(unit.len()).all(|c| c == unit.as_slice()),
        "{found:?}\n{with}"
    );
    assert!(with.contains(&birth_word()), "{with}");
    with
}

#[test]
fn a_typed_arguments_local_reads_an_element_in_number_context() {
    // The arithmetic operand takes the value-context arm: the typed receiver
    // reaches the arm through the shared index read, not the Number hook.
    one_arm_only_with_the_fact("const a = f(i, 1); return a[0] * 2;", Some("value"));
}

#[test]
fn a_typed_arguments_local_reads_an_element_in_value_context() {
    one_arm_only_with_the_fact("const a = f(i, 1); return cmp(a[0], 3);", Some("value"));
}

#[test]
fn a_typed_arguments_local_reads_length_with_the_runtime_read_as_miss() {
    let with = one_arm_only_with_the_fact("const a = f(i, 1); return a.length;", None);
    assert!(with.contains("@js_arguments_length_value("), "{with}");
}
