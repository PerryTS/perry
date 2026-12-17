//! The Boxed arm of the rep-keyed element store (`index_set_rep`, module
//! docs): a non-pointer value into a receiver whose rep has Boxed elements is
//! stored inline behind the kind and old-special tests, with no barrier and
//! no layout note; a value that may be a pointer keeps the store it had.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsArrRep, FactsElemRep, FactsRep, ProgramFactsView};
use crate::{compile_module, CompileOptions};

const SRC: &str = "export function storeFlag(a: any, i: number): void { a[i] = false; }\n\
                   export function storeAny(a: any, i: number, v: any): void { a[i] = v; }\n";

const BOXED: FactsArrRep = FactsArrRep {
    elem: FactsElemRep::Boxed,
    floor: 0,
    dense: false,
    fixed: false,
    im: false,
    at_rest: false,
    noptr: false,
};

/// IR of `SRC` with both functions' `a` given `Arr(rep)`.
fn ir(rep: FactsArrRep) -> String {
    let src = SRC.to_string();
    let m = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "bx.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "bx", "bx.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let mut elision = ElisionFacts::default();
    for f in &m.functions {
        elision
            .local_reps
            .insert(f.params[0].id, FactsRep::Arr(rep));
    }
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).unwrap();
    let llvm = inkwell::context::Context::create();
    let parsed = crate::inprocess::parse_ir_text(&llvm, &ir, "bx")
        .unwrap_or_else(|e| panic!("parses: {e:#}\n{ir}"));
    parsed
        .verify()
        .unwrap_or_else(|e| panic!("LLVM verifier: {}\n{ir}", e.to_string()));
    ir
}

/// The text of the function whose symbol contains `name`.
fn body(ir: &str, name: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in ir.lines() {
        if l.starts_with("define") {
            inside = l.contains(name);
        }
        if inside {
            out.push_str(l);
            out.push('\n');
        }
    }
    assert!(!out.is_empty(), "{name} defined\n{ir}");
    out
}

/// The lines of the block whose label is `label` followed by `.<n>`.
fn block(f: &str, label: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in f.lines() {
        if !l.starts_with(' ') && l.trim_end().ends_with(':') {
            inside = l.starts_with(label)
                && l[label.len()..]
                    .strip_prefix('.')
                    .is_some_and(|n| n.trim_end_matches(':').parse::<u32>().is_ok());
            continue;
        }
        if inside {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

#[test]
fn a_boolean_into_a_boxed_rep_is_stored_inline() {
    let f = body(&ir(BOXED), "storeFlag");
    // No typed-array tier: the rep-keyed store.
    assert!(!f.contains("dynarr.ta"), "{f}");
    // Kind Any is tested before the slot is read.
    assert!(f.contains("arep.set.anykind"), "{f}");
    // One load, one mask: the kind bits (0x1080) and the note bits (0x2800).
    assert!(f.contains("and i16") && f.contains(", 14464"), "{f}");
    let add = block(&f, "arep.set.add");
    assert!(
        !add.contains("load i16"),
        "the add reuses the loaded word\n{add}"
    );
    // The overwritten element must be a singleton special.
    let store = block(&f, "arep.set.store");
    assert!(
        store.contains("lshr i64") && store.contains(", 32764"),
        "{store}"
    );
    let special = block(&f, "arep.set.special");
    assert!(special.contains("store double"), "{special}");
    assert!(
        !special.contains(" call "),
        "no barrier, no layout note\n{special}"
    );
    // A hole is an element add. Any other old word (a pointer to retire)
    // takes the guarded inline store, and its misses the exact store.
    assert!(f.contains("arep.set.add"), "{f}");
    let cold = block(&f, "arep.set.cold");
    assert!(cold.contains("idxset.runtime_key"), "{cold}");
    assert!(
        !cold.contains("@js_typed_feedback_array_set_index_or_string("),
        "the miss is the guarded store, not the call\n{cold}"
    );
    assert!(
        f.contains("@js_typed_feedback_array_set_index_or_string("),
        "{f}"
    );
}

#[test]
fn a_value_that_may_be_a_pointer_keeps_its_store() {
    let f = body(&ir(BOXED), "storeAny");
    assert!(!f.contains("arep.set"), "{f}");
}

#[test]
fn an_at_rest_rep_takes_no_boxed_arm() {
    let rep = FactsArrRep {
        at_rest: true,
        noptr: false,
        ..BOXED
    };
    let f = body(&ir(rep), "storeFlag");
    assert!(!f.contains("arep.set"), "{f}");
}

/// R-NOPTR-ELEM: no element word is ever a pointer, so the overwritten
/// element needs no test; the kind test and the misses stay.
#[test]
fn a_noptr_rep_stores_without_the_old_special_test() {
    let rep = FactsArrRep {
        noptr: true,
        ..BOXED
    };
    let f = body(&ir(rep), "storeFlag");
    assert!(f.contains("arep.set.anykind"), "{f}");
    assert!(!f.contains("arep.set.special"), "{f}");
    let store = block(&f, "arep.set.store");
    assert!(store.contains("store double"), "{store}");
    assert!(!store.contains(", 32764"), "{store}");
    assert!(
        !store.contains(" call "),
        "no barrier, no layout note\n{store}"
    );
    assert!(f.contains("arep.set.add"), "{f}");
    let cold = block(&f, "arep.set.cold");
    assert!(cold.contains("idxset.runtime_key"), "{cold}");
}
