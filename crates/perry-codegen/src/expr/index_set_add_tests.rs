//! R-ELEM-ADD: an element store that adds an index (a hole below the
//! length, or the slot at the length) is stored inline in both runtime-key
//! store tiers, the guarded one (`index_set_guarded`) and the rep-keyed one
//! (`index_set_rep`), under the default chain's index test; everything else
//! still reaches the exact store. Each test reads the emitted IR, so it
//! fails when an arm is missing, and the module must pass the LLVM verifier.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsArrRep, FactsElemRep, FactsRep, ProgramFactsView};
use crate::testing::past_stack_guard;
use crate::{compile_module, CompileOptions};

const SRC: &str = "export function storeAny(a: any[], i: number, v: any): void { a[i] = v; }\n\
                   export function storeNum(a: number[], i: number, v: number): void { a[i] = v; }\n";

const GROWABLE: FactsArrRep = FactsArrRep {
    elem: FactsElemRep::F64,
    floor: 0,
    dense: false,
    fixed: false,
    im: false,
    at_rest: false,
    noptr: false,
};

/// IR of `SRC`; with `rep`, `storeNum`'s `a` is `Arr(rep)`, and with `key`
/// every `a[i]` site has that key interval.
fn ir(rep: Option<FactsArrRep>, key: Option<(i64, i64)>) -> String {
    ir_for(None, rep, key)
}

