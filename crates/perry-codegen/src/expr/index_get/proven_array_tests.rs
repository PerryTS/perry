//! The proven element reads (`proven_array.rs`).
//!
//! The fixed-storage read (wpfacts `element_reads`): a read whose receivers
//! the facts prove are fixed-storage program Arrays loads its slot with no
//! receiver, type, forwarding or prefix test, and with no bound when the
//! key is proven inside the length. Without the fact the read keeps the
//! guarded tier, so each test can fail.
//!
//! The rep-keyed tier (wpfacts `Rep::Arr` of the receiver local, PR-C2):
//! what each field of the rep removes from the read, and that a
//! scalar-replaced literal, which has no header, never takes it.

use std::sync::Arc;

use crate::codegen::{
    ElisionFacts, FactsArrRep, FactsElemRep, FactsElementRead, FactsRep, ProgramFactsView,
};
use crate::{CompileOptions, compile_module};
use perry_hir::Module;

const SRC: &str = "export function at(a: number[], i: number): number { return a[i]; }\n\
                   export function twice(a: number[], i: number): number { return a[i] * 2; }\n";

fn lower(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "pa.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "pa", "pa.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

/// IR of `SRC` with `fact` on every `a[i]` read.
fn ir(fact: Option<FactsElementRead>) -> String {
    let mut elision = ElisionFacts::default();
    if let Some(f) = fact {
        // SWC offsets are 1-based; a read's offset is its object's start.
        for (i, _) in SRC.match_indices("a[i]") {
            elision.element_reads.insert(i as u32 + 1, f);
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
    let m = lower(SRC);
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

/// The bound against the length the proven tier emits, as LLVM prints it.
fn bound_128(ir: &str) -> bool {
    ir.lines()
        .any(|l| l.contains("icmp ult i32") && l.trim_end().ends_with(", 128"))
}

#[test]
fn a_proven_read_loads_its_slot_without_the_guarded_tier() {
    let fact = FactsElementRead {
        len: 128,
        key_in_bounds: false,
    };
    let with = ir(Some(fact));
    // Both reads (the value read and the number-context read) take the tier.
    assert!(
        with.matches("parr.load").count() >= 2,
        "proven tier\n{with}"
    );
    assert!(!with.contains(".guard.prefix"), "no guarded tier\n{with}");
    assert!(bound_128(&with), "the bound is the length\n{with}");
    let without = ir(None);
    assert!(
        !without.contains("parr."),
        "no fact, no proven tier\n{without}"
    );
    assert!(without.contains(".guard.prefix"), "guarded tier\n{without}");
}

#[test]
fn a_key_proven_inside_the_length_needs_no_bound() {
    let fact = FactsElementRead {
        len: 128,
        key_in_bounds: true,
    };
    let with = ir(Some(fact));
    assert!(with.contains("parr.load"), "{with}");
    assert!(!bound_128(&with), "no bound against the length\n{with}");
    // A hole still reads through the generic Get.
    assert!(with.contains("perry_array_read_cold_shared"), "{with}");
}

/// A value read and a number-context read under a key the codegen proves
/// an int32 (the mask), so neither needs the runtime key split.
const REP_SRC: &str = "export function at(a: number[], i: number): number { return a[i & 255]; }\n\
                       export function twice(a: number[], i: number): number { return a[i & 255] * 2; }\n";

/// IR of `REP_SRC` with the parameter `a` of both functions `Arr(rep)`;
/// `key`: the key interval of every read; `number`: each read's value is a
/// proven Number.
fn rep_ir(rep: FactsArrRep, key: Option<(i64, i64)>, number: bool) -> String {
    rep_ir_kept(rep, key, number, None)
}

/// [`rep_ir`] with every read an in-bounds read (`RepRead::kept`) when
/// `kept` is set.
fn rep_ir_kept(
    rep: FactsArrRep,
    key: Option<(i64, i64)>,
    number: bool,
    kept: Option<bool>,
) -> String {
    rep_ir_for(None, rep, key, number, kept)
}

/// [`rep_ir_kept`] for `target` (`None`: the host).
fn rep_ir_for(
    target: Option<&str>,
    rep: FactsArrRep,
    key: Option<(i64, i64)>,
    number: bool,
    kept: Option<bool>,
) -> String {
    let m = lower(REP_SRC);
    let mut elision = ElisionFacts::default();
    for f in &m.functions {
        elision
            .local_reps
            .insert(f.params[0].id, FactsRep::Arr(rep));
    }
    for (i, _) in REP_SRC.match_indices("a[i & 255]") {
        if let Some(k) = key {
            elision.element_keys.insert(i as u32 + 1, k);
        }
        if number {
            elision.number_element_reads.insert(i as u32 + 1, false);
        }
        if let Some(present) = kept {
            elision.inbounds_reads.insert(i as u32 + 1, present);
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
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

/// The lines of the function whose symbol contains `name`.
fn body<'a>(ir: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut inside = false;
    for l in ir.lines() {
        if l.starts_with("define") {
            inside = l.contains(name);
        }
        if inside {
            out.push(l);
        }
    }
    assert!(!out.is_empty(), "{name} defined\n{ir}");
    out
}

const BOARD: FactsArrRep = FactsArrRep {
    elem: FactsElemRep::F64,
    floor: 128,
    dense: true,
    fixed: true,
    im: false,
    at_rest: false,
    noptr: false,
};

/// The forwarding bit of the header word, as the tier tests it.
fn forwarding_test(ir: &str) -> bool {
    ir.lines()
        .any(|l| l.contains("and i32") && l.trim_end().ends_with(", 32768"))
}

#[test]
fn an_in_floor_read_of_a_fixed_dense_array_is_one_load() {
    let ir = rep_ir(BOARD, Some((0, 127)), true);
    for name in ["__at", "__twice"] {
        let f = body(&ir, name).join("\n");
        assert!(!f.contains(".guard.prefix"), "no guarded tier\n{f}");
        assert!(!f.contains("parr."), "no fixed-storage tier\n{f}");
        assert!(!f.contains("arep."), "no test, so no block\n{f}");
        assert!(
            !f.contains("perry_array_read_cold_shared"),
            "no cold arm\n{f}"
        );
        assert!(!bound_128(&f), "no bound\n{f}");
        assert!(!forwarding_test(&f), "fixed: no forwarding test\n{f}");
        // The slot is addressed behind the 24-byte header.
        assert!(
            f.lines()
                .any(|l| l.contains("add i64") && l.trim_end().ends_with(", 24")),
            "front-offset address\n{f}"
        );
    }
}

#[test]
fn a_number_context_keeps_its_number_test_without_the_number_fact() {
    let ir = rep_ir(BOARD, Some((0, 127)), false);
    // The value read needs nothing; the number-context read tests the slot.
    let at = body(&ir, "__at").join("\n");
    assert!(!at.contains("arep.cold"), "{at}");
    // The arithmetic that consumes the load keeps its own number test
    // (P3 B1 removes it with the number fact), so the read adds none. The
    // key `i & 255` keeps its operator's number test in both (`i` is boxed in
    // a clone, not a proven Number): only the multiply's test is counted.
    let guarded_mul = |f: &str| {
        let mut in_numeric_arm = false;
        f.lines().any(|l| {
            if l.ends_with(':') {
                in_numeric_arm = l.starts_with("guarded_arith.numeric");
            }
            in_numeric_arm && l.contains("fmul")
        })
    };
    let twice = body(&ir, "__twice").join("\n");
    assert!(!twice.contains("arep.cold"), "{twice}");
    assert!(guarded_mul(&twice), "{twice}");
    let proven = rep_ir(BOARD, Some((0, 127)), true);
    let twice = body(&proven, "__twice").join("\n");
    assert!(!guarded_mul(&twice), "{twice}");
}

#[test]
fn a_key_outside_the_floor_is_bounded_by_the_capacity() {
    // The floor is the least length over the receivers: an index at or
    // past it may still name an element of a longer one, so the bound is
    // the capacity and the slot may be a hole.
    for key in [None, Some((-1, 127)), Some((0, 128))] {
        let ir = rep_ir(BOARD, key, true);
        let f = body(&ir, "__at").join("\n");
        assert!(f.contains("arep.inside"), "{key:?}: a bound\n{f}");
        assert!(!bound_128(&f), "{key:?}: not the floor\n{f}");
        assert!(f.contains("arep.own"), "{key:?}: a hole test\n{f}");
        assert!(f.contains("arep.cold"), "{key:?}: a miss reads cold\n{f}");
        assert!(!forwarding_test(&f), "{key:?}\n{f}");
        assert!(!f.contains(".guard.prefix"), "{key:?}\n{f}");
    }
}

#[test]
fn an_at_rest_receiver_decodes_its_i32_word() {
    for target in crate::testing::NATIVE_TARGETS {
        the_at_rest_word_is_decoded(target);
    }
}

fn the_at_rest_word_is_decoded(target: &str) {
    let rep_ir = |rep, key, number| rep_ir_for(Some(target), rep, key, number, None);
    // I32 at rest B2: the rep-keyed tier addresses an at-rest Array's slot
    // as a double Array's and decodes the I32 word (`rest_elems::decode`).
    let rest = FactsArrRep {
        elem: FactsElemRep::I32,
        at_rest: true,
        noptr: false,
        ..BOARD
    };
    // The loaded slot word itself is truncated to its low half. `f` holds the
    // read's clones, and each numbers its registers from the start: a load
    // and a truncation belong together only within one of them.
    let decodes = |f: &str| {
        f.split("\ndefine ").any(|clone| {
            clone
                .lines()
                .filter_map(|l| l.trim().split_once(" = load i64, ptr "))
                .any(|(word, _)| clone.contains(&format!("trunc i64 {word} to i32")))
        })
    };
    let ir = rep_ir(rest, Some((0, 127)), true);
    let f = body(&ir, "__at").join("\n");
    assert!(decodes(&f), "decoded\n{f}");
    assert!(!f.contains("arep."), "in the floor: no test\n{f}");
    assert!(!f.contains("js_array_rest_get"), "no cold arm\n{f}");
    // Outside the floor: one unsigned bound against the floor (the slots
    // below it are present I32 words: no capacity, no hole test), and the
    // accessor's cold read (never the generic tier's).
    let ir = rep_ir(rest, Some((0, 128)), true);
    let f = body(&ir, "__at").join("\n");
    assert!(f.contains("arep.inside") && bound_128(&f), "{f}");
    assert!(!f.contains("arep.own"), "no hole test\n{f}");
    // A key at or past the length meets no element word: the shared cold
    // read; one below it, the accessor.
    assert!(
        f.contains("js_array_rest_get"),
        "the accessor's cold read\n{f}"
    );
    assert!(
        f.contains("arep.rest_miss"),
        "the absent key's cold read\n{f}"
    );
    // The double Array of the same shape takes no decode.
    let ir = rep_ir(BOARD, Some((0, 127)), true);
    let f = body(&ir, "__at").join("\n");
    assert!(!decodes(&f), "{f}");
}

#[test]
fn an_at_rest_array_with_a_reserved_capacity_never_moves() {
    // The capacity reservation: an at-rest Array whose length may move
    // (`fixed` false) keeps its storage, so a read in the floor has no
    // forwarding test, no bound and no cold arm, and one outside it only
    // the floor bound, as with a fixed length.
    let rest = FactsArrRep {
        elem: FactsElemRep::I32,
        fixed: false,
        im: false,
        at_rest: true,
        noptr: false,
        ..BOARD
    };
    assert!(rest.unmoved());
    let ir = rep_ir(rest, Some((0, 127)), true);
    let f = body(&ir, "__at").join("\n");
    assert!(!forwarding_test(&f), "no forwarding test\n{f}");
    assert!(!f.contains("arep."), "in the floor: no test\n{f}");
    let ir = rep_ir(rest, Some((0, 255)), true);
    let f = body(&ir, "__at").join("\n");
    assert!(!forwarding_test(&f), "no forwarding test\n{f}");
    assert!(f.contains("arep.inside") && bound_128(&f), "{f}");
    assert!(f.contains("js_array_rest_get"), "the accessor\n{f}");
}

#[test]
fn a_growable_array_keeps_its_forwarding_test() {
    let rep = FactsArrRep {
        fixed: false,
        im: false,
        at_rest: false,
        noptr: false,
        ..BOARD
    };
    let ir = rep_ir(rep, Some((0, 127)), true);
    let f = body(&ir, "__at").join("\n");
    assert!(forwarding_test(&f), "forwarding test\n{f}");
    assert!(f.contains("arep.live") && f.contains("arep.cold"), "{f}");
    assert!(
        !bound_128(&f) && !f.contains("arep.inside"),
        "no bound\n{f}"
    );
    assert!(!f.contains("arep.own"), "no hole test\n{f}");
}

#[test]
fn a_holey_floor_keeps_its_hole_test() {
    let rep = FactsArrRep {
        dense: false,
        ..BOARD
    };
    let ir = rep_ir(rep, Some((0, 127)), true);
    let f = body(&ir, "__at").join("\n");
    assert!(f.contains("arep.own"), "hole test\n{f}");
    assert!(!bound_128(&f), "no bound\n{f}");
}

#[test]
fn an_array_without_a_floor_is_bounded_by_its_capacity() {
    let rep = FactsArrRep {
        elem: FactsElemRep::F64,
        floor: 0,
        dense: false,
        fixed: false,
        im: false,
        at_rest: false,
        noptr: false,
    };
    let ir = rep_ir(rep, Some((0, 7)), true);
    let f = body(&ir, "__at").join("\n");
    assert!(forwarding_test(&f), "{f}");
    assert!(f.contains("arep.inside") && f.contains("arep.own"), "{f}");
    assert!(!f.contains(".guard.prefix"), "no guarded tier\n{f}");
    // Its length is not defined, so its front may have moved: the slot is
    // not addressed behind the header.
    assert!(
        !f.lines()
            .any(|l| l.contains("add i64") && l.trim_end().ends_with(", 24")),
        "capacity-relative address\n{f}"
    );
}

#[test]
fn a_scalar_replaced_literal_never_takes_the_tier() {
    // REVIEW-p4l1 R6: a non-escaping literal lives in stack slots and has
    // no heap header, whatever the facts say of its binding.
    let src = "export function pick(i: number): number {\n\
               const d = [5, 4, 3, 2];\n\
               return d[0] + d[3] + i;\n\
               }\n";
    let ir = |fact: bool| {
        let m = lower(src);
        let text = format!("{m:?}");
        let at = text.find("Let { id: ").expect("the literal's let") + 10;
        let id: u32 = text[at..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .expect("id");
        let mut elision = ElisionFacts::default();
        if fact {
            elision.local_reps.insert(
                id,
                FactsRep::Arr(FactsArrRep {
                    elem: FactsElemRep::F64,
                    floor: 4,
                    dense: true,
                    fixed: true,
                    im: false,
                    at_rest: false,
                    noptr: false,
                }),
            );
            for (at, _) in src.match_indices("d[") {
                elision.element_keys.insert(at as u32 + 1, (0, 3));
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
        String::from_utf8(compile_module(&m, opts).expect("compiles")).expect("UTF-8 IR")
    };
    let with = ir(true);
    let f = body(&with, "__pick").join("\n");
    assert!(
        !f.contains("js_array_alloc") && !f.contains("perry_array_read_cold_shared"),
        "scalar-replaced\n{f}"
    );
    // The tier would mask the local's word to a pointer and load behind a
    // header; the read stays the scalar slots' own.
    assert_eq!(with, ir(false), "the rep changes nothing\n{f}");
}

// ---- PR-C3: a field read as the receiver, and the in-floor field read call ----

const FIELD_SRC: &str = "export class Board {\n\
  board: number[] = [];\n\
  at(sq: number): number { return this.board[sq] ?? 0; }\n\
  inFloor(): number { return this.at(5); }\n\
  outside(): number { return this.at(200); }\n\
  direct(m: number): number { return this.board[m & 127]; }\n\
}\n";

/// A growable board: dense below 128, storage that may move.
const GROWABLE: FactsArrRep = FactsArrRep {
    elem: FactsElemRep::F64,
    floor: 128,
    dense: true,
    fixed: false,
    im: false,
    at_rest: false,
    noptr: false,
};

/// IR of `FIELD_SRC` with `this` a `Board` in every method, `board` of
/// representation `rep`, both `this.at(...)` calls field read calls, and
/// `inFloor`'s call in the floor when `in_floor`.
fn field_ir(rep: FactsRep, in_floor: bool) -> String {
    use crate::codegen::{FactsClass, FactsField, FactsFieldReadCall, FactsRecv};
    let m = lower(FIELD_SRC);
    let class = m.classes.iter().find(|c| c.name == "Board").expect("Board");
    let mut elision = ElisionFacts::default();
    for f in &class.methods {
        elision.this_of.insert(
            f.id,
            FactsRecv {
                class_ids: vec![class.id],
                nullable: false,
                checked: false,
            },
        );
    }
    elision.classes.insert(
        class.id,
        FactsClass {
            absent: Vec::new(),
            display: class.name.clone(),
            fixed_layout: true,
            fields: vec![FactsField {
                key: "board".into(),
                slot: 0,
                readonly: true,
                kind_mask: 0x80,
                ta_stable: false,
                ta_kind: None,
                declared: false,
                reserved: false,
                adds_past_hole: false,
                cedes_slot: false,
                fns: Vec::new(),
                classes: Vec::new(),
                nullable: false,
                rep,
                rest: false,
            }],
        },
    );
    // SWC offsets are 1-based.
    let at = |text: &str| FIELD_SRC.find(text).expect(text) as u32 + 1;
    let read = FactsFieldReadCall {
        field: "board".into(),
        index_arg: 0,
        default: Some(0f64.to_bits()),
        element_offset: at("this.board[sq]"),
        field_offset: at("board[sq]"),
        in_floor: None,
        rest: None,
    };
    // A method call's site is its member token.
    let inside = at("at(5)");
    let outside = at("at(200)");
    elision.field_read_calls.insert(
        inside,
        FactsFieldReadCall {
            in_floor: in_floor.then_some(128),
            ..read.clone()
        },
    );
    elision.field_read_calls.insert(outside, read);
    elision.call_arg_ranges.insert(inside, vec![Some((5, 5))]);
    elision
        .call_arg_ranges
        .insert(outside, vec![Some((200, 200))]);
    // The body's own read joins every caller's key; the direct read has
    // its own.
    elision.element_keys.insert(at("this.board[sq]"), (5, 200));
    elision
        .element_keys
        .insert(at("this.board[m & 127]"), (0, 127));
    let opts = CompileOptions {
        emit_ir_only: true,
        program_layouts: Arc::new(crate::layout_families::compute(
            [("pa.ts", &m)],
            true,
            &Default::default(),
        )),
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

/// The capacity bound of a read outside the floor: the tier's, or the
/// rep-keyed default read's (`rep_default`, the helper's `a[k] ?? 0`).
fn capacity_bound(ir: &str) -> bool {
    ir.contains("arep.inside") || ir.contains("arep.default.inside")
}

#[test]
fn an_in_floor_field_read_call_is_the_field_load_and_the_slot_load() {
    let ir = field_ir(FactsRep::Arr(GROWABLE), true);
    let f = body(&ir, "inFloor").join("\n");
    assert!(!f.contains(".guard.prefix"), "no guarded tier\n{f}");
    assert!(!capacity_bound(&f), "no bound\n{f}");
    assert!(!f.contains("arep.own"), "no hole test\n{f}");
    assert!(!f.contains("arep.number"), "no number test\n{f}");
    // Growable storage: exactly the forwarding test stays, with its cold
    // read.
    assert!(forwarding_test(&f), "{f}");
    assert_eq!(
        f.lines().filter(|l| l.starts_with("arep.live")).count(),
        1,
        "{f}"
    );
    assert!(
        f.lines()
            .any(|l| l.contains("add i64") && l.trim_end().ends_with(", 24")),
        "front-offset address\n{f}"
    );
    // Fixed storage: one load, no test and no cold arm.
    let ir = field_ir(FactsRep::Arr(BOARD), true);
    let f = body(&ir, "inFloor").join("\n");
    assert!(!f.contains("arep."), "{f}");
    assert!(!f.contains("perry_array_read_cold_shared"), "{f}");
    assert!(!forwarding_test(&f), "{f}");
}

#[test]
fn a_field_read_call_outside_the_floor_keeps_its_bound_and_its_default() {
    let ir = field_ir(FactsRep::Arr(GROWABLE), true);
    let f = body(&ir, "outside").join("\n");
    assert!(
        !f.contains(".guard.prefix"),
        "the tier, not the guards\n{f}"
    );
    assert!(capacity_bound(&f), "the capacity bound\n{f}");
    assert!(forwarding_test(&f), "{f}");
    assert!(f.contains("perry_array_read_cold_shared"), "{f}");
    // Without the call's own floor, the in-floor call is the same read.
    let ir = field_ir(FactsRep::Arr(GROWABLE), false);
    let f = body(&ir, "inFloor").join("\n");
    assert!(capacity_bound(&f), "{f}");
}

#[test]
fn a_direct_read_of_an_arr_field_takes_the_tier() {
    let ir = field_ir(FactsRep::Arr(GROWABLE), false);
    let f = body(&ir, "direct").join("\n");
    assert!(!f.contains(".guard.prefix"), "no guarded tier\n{f}");
    assert!(forwarding_test(&f), "{f}");
    assert!(!capacity_bound(&f), "in the floor by its own key\n{f}");
}

#[test]
fn a_boxed_field_keeps_every_read_as_it_was() {
    let boxed = field_ir(FactsRep::Boxed, true);
    assert!(!boxed.contains("arep."), "{boxed}");
    // The call's floor alone changes nothing: the field read is not `Arr`.
    assert_eq!(boxed, field_ir(FactsRep::Boxed, false));
}

#[test]
fn the_array_rep_join_says_what_both_say() {
    let a = FactsArrRep {
        elem: FactsElemRep::I32,
        floor: 128,
        dense: true,
        fixed: true,
        im: false,
        at_rest: false,
        noptr: false,
    };
    let b = FactsArrRep {
        elem: FactsElemRep::F64,
        floor: 8,
        dense: true,
        fixed: false,
        im: false,
        at_rest: false,
        noptr: false,
    };
    let j = FactsArrRep::join(a, b);
    assert_eq!(
        (j.elem, j.floor, j.dense, j.fixed),
        (FactsElemRep::F64, 8, true, false)
    );
    assert_eq!(FactsArrRep::join(a, b), FactsArrRep::join(b, a));
    assert_eq!(FactsArrRep::join(a, a), a);
    let holey = FactsArrRep {
        dense: false,
        elem: FactsElemRep::Boxed,
        ..a
    };
    let j = FactsArrRep::join(a, holey);
    assert_eq!((j.elem, j.dense), (FactsElemRep::Boxed, false));
}

/// ELEM4: an erased receiver (`any`, as every three.js local is: `const te
/// = this.elements`) the facts give `Arr(rep)` reads and stores through the
/// rep tier, as a typed one does: the facts' rep proves every value it holds
/// an Array of that rep, whatever its static type.
const ANY_SRC: &str = "export function rd(a: any): number { return a[3] * 2; }\n\
                       export function wr(a: any, v: number): number { a[3] = v * 2; return 0; }\n";

fn any_ir(rep: Option<FactsArrRep>) -> String {
    let m = lower(ANY_SRC);
    let mut elision = ElisionFacts::default();
    if let Some(rep) = rep {
        for f in &m.functions {
            elision
                .local_reps
                .insert(f.params[0].id, FactsRep::Arr(rep));
        }
    }
    for (i, _) in ANY_SRC.match_indices("a[3]") {
        elision.number_element_reads.insert(i as u32 + 1, false);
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

fn generic_element_call(b: &str) -> bool {
    [
        "@js_packed_arraylike_index_get(",
        "@js_dyn_index_get",
        "@js_dyn_index_set",
        "@js_typed_feedback",
    ]
    .iter()
    .any(|c| b.contains(c))
}

#[test]
fn an_erased_receiver_with_an_arr_rep_takes_the_tier() {
    let ir = any_ir(Some(BOARD));
    let rd = body(&ir, "__rd").join("\n");
    assert!(!generic_element_call(&rd), "{rd}");
    // The store's hit is the raw slot store; only its miss arm keeps the
    // site's exact runtime-key store (`index_set_rep`).
    let wr = body(&ir, "__wr").join("\n");
    assert!(
        !wr.contains("@js_dyn_index_set") && wr.contains("store double"),
        "{wr}"
    );
}

#[test]
fn an_erased_receiver_without_a_rep_keeps_the_generic_access() {
    let ir = any_ir(None);
    for name in ["__rd", "__wr"] {
        let b = body(&ir, name).join("\n");
        assert!(generic_element_call(&b), "{name}\n{b}");
    }
}

#[test]
fn a_kept_read_of_a_holey_array_keeps_its_capacity_bound() {
    // The key is below the length, which a holey Array's store may not
    // reach (`new Array(k)` past the dense bound): the slot needs
    // `idx <u capacity`. A hole-free Array's length never passes its store.
    let rep = FactsArrRep {
        elem: FactsElemRep::F64,
        floor: 0,
        dense: false,
        fixed: false,
        im: false,
        at_rest: false,
        noptr: false,
    };
    let holey = rep_ir_kept(rep, None, false, Some(false));
    let f = body(&holey, "__at").join("\n");
    assert!(f.contains("arep.inside"), "capacity bound\n{f}");
    let present = rep_ir_kept(rep, None, false, Some(true));
    let f = body(&present, "__at").join("\n");
    assert!(!f.contains("arep.inside"), "no bound\n{f}");
}

/// R-HEAL: a parameter grown by a callee, read in a loop (`plain`); the same
/// reads through a boxed binding (`boxed`) and a captured one (`captured`).
const HEAL_SRC: &str = "export function plain(a: number[]): number { let s = 0; for (let i = 0; i < a.length; i++) { s += a[i & 255]; } return s; }\n\
                        export function boxed(a: number[]): number { const f = () => { a = [1]; }; f(); return a.length + a[1 & 255]; }\n\
                        export function captured(a: number[]): number { const f = () => a.length + a[0 & 255]; return f(); }\n";

fn heal_ir(rep: FactsArrRep) -> String {
    param_ir(HEAL_SRC, rep)
}

/// The IR of `src`, where every function's first parameter is an Array `rep`.
fn param_ir(src: &str, rep: FactsArrRep) -> String {
    let m = lower(src);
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
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

const HEAL_GROWABLE: FactsArrRep = FactsArrRep {
    elem: FactsElemRep::F64,
    floor: 0,
    dense: false,
    fixed: false,
    im: false,
    at_rest: false,
    noptr: false,
};

#[test]
fn a_forwarded_parameter_heals_its_own_slot_on_the_cold_arm() {
    let ir = heal_ir(HEAL_GROWABLE);
    let f = body(&ir, "__plain").join("\n");
    assert!(forwarding_test(&f), "forwarding test\n{f}");
    // The length's cold arm resolves the stub and reads the live head.
    assert!(f.contains("alen.healed"), "length heal\n{f}");
    // The element's forwarded edge heals before its cold read.
    assert!(f.contains("arep.heal"), "element heal\n{f}");
    assert!(f.contains("call i64 @js_array_forwarded_head("), "{f}");
    // The slot takes the live head only while it still holds the stub.
    assert!(
        f.lines()
            .any(|l| l.contains("select i1") && l.contains("double")),
        "{f}"
    );
    // The generic length read stays for a head the resolver declines.
    assert!(f.contains("@js_value_length_property_f64("), "{f}");
}

#[test]
fn an_unmoved_array_has_no_heal() {
    let rep = FactsArrRep {
        fixed: true,
        ..HEAL_GROWABLE
    };
    let ir = heal_ir(rep);
    assert!(!ir.contains("call i64 @js_array_forwarded_head("), "{ir}");
}

/// R-HEAL-HOLDER: the holders HEAL1 left on the generic arm. A module
/// global (`viaGlobal`), a boxed binding (`boxed`), a capture read and
/// written in a closure (`captured`, `capturedWrite`), a class field read
/// through `this` (`Bag.len`), and a holder passed on to a call (`passOn`).
const HOLDER_SRC: &str = "const g: number[] = [1, 2, 3];\n\
    export function viaGlobal(): number { return g.length + g[1 & 255]; }\n\
    export function boxed(a: number[]): number { const f = () => { a = [1]; }; f(); return a.length + a[1 & 255]; }\n\
    export function captured(a: number[]): number { const f = () => a.length + a[0 & 255]; return f(); }\n\
    export function capturedWrite(a: number[]): number { const f = () => { a[0 & 255] = 2; }; f(); return 0; }\n\
    function peek(x: number[]): number { return 0; }\n\
    export function passOn(a: number[]): number { return peek(a); }\n\
    export class Bag { items: number[]; constructor() { this.items = [1]; } len(): number { return this.items.length + this.items[1 & 255]; } }\n";

/// The IR whose `Bag.len` heal emits the `heal_field` barrier.
pub(in crate::expr) fn heal_field_ir() -> String {
    holder_ir(HEAL_GROWABLE, false)
}

fn holder_ir(rep: FactsArrRep, thread_agents: bool) -> String {
    use crate::codegen::{FactsClass, FactsField, FactsRecv};
    let m = lower(HOLDER_SRC);
    let mut elision = ElisionFacts::default();
    for f in &m.functions {
        if let Some(p) = f.params.first() {
            elision.local_reps.insert(p.id, FactsRep::Arr(rep));
        }
    }
    for s in &m.init {
        if let perry_hir::Stmt::Let { id, name, .. } = s
            && name == "g"
        {
            elision.local_reps.insert(*id, FactsRep::Arr(rep));
        }
    }
    let class = m.classes.iter().find(|c| c.name == "Bag").expect("Bag");
    for f in &class.methods {
        elision.this_of.insert(
            f.id,
            FactsRecv {
                class_ids: vec![class.id],
                nullable: false,
                checked: false,
            },
        );
    }
    elision.classes.insert(
        class.id,
        FactsClass {
            absent: Vec::new(),
            display: class.name.clone(),
            fixed_layout: true,
            fields: vec![FactsField {
                key: "items".into(),
                slot: 0,
                readonly: false,
                kind_mask: 0x80,
                ta_stable: false,
                ta_kind: None,
                declared: false,
                reserved: false,
                adds_past_hole: false,
                cedes_slot: false,
                fns: Vec::new(),
                classes: Vec::new(),
                nullable: false,
                rep: FactsRep::Arr(rep),
                rest: false,
            }],
        },
    );
    let opts = CompileOptions {
        emit_ir_only: true,
        program_has_thread_agents: thread_agents,
        program_layouts: Arc::new(crate::layout_families::compute(
            [("pa.ts", &m)],
            true,
            &Default::default(),
        )),
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

/// The lines of every `heal.store` block of `ir` (the heap homes' store).
fn heal_stores(ir: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for l in ir.lines() {
        let label = !l.starts_with(' ') && l.trim_end().ends_with(':');
        if label || l.starts_with('}') {
            if let Some(b) = cur.take() {
                out.push(b);
            }
            if label && l.starts_with("heal.store") {
                cur = Some(String::new());
            }
            continue;
        }
        if let Some(b) = cur.as_mut() {
            b.push_str(l);
            b.push('\n');
        }
    }
    out
}

#[test]
fn a_forwarded_module_global_heals_its_root_cell() {
    let ir = holder_ir(HEAL_GROWABLE, false);
    let f = body(&ir, "viaGlobal").join("\n");
    assert!(f.contains("alen.healed"), "length heal\n{f}");
    assert!(f.contains("arep.heal"), "element heal\n{f}");
    assert!(f.contains("call i64 @js_array_forwarded_head("), "{f}");
    // The root cell takes the head only while it still holds the stub: a
    // select, then the root store (no barrier).
    assert!(
        f.lines()
            .any(|l| l.contains("store double") && l.contains("@perry_global")),
        "{f}"
    );
    assert!(!f.contains("heal.store"), "a root needs no branch\n{f}");
}

#[test]
fn module_globals_shared_with_thread_agents_are_never_healed() {
    let ir = holder_ir(HEAL_GROWABLE, true);
    let f = body(&ir, "viaGlobal").join("\n");
    assert!(!f.contains("call i64 @js_array_forwarded_head("), "{f}");
}

#[test]
fn heap_holders_heal_with_their_own_barriered_store_on_a_branch() {
    let ir = holder_ir(HEAL_GROWABLE, false);
    let stores = heal_stores(&ir);
    // Every heap heal compares first: the store block is a branch target.
    assert!(!stores.is_empty(), "{ir}");
    // The capture (read and written in a closure) heals through the
    // runtime capture setter, which owns the slot barrier.
    assert!(
        stores
            .iter()
            .any(|b| b.contains("@js_closure_set_capture_bits(")),
        "capture heal\n{ir}"
    );
    // The field heals with the proven field store's barrier.
    let len = body(&ir, "len").join("\n");
    assert!(
        len.contains("alen.healed") && len.contains("arep.heal"),
        "{len}"
    );
    assert!(len.contains("heal_field"), "field barrier\n{len}");
    // The boxed binding heals through its cell (box or scope slot).
    let boxed = body(&ir, "__boxed").join("\n");
    assert!(boxed.contains("heal.store"), "{boxed}");
    // Nothing but GC leaves runs between the resolve and a heap store.
    for b in &stores {
        // (An inline-asm `gc-leaf-function` marker is the root-reload
        // pass's own, not a call.)
        for l in b
            .lines()
            .filter(|l| l.contains(" call ") && !l.contains("\"gc-leaf-function\""))
        {
            assert!(
                [
                    "@js_closure_set_capture_bits(",
                    "@js_closure_get_capture_bits(",
                    "@js_box_set_bits(",
                    "@js_box_get_bits(",
                ]
                .iter()
                .any(|c| l.contains(c)),
                "only leaves in a heal store: {l}\n{b}"
            );
        }
    }
}

/// The lines of every heap heal arm of `ir`: from the resolver call to the
/// arm's `heal.done` label (frame and root homes select and have none).
fn heap_heal_windows(ir: &str) -> Vec<String> {
    let lines: Vec<&str> = ir.lines().collect();
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if !l.contains("call i64 @js_array_forwarded_head(") {
            continue;
        }
        let rest = &lines[i..];
        let end = rest
            .iter()
            .position(|l| l.starts_with("heal.done") || l.starts_with('}'));
        if let Some(end) = end.filter(|&e| rest[e].starts_with("heal.done")) {
            out.push(rest[..end].join("\n"));
        }
    }
    out
}

/// GC review of R-HEAL-HOLDER: between the resolve and the store a heap heal
/// calls only GC leaves by the callees' shape. The resolver never
/// materializes (`js_array_forwarded_head`, not `js_array_live_head`), and the
/// holder's word is reloaded without a TDZ test (no checked box reader, no
/// scope-slot TDZ arm, both of which allocate and throw).
#[test]
fn a_heap_heal_resolves_and_reloads_with_leaves_only() {
    let ir = holder_ir(HEAL_GROWABLE, false);
    let windows = heap_heal_windows(&ir);
    assert!(windows.len() >= 3, "boxed, capture and field heals\n{ir}");
    for w in &windows {
        for bad in ["@js_array_live_head(", "@js_box_get_bits", "scope_slot.tdz"] {
            assert!(!w.contains(bad), "{bad} in a heal arm\n{w}");
        }
    }
    assert!(!ir.contains("call i64 @js_array_live_head("), "{ir}");
}

/// GC review of R-HEAL-HOLDER: a field heal lowers its holder object and the
/// slot address once; the load and the barriered store share them.
#[test]
fn a_field_heal_lowers_its_holder_once() {
    let ir = holder_ir(HEAL_GROWABLE, false);
    let len = body(&ir, "len").join("\n");
    let windows: Vec<String> = heap_heal_windows(&len)
        .into_iter()
        .filter(|w| w.contains("heal_field"))
        .collect();
    assert!(!windows.is_empty(), "{len}");
    for w in &windows {
        // The holder's word is read through the slot pointer, and the
        // store's barrier address is that same pointer: one derivation.
        let slot_ptr = w
            .lines()
            .filter(|l| !l.contains(".xnr = load i64, ptr "))
            .filter_map(|l| l.split_once("= load i64, ptr "))
            .map(|(_, p)| p.trim().to_string())
            .next_back()
            .expect("the holder's word is loaded");
        assert!(
            w.contains(&format!("ptrtoint ptr {slot_ptr} to i64")),
            "the store's address is the loaded slot {slot_ptr}\n{w}"
        );
    }
    // The store block derives nothing again: no second holder lowering, no
    // second slot address.
    let field_stores: Vec<String> = heal_stores(&len)
        .into_iter()
        .filter(|b| b.contains("ptrtoint"))
        .collect();
    assert!(!field_stores.is_empty(), "{len}");
    for b in &field_stores {
        assert!(
            !b.contains("getelementptr"),
            "the store re-derives its slot\n{b}"
        );
    }
}

#[test]
fn a_forwarded_capture_write_heals_before_the_exact_store() {
    let ir = holder_ir(HEAL_GROWABLE, false);
    assert!(ir.contains("arep.set.heal"), "{ir}");
}

#[test]
fn a_holder_passed_on_heals_before_the_call() {
    let ir = holder_ir(HEAL_GROWABLE, false);
    let f = body(&ir, "__passOn").join("\n");
    assert!(f.contains("harg.heal"), "{f}");
    assert!(forwarding_test(&f), "{f}");
}

#[test]
fn unmoved_holders_have_no_heal() {
    let rep = FactsArrRep {
        fixed: true,
        ..HEAL_GROWABLE
    };
    let ir = holder_ir(rep, false);
    assert!(!ir.contains("call i64 @js_array_forwarded_head("), "{ir}");
    assert!(!ir.contains("harg.heal"), "{ir}");
    assert!(heal_stores(&ir).is_empty(), "{ir}");
}

/// The basic blocks of one function body: label -> its lines.
fn blocks_of<'a>(f: &[&'a str]) -> Vec<(String, Vec<&'a str>)> {
    let mut out: Vec<(String, Vec<&str>)> = vec![("entry".to_string(), Vec::new())];
    for l in f.iter().skip(1) {
        if let Some(label) = l
            .strip_suffix(':')
            .filter(|s| !s.starts_with(char::is_whitespace))
        {
            out.push((label.to_string(), Vec::new()));
        } else if let Some(b) = out.last_mut() {
            b.1.push(l);
        }
    }
    out
}

fn names_value(line: &str, name: &str) -> bool {
    let key = format!("%{name}");
    line.match_indices(&key).any(|(i, _)| {
        !line[i + key.len()..]
            .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    })
}

fn defined_value(line: &str) -> Option<String> {
    let (lhs, _) = line.trim().split_once(" = ")?;
    lhs.strip_prefix('%').map(str::to_string)
}

fn branch_targets(lines: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for l in lines {
        for part in l.split("label %").skip(1) {
            let end = part
                .find(|c: char| c == ',' || c.is_whitespace())
                .unwrap_or(part.len());
            out.push(part[..end].to_string());
        }
    }
    out
}

/// R-NOPOLL-HEAL: the nopoll fast copy reads a healed array binding from its
/// slot, never from the value the split loaded before the heal. No value
/// defined in the split block's heal chain (the slot load and its tag test)
/// or in a `nopoll.heal*` block is named inside the blocks of the fast copy,
/// and the copy re-loads the slot the heal stores into.
#[test]
fn the_nopoll_fast_copy_reads_the_healed_slot_not_the_pre_heal_value() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = heal_ir(HEAL_GROWABLE);
    let f = body(&ir, "__plain");
    let blocks = blocks_of(&f);
    let at = |label: &str| {
        blocks
            .iter()
            .position(|(l, _)| l.starts_with(label))
            .unwrap_or_else(|| panic!("{label}\n{}", f.join("\n")))
    };
    let split = blocks
        .iter()
        .position(|(_, ls)| ls.iter().any(|l| l.contains("label %nopoll.heal.test")))
        .expect("a heal at the split");
    let last_store = blocks[split]
        .1
        .iter()
        .rposition(|l| l.trim_start().starts_with("store "))
        .unwrap_or(0);
    let mut stale: Vec<String> = blocks[split].1[last_store..]
        .iter()
        .filter_map(|l| defined_value(l))
        .collect();
    for (label, ls) in &blocks {
        if label.starts_with("nopoll.heal") {
            stale.extend(ls.iter().filter_map(|l| defined_value(l)));
        }
    }
    assert!(
        stale.len() > 4,
        "the pre-heal chain is found\n{}",
        f.join("\n")
    );
    let heal = blocks
        .iter()
        .position(|(l, _)| l.starts_with("nopoll.heal.") && !l.starts_with("nopoll.heal.test"))
        .expect("the heal block");
    let slot = blocks[heal]
        .1
        .iter()
        .rev()
        .find(|l| l.trim_start().starts_with("store double "))
        .and_then(|l| l.rsplit("ptr ").next())
        .expect("the heal stores into the slot")
        .trim()
        .to_string();
    // The fast copy: reachable from nopoll.fast, not through generic or join.
    let mut seen = std::collections::BTreeSet::new();
    let mut work = vec![blocks[at("nopoll.fast")].0.clone()];
    while let Some(b) = work.pop() {
        if b.starts_with("nopoll.generic")
            || b.starts_with("nopoll.join")
            || !seen.insert(b.clone())
        {
            continue;
        }
        let i = blocks.iter().position(|(l, _)| *l == b).expect("block");
        work.extend(branch_targets(&blocks[i].1));
    }
    assert!(seen.len() > 3, "the fast copy has blocks: {seen:?}");
    let mut reloads = false;
    for (label, ls) in &blocks {
        if !seen.contains(label) {
            continue;
        }
        for l in ls {
            for s in &stale {
                assert!(
                    !names_value(l, s),
                    "fast copy block {label} uses the pre-heal value %{s}\n{l}"
                );
            }
            reloads |= l.contains("= load double, ptr ") && l.ends_with(&slot);
        }
    }
    assert!(reloads, "the fast copy re-loads {slot}\n{}", f.join("\n"));
}

/// The function that holds the loop of the source function `name`: its
/// `$sig` variant, else `$generic`, else the plain one; no wrapper.
fn loop_body<'a>(ir: &'a str, name: &str) -> Vec<&'a str> {
    let head = ["$sig(", "$generic(", "("]
        .iter()
        .map(|variant| format!("{name}{variant}"))
        .find_map(|key| {
            ir.lines()
                .find(|l| l.starts_with("define") && l.contains("@perry_fn_") && l.contains(&key))
        })
        .unwrap_or_else(|| panic!("{name} defined\n{ir}"));
    ir.lines()
        .skip_while(|l| *l != head)
        .take_while(|l| *l != "}")
        .collect()
}

/// The blocks a split's `from` copy reaches without passing through the
/// other copy or the join.
fn copy_blocks<'a>(f: &[&'a str], from: &str) -> Vec<(String, Vec<&'a str>)> {
    let blocks = blocks_of(f);
    let mut seen = std::collections::BTreeSet::new();
    let mut work: Vec<String> = blocks
        .iter()
        .map(|(l, _)| l.clone())
        .filter(|l| l.starts_with(&format!("{from}.")))
        .collect();
    assert_eq!(work.len(), 1, "one {from}\n{}", f.join("\n"));
    while let Some(b) = work.pop() {
        let other = ["nopoll.generic.", "nopoll.fast.", "nopoll.join."]
            .iter()
            .any(|p| b.starts_with(p) && !b.starts_with(&format!("{from}.")));
        if other || !seen.insert(b.clone()) {
            continue;
        }
        let (_, lines) = blocks.iter().find(|(l, _)| *l == b).expect("block");
        work.extend(branch_targets(lines));
    }
    blocks
        .into_iter()
        .filter(|(l, _)| seen.contains(l))
        .collect()
}

/// The calls in `blocks`, without LLVM's intrinsics, inline asm and the
/// module's own index helper, which LLVM inlines.
fn real_calls<'a>(blocks: &[(String, Vec<&'a str>)]) -> Vec<&'a str> {
    blocks
        .iter()
        .flat_map(|(_, lines)| lines.iter().copied())
        .filter(|l| {
            (l.contains("call ") || l.contains("invoke "))
                && !l.contains("@llvm.")
                && !l.contains(" asm ")
                && !l.contains("@perry_array_index_normalize_i32(")
        })
        .collect()
}

/// Is a call-free copy entered? (A discarded one keeps its label.)
fn has_copy(f: &[&str]) -> bool {
    branch_targets(f)
        .iter()
        .any(|t| t.starts_with("nopoll.fast."))
}

/// On a scan target a loop that reads a plain Array whose storage may move
/// has the call-free copy, entered through the heal. The copy holds no call,
/// so no collection can start while it runs: it may keep nothing but an
/// element address of the Array. The same search finds the ordinary copy's
/// calls (the control).
#[test]
fn an_array_loop_has_a_call_free_copy_on_a_scan_target() {
    let _scan = crate::codegen::helpers::NativeRootsPin::scan();
    let ir = heal_ir(HEAL_GROWABLE);
    let f = loop_body(&ir, "__plain");
    let text = f.join("\n");
    let fast = copy_blocks(&f, "nopoll.fast");
    assert!(fast.len() > 3, "the copy is entered and loops\n{text}");
    assert_eq!(real_calls(&fast), Vec::<&str>::new(), "{text}");
    let generic = copy_blocks(&f, "nopoll.generic");
    assert!(
        real_calls(&generic)
            .iter()
            .any(|l| l.contains("@js_array_forwarded_head(")),
        "control: the ordinary copy calls\n{text}"
    );
    // The entry heals the binding; the copy is reached only from there.
    let into_fast: Vec<String> = blocks_of(&f)
        .into_iter()
        .filter(|(_, ls)| {
            branch_targets(ls)
                .iter()
                .any(|t| t.starts_with("nopoll.fast."))
        })
        .map(|(l, _)| l)
        .collect();
    assert!(
        into_fast.len() == 1 && into_fast[0].starts_with("nopoll.healed."),
        "{into_fast:?}\n{text}"
    );
    // The copy tests no forwarded bit.
    let tests = |blocks: &[(String, Vec<&str>)]| {
        blocks.iter().any(|(_, ls)| forwarding_test(&ls.join("\n")))
    };
    assert!(!tests(&fast), "{text}");
    assert!(tests(&generic), "control\n{text}");
}

/// An Array whose storage never moves has no forwarded test, so nothing asks
/// for the copy on a scan target.
#[test]
fn an_unmoved_array_has_no_copy_on_a_scan_target() {
    let _scan = crate::codegen::helpers::NativeRootsPin::scan();
    let rep = FactsArrRep {
        fixed: true,
        ..HEAL_GROWABLE
    };
    assert!(has_copy(&loop_body(&heal_ir(HEAL_GROWABLE), "__plain")));
    assert!(!has_copy(&loop_body(&heal_ir(rep), "__plain")));
}

/// A body that may grow or replace the Array has no copy: `push`, and an
/// assignment to the binding. `plain` beside them has one (the control).
#[test]
fn a_loop_that_grows_or_replaces_its_array_has_no_copy() {
    let _scan = crate::codegen::helpers::NativeRootsPin::scan();
    let ir = param_ir(
        "export function plain(a: number[], n: number): number { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 255]; } return s; }\n\
         export function grows(a: number[], n: number): number { let s = 0; for (let i = 0; i < n; i++) { a.push(i); s += a[i & 255]; } return s; }\n\
         export function replaced(a: number[], n: number, b: number[]): number { while (a[0 & 255] < n) a = b; return a.length; }\n",
        HEAL_GROWABLE,
    );
    assert!(has_copy(&loop_body(&ir, "__plain")), "control\n{ir}");
    for name in ["__grows", "__replaced"] {
        let f = loop_body(&ir, name);
        assert!(!has_copy(&f), "{}", f.join("\n"));
    }
}

/// A call in the body that the source does not show (`o.x` may run a getter,
/// which may grow the Array) leaves the copy for the ordinary one: no block
/// the copy reaches holds it.
#[test]
fn a_call_in_the_body_leaves_the_copy_on_a_scan_target() {
    let _scan = crate::codegen::helpers::NativeRootsPin::scan();
    let ir = param_ir(
        "export function getter(a: number[], n: number, o: any): number { let s = 0; for (let i = 0; i < n; i++) { s = a[i & 255] + o.x; } return s; }\n",
        HEAL_GROWABLE,
    );
    let f = loop_body(&ir, "__getter");
    let text = f.join("\n");
    assert!(has_copy(&f), "{text}");
    let fast = copy_blocks(&f, "nopoll.fast");
    assert_eq!(real_calls(&fast), Vec::<&str>::new(), "{text}");
    let generic = copy_blocks(&f, "nopoll.generic");
    assert!(!real_calls(&generic).is_empty(), "control\n{text}");
}

/// A `while` over an Array counts no stride on a scan target and reads no
/// arming word; on a polling target it does both (the control).
#[test]
fn an_array_while_copy_has_no_stride_on_a_scan_target() {
    const FIND: &str = "export function find(a: number[], k: number): number { let i = 0; while (a[i & 255] < k) i++; return i; }\n";
    let stride = |f: &[&str]| f.iter().any(|l| l.starts_with("nopoll.stride."));
    {
        let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
        let ir = param_ir(FIND, HEAL_GROWABLE);
        let f = loop_body(&ir, "__find");
        assert!(has_copy(&f) && stride(&f), "control\n{}", f.join("\n"));
    }
    let _scan = crate::codegen::helpers::NativeRootsPin::scan();
    let ir = param_ir(FIND, HEAL_GROWABLE);
    let f = loop_body(&ir, "__find");
    let text = f.join("\n");
    assert!(has_copy(&f) && !stride(&f), "{text}");
    assert!(!ir.contains("PERRY_GC_POLL_ARMED"), "{ir}");
    let fast = copy_blocks(&f, "nopoll.fast");
    assert_eq!(real_calls(&fast), Vec::<&str>::new(), "{text}");
}

/// The IR of `test`, where the array `SIZES` always holds 10 and 20.
fn constant_array_ir(statements: &str) -> String {
    let m = lower(&format!(
        "export function test(op: number): number {{ {statements} }}\n"
    ));
    let mut elision = ElisionFacts::default();
    perry_hir::tdz_check::for_each_module_stmt_list(&m, &mut |list| {
        for stmt in list {
            match stmt {
                perry_hir::Stmt::Let { id, name, .. } if name == "SIZES" => {
                    let numbers = [10.0f64, 20.0].map(f64::to_bits).to_vec();
                    elision.const_arrays.insert(*id, numbers);
                }
                _ => {}
            }
        }
    });
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8");
    body(&ir, "test").join("\n")
}

#[test]
fn a_constant_element_reads_its_array_only_where_the_read_can_throw() {
    let throwing = |ir: &str| ir.contains("@js_throw_reference_error_tdz(");
    let skipped = constant_array_ir(
        "switch (op) { case 0: const SIZES = [10, 20]; return 0; default: return SIZES[1]; }",
    );
    assert!(throwing(&skipped), "{skipped}");
    let declared = constant_array_ir("const SIZES = [10, 20]; return SIZES[1];");
    assert!(!throwing(&declared), "{declared}");
}
