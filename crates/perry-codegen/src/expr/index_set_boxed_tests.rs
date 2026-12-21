//! The Boxed arm of the rep-keyed element store (`index_set_rep`, module
//! docs): a non-pointer value into a receiver whose rep has Boxed elements is
//! stored inline behind the kind and old-special tests, with no barrier and
//! no layout note; a value that may be a pointer keeps the store it had.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsArrRep, FactsElemRep, FactsRep, ProgramFactsView};
use crate::{compile_module, CompileOptions};

const SRC: &str = "export function storeFlag(a: any, i: number): void { a[i] = false; }\n\
                   export function storeAny(a: any, i: number, v: any): void { a[i] = v; }\n\
                   export function storePlain(a: any, i: number, x: number): void { a[i] = x * 0.5; }\n";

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
    ir_keyed(rep, None)
}

/// [`ir`] with every `a[i]` site's key bounded to `key`.
fn ir_keyed(rep: FactsArrRep, key: Option<(i64, i64)>) -> String {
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
    // SWC offsets are 1-based; a site's offset is its object's start.
    for (i, _) in SRC.match_indices("a[i]") {
        if let Some(k) = key {
            elision.key_signs.insert(i as u32 + 1, k);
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

/// The branch that ends the block text `b` (its first copy).
fn branch(b: &str) -> &str {
    b.lines()
        .find(|l| l.trim_start().starts_with("br "))
        .unwrap_or_else(|| panic!("ends in a branch\n{b}"))
}

/// R-PLAIN-KIND and R-PLAIN-OLD: a plain double skips the kind test and goes
/// over any old word that is no pointer; a pointer takes the guarded store.
#[test]
fn a_plain_double_skips_the_kind_test_and_tests_the_old_word_for_a_pointer() {
    let f = body(&ir(BOXED), "storePlain");
    assert!(!f.contains("arep.set.anykind"), "{f}");
    assert!(!f.contains(", 14464"), "{f}");
    assert!(!f.contains("arep.set.special"), "{f}");
    // The old word: every heap tag and a bare address, and a "maybe" goes to
    // the miss block, not to the store.
    let store = block(&f, "arep.set.store");
    for tag in ["32762", "32765", "32767"] {
        assert!(
            store.contains("icmp eq i64 %") && store.contains(&format!(", {tag}")),
            "{tag}: {store}"
        );
    }
    assert!(store.contains("icmp uge i64"), "{store}");
    let branch = branch(&store);
    let on = branch.find("label %arep.set.scalar").expect("taken edge");
    let off = branch.find("label %arep.set.cold").expect("miss edge");
    assert!(on < off, "{branch}");
    assert!(store.contains("xor i1"), "{store}");
    let scalar = block(&f, "arep.set.scalar");
    assert!(scalar.contains("store double"), "{scalar}");
    assert!(!scalar.contains(" call "), "{scalar}");
    // The miss is the guarded store with its retired-pointer barrier.
    assert!(
        block(&f, "arep.set.cold").contains("idxset.runtime_key"),
        "{f}"
    );
    assert!(f.contains("idxset.runtime_key.laynote"), "{f}");
}

/// An add of a plain double still declines an Array that claims all-pointer
/// elements or a proven element shape, before it writes the length or slot.
#[test]
fn a_plain_double_add_tests_the_claims_before_it_stores() {
    for noptr in [false, true] {
        let f = body(&ir(FactsArrRep { noptr, ..BOXED }), "storePlain");
        let add = block(&f, "arep.set.add");
        assert!(
            add.contains("load i16") && add.contains(", 10240"),
            "noptr={noptr}: {add}"
        );
        assert!(!add.contains("store"), "noptr={noptr}: {add}");
        let branch = branch(&add);
        assert!(
            branch.contains("label %arep.set.add.unnoted")
                && branch.contains("label %arep.set.cold"),
            "{branch}"
        );
    }
}

/// The blocks that branch to the block `label.<n>`, each as its whole text.
/// `f` holds every copy of the function; labels are unique in a copy only, so
/// this reads the first.
fn predecessors(f: &str, label: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    for l in f.lines().take_while(|l| !l.starts_with('}')) {
        if !l.starts_with(' ') && l.trim_end().ends_with(':') {
            blocks.push(String::new());
        }
        if let Some(b) = blocks.last_mut() {
            b.push_str(l);
            b.push('\n');
        }
    }
    let edge = format!("label %{label}.");
    blocks.retain(|b| {
        b.match_indices(&edge)
            .any(|(i, _)| b[i + edge.len()..].starts_with(|c: char| c.is_ascii_digit()))
    });
    blocks
}

/// The hole also passes the "no pointer" test, so it must be gone before it:
/// the pointer test is reached only from the hole test's "not a hole" edge.
#[test]
fn a_hole_never_reaches_the_pointer_test() {
    let holey = FactsArrRep {
        floor: 128,
        ..BOXED
    };
    let dense = FactsArrRep {
        dense: true,
        ..holey
    };
    // No floor; a key below a holey floor; a key that may leave a dense one.
    for (rep, key) in [
        (BOXED, None),
        (holey, Some((0, 127))),
        (dense, Some((0, 128))),
        (dense, Some((-1, 127))),
        (dense, None),
    ] {
        let f = body(&ir_keyed(rep, key), "storePlain");
        let to_store = predecessors(&f, "arep.set.scalar");
        assert_eq!(to_store.len(), 1, "{rep:?} {key:?}: {f}");
        assert!(
            to_store[0].starts_with("arep.set.store."),
            "{}",
            to_store[0]
        );
        let to_test = predecessors(&f, "arep.set.store");
        assert_eq!(to_test.len(), 1, "{rep:?} {key:?}: {f}");
        let hole = &to_test[0];
        assert!(
            hole.contains("icmp eq i64") && hole.contains(crate::nanbox::TAG_HOLE_I64),
            "{hole}"
        );
        let branch = branch(hole);
        let add = branch.find("label %arep.set.add.").expect("hole edge");
        let own = branch.find("label %arep.set.store.").expect("own edge");
        assert!(add < own, "{branch}");
    }
}