/// [`ir`] for `target` (`None`: the host).
fn ir_for(target: Option<&str>, rep: Option<FactsArrRep>, key: Option<(i64, i64)>) -> String {
    let src = SRC.to_string();
    let m = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "ea.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "ea", "ea.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let mut elision = ElisionFacts::default();
    if let Some(rep) = rep {
        let f = m
            .functions
            .iter()
            .find(|f| f.name == "storeNum")
            .expect("storeNum");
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
        target: target.map(str::to_string),
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).unwrap();
    let llvm = inkwell::context::Context::create();
    let parsed = crate::inprocess::parse_ir_text(&llvm, &ir, "ea")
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

/// The lines of the block whose label starts with `label`.
fn block(f: &str, label: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in f.lines() {
        if !l.starts_with(' ') && l.trim_end().ends_with(':') {
            inside = l.starts_with(label) && l[label.len()..].starts_with('.')
                || l.trim_end() == format!("{label}:");
            continue;
        }
        if inside {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// The branch that ends the block text `b` (its first copy).
fn branch(b: &str) -> &str {
    b.lines()
        .find(|l| l.trim_start().starts_with("br "))
        .unwrap_or_else(|| panic!("ends in a branch\n{b}"))
}

#[test]
fn the_guarded_store_appends_at_the_length_inline() {
    for target in crate::testing::NATIVE_TARGETS {
        the_guarded_store_appends_inline(target);
    }
}

fn the_guarded_store_appends_inline(target: &str) {
    let f = body(&ir_for(Some(target), None, None), "storeAny");
    // The hole arm admits `idx <=u length`; behind the store, `length = idx +
    // 1` is written only over a hole at the length.
    let publish = block(&f, "idxset.runtime_key.publish");
    assert!(
        publish.contains("load i32") && publish.contains("icmp eq i32"),
        "{publish}"
    );
    assert!(f.contains("icmp ule i32"), "{f}");
    let append = block(&f, "idxset.runtime_key.append");
    assert!(
        append.contains("add i32") && append.contains("store i32"),
        "{append}"
    );
    assert!(!append.contains(" call "), "no runtime call\n{append}");
    // An add over a hole notes the layout when the header claims all-pointer
    // elements or an element shape (0x2800), whatever the value's class.
    // Only the hole block reads the claim: an overwrite pays one compare.
    let unchanged = block(&f, "idxset.runtime_key.laynote.unchanged");
    assert!(
        unchanged.contains("icmp eq i64") && unchanged.contains(crate::nanbox::TAG_HOLE_I64),
        "{unchanged}"
    );
    assert!(!unchanged.contains("load"), "{unchanged}");
    let to_claim = branch(&unchanged);
    assert!(
        to_claim.contains("label %idxset.runtime_key.laynote.add"),
        "{to_claim}"
    );
    let claim = block(&f, "idxset.runtime_key.laynote.add");
    assert!(
        claim.contains("load i16") && claim.contains(", 10240"),
        "{claim}"
    );
    assert_eq!(
        f.matches(", 10240").count(),
        claim.matches(", 10240").count(),
        "{f}"
    );
    // The claim branches to the block that makes the note call, past the
    // stack check that may stand in front of a call. Block labels are unique
    // within one clone of the function only.
    let clone = f
        .split("\ndefine ")
        .find(|clone| clone.contains("\nidxset.runtime_key.laynote.add."))
        .expect("the claim's function");
    let noted = branch(&claim);
    let target = noted
        .split("label %")
        .nth(1)
        .and_then(|t| t.split(',').next())
        .expect("the claim's taken edge");
    let target = past_stack_guard(clone, target);
    let note = block(clone, &target);
    assert!(
        note.contains("@js_gc_note_slot_layout_aware("),
        "{target}: {note}"
    );
    // Anything else still reaches the exact store.
    assert!(
        f.contains("@js_typed_feedback_array_set_index_or_string("),
        "{f}"
    );
}

#[test]
fn a_rep_store_fills_a_hole_and_appends_inline() {
    let f = body(&ir(Some(GROWABLE), None), "storeNum");
    assert!(f.contains("arep.set.add"), "{f}");
    assert!(f.contains("icmp ule i32"), "{f}");
    let append = block(&f, "arep.set.append");
    assert!(
        append.contains("add i32") && append.contains("store i32"),
        "{append}"
    );
    let fill = block(&f, "arep.set.add.fill");
    assert!(fill.contains("store double"), "{fill}");
    assert!(
        !fill.contains(" call "),
        "no barrier, no layout note\n{fill}"
    );
    // The frontier row follows the store.
    assert!(f.contains("ek.frontier.raise"), "{f}");
    // The add tests the note bits (0x2000 all-pointer claim, 0x0800 element
    // shape proof) before it stores; a claimed Array takes the guarded store.
    let unnoted = block(&f, "arep.set.add.unnoted");
    assert!(!unnoted.is_empty(), "{f}");
    let add = block(&f, "arep.set.add");
    assert!(
        add.contains("load i16") && add.contains("and i16") && add.contains(", 10240"),
        "{add}"
    );
    let first = add.lines().position(|l| l.contains(", 10240")).unwrap();
    let store = add
        .lines()
        .position(|l| l.contains("store double"))
        .unwrap();
    assert!(first < store, "the note test precedes the store\n{add}");
    // A rep's Arrays never carry a custom prototype: no
    // `GC_ARRAY_CUSTOM_PROTO` test on the add arm.
    let add = block(&f, "arep.set.add");
    assert!(!add.contains(", 64"), "no custom-proto bit\n{add}");
    assert!(
        f.contains("@js_typed_feedback_array_set_index_or_string("),
        "past the length: the exact store\n{f}"
    );
}

#[test]
fn a_holey_floor_key_fills_without_a_length_test() {
    let rep = FactsArrRep {
        floor: 128,
        ..GROWABLE
    };
    let f = body(&ir(Some(rep), Some((0, 127))), "storeNum");
    assert!(f.contains("arep.set.add"), "{f}");
    // `length >= floor > idx`: a fill, never an append.
    assert!(!f.contains("arep.set.append"), "{f}");
    assert!(!f.contains("icmp ule i32"), "{f}");
}

#[test]
fn a_dense_floor_key_has_no_add_arm() {
    let rep = FactsArrRep {
        floor: 128,
        dense: true,
        ..GROWABLE
    };
    let f = body(&ir(Some(rep), Some((0, 127))), "storeNum");
    assert!(
        !f.contains("arep.set.add"),
        "no hole below a dense floor\n{f}"
    );
}
