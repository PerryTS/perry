//! A number store into an untyped receiver inside the guarded copy of a loop.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsArrRep, FactsElemRep, FactsRep, ProgramFactsView};
use crate::{CompileOptions, compile_module};

const SRC: &str = "export function fill(a: any): void {\n  \
                   for (let i = 0; i < 1000; i++) a[i] = (i * 7) & 1023;\n}\n";

/// The code of `fill`, whose `a` has the rep `rep` when one is given.
fn ir(rep: Option<FactsArrRep>) -> String {
    let module = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(SRC, "fill.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "fill", "fill.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let mut elision = ElisionFacts::default();
    if let Some(rep) = rep {
        let array = module.functions[0].params[0].id;
        elision.local_reps.insert(array, FactsRep::Arr(rep));
        // SWC offsets are 1-based; a site's offset is its object's start.
        let site = SRC.find("a[i]").expect("the store") as u32 + 1;
        elision.key_signs.insert(site, (0, 999));
    }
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

/// The preheader of every copy goes to the copy's own loop, not to the ordinary
/// one: no store in the copy keeps a runtime call.
fn assert_copies_entered(ir: &str) {
    let mut copies = 0;
    for (at, _) in ir.match_indices("\npacked_f64_range.loop.fast.preheader") {
        let block = &ir[at + 1..];
        let block = &block[..block.find("\n\n").expect("a block ends")];
        assert!(!block.contains("label %packed_f64_range.loop.slow"), "{ir}");
        copies += 1;
    }
    assert!(copies > 0, "the loop has a guarded copy:\n{ir}");
}

#[test]
fn an_untyped_receiver_enters_the_guarded_copy() {
    assert_copies_entered(&ir(None));
}

/// The facts know an array of Numbers that may move and has no least length.
const LOOSE: FactsArrRep = FactsArrRep {
    elem: FactsElemRep::F64,
    floor: 0,
    dense: false,
    fixed: false,
    im: false,
    at_rest: false,
    noptr: true,
};

#[test]
fn a_receiver_with_an_array_rep_enters_the_guarded_copy() {
    assert_copies_entered(&ir(Some(LOOSE)));
}

/// The facts bound the key and the array never moves: the store of the facts
/// has no test, so the copy keeps it. Its own store would test each value.
#[test]
fn a_store_the_facts_free_of_tests_stays_so_in_the_guarded_copy() {
    let ir = ir(Some(FactsArrRep {
        floor: 1000,
        dense: true,
        fixed: true,
        ..LOOSE
    }));
    assert_copies_entered(&ir);
    assert!(!ir.contains("packed_f64_range_store."), "{ir}");
    assert!(!ir.contains("arep.set.cold"), "{ir}");
}
