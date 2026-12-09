//! R-ARGS-REP (`arguments_rep`): a local the facts prove arguments-only
//! (`ElisionFacts::arguments_locals`) reads `length` and `[i]` through the
//! birth-word arm, in front of the unchanged site; a plain `any` local gets
//! exactly the site it got before. Each test fails if the pick is ignored
//! or applied without the fact.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::{compile_module, CompileOptions};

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
