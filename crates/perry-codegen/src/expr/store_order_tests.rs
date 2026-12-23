//! The order of an array element store: kind note, write barrier, layout
//! note, slot, length. Every call comes before the first write, and the block
//! that writes holds none. The order must not depend on the runtime's effects
//! table, so these tests compile with one that says nothing about the notes
//! and barriers.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsArrRep, FactsElemRep, FactsRep, ProgramFactsView};
use crate::{compile_module, CompileOptions};

const SRC: &str = "\
export function putAny(a: any, i: number, v: any): void { a[i] = v; }\n\
export function putArr(a: any[], i: number, v: any): void { a[i] = v; }\n\
export function putConst(a: any[], v: any): void { a[4] = v; }\n\
export function putNumber(a: any[], v: number): void { a[4] = v; }\n\
class Holder { items: any[] = []; }\n\
export function putField(h: Holder, i: number, v: any): void { h.items[i] = v; }\n\
export function appendLen(a: any[], v: any): void { a[a.length] = v; }\n\
export function pushAny(a: any[], v: any): void { a.push(v); }\n\
export function pushSum(a: any[], v: number, w: number): void { a.push(v + w); }\n\
export function pushFresh(v: any): any[] { const a: any[] = []; a.push(v); return a; }\n\
export function putRep(a: number[], i: number, v: number): void { a[i] = v; }\n\
export function putFlag(a: any[], i: number, v: number): void { a[i] = v > 1; }\n";

const LAYOUT_NOTES: [&str; 2] = ["@js_gc_note_slot_layout(", "@js_gc_note_slot_layout_aware("];
const OTHER_BOOKKEEPING: [&str; 6] = [
    "@js_array_note_numeric_write(",
    "@js_array_note_numeric_write_value(",
    "@js_write_barrier(",
    "@js_write_barrier_slot(",
    "@js_write_barrier_slot_validated_parent(",
    "@js_write_barrier_slot_array_element(",
];

fn is_bookkeeping(line: &str) -> bool {
    LAYOUT_NOTES
        .iter()
        .chain(&OTHER_BOOKKEEPING)
        .any(|c| line.contains(c))
}

/// Which bookkeeping calls can re-enter. A body with more than eight calling
/// blocks keeps its check at the entry, so the largest store is read once with
/// the notes and once with the barriers.
#[derive(Clone, Copy)]
enum Reenters {
    All,
    Notes,
    Barriers,
}

/// The unit tests' world with the push grow helper's real class and the
/// bookkeeping rows of `which`: a symbol without a row can re-enter.
fn table(which: Reenters) -> crate::gc_call_effects::GcEffects {
    let mut rows: String = include_str!("../gc_effects_test_world.tsv")
        .lines()
        .filter(|l| {
            let sym = l.split('\t').next().unwrap_or("");
            !(is_bookkeeping(&format!("@{sym}(")) || sym == "js_array_grow_for_push")
        })
        .map(|l| format!("{l}\n"))
        .collect();
    rows.push_str("js_array_grow_for_push\tAllocOnly\tno\n");
    for call in LAYOUT_NOTES.iter().chain(&OTHER_BOOKKEEPING) {
        let sym = call.trim_matches(['@', '(']);
        let barrier = sym.starts_with("js_write_barrier");
        let leaf = match which {
            Reenters::All => false,
            Reenters::Notes => barrier || sym == "js_array_note_numeric_write_value",
            Reenters::Barriers => !barrier,
        };
        if leaf {
            rows.push_str(&format!("{sym}\tLeaf\tno\n"));
        }
    }
    crate::gc_call_effects::table_from_rows(&rows)
}

fn ir(which: Reenters) -> String {
    let m = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(SRC, "so.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "so", "so.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    // `putRep` and `putFlag` take the rep-keyed store: their receivers are
    // proven arrays.
    let mut elision = ElisionFacts::default();
    for (name, elem) in [
        ("putRep", FactsElemRep::F64),
        ("putFlag", FactsElemRep::Boxed),
    ] {
        let f = m.functions.iter().find(|f| f.name == name).expect(name);
        elision.local_reps.insert(
            f.params[0].id,
            FactsRep::Arr(FactsArrRep {
                elem,
                floor: 0,
                dense: false,
                fixed: false,
                im: false,
                at_rest: false,
                noptr: false,
            }),
        );
    }
    let opts = CompileOptions {
        // A target that emits stack checks (`stack_guard_leaf_tests`).
        target: Some("aarch64-apple-darwin".into()),
        emit_ir_only: true,
        gc_effects: Arc::new(table(which)),
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).unwrap()
}

/// A function's blocks: label -> lines.
type Blocks = BTreeMap<String, Vec<String>>;

/// The blocks of every emitted body of `name` (its clones included).
fn bodies(ir: &str, name: &str) -> Vec<Blocks> {
    let mut all = Vec::new();
    let mut current: Option<(String, Blocks)> = None;
    for l in ir.lines() {
        if l.starts_with("define ") {
            let mine = ["(", "$"]
                .iter()
                .any(|end| l.contains(&format!("@perry_fn_so__{name}{end}")));
            current = mine.then(|| (String::from("<entry>"), Blocks::new()));
        } else if l == "}" {
            all.extend(current.take().map(|(_, blocks)| blocks));
        } else if let Some((label, blocks)) = &mut current {
            if !l.starts_with(' ') && l.trim_end().ends_with(':') {
                *label = l.trim_end().trim_end_matches(':').to_string();
            } else {
                blocks.entry(label.clone()).or_default().push(l.to_string());
            }
        }
    }
    all
}

/// Every block a path from the end of `from` can enter.
fn reachable(blocks: &Blocks, from: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![from.to_string()];
    while let Some(b) = todo.pop() {
        let Some(last) = blocks[&b].iter().rev().find(|l| l.contains("label %")) else {
            continue;
        };
        for t in last.split("label %").skip(1) {
            let t: String = t
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || "._$-".contains(*c))
                .collect();
            if blocks.contains_key(&t) && seen.insert(t.clone()) {
                todo.push(t);
            }
        }
    }
    seen
}

/// Does `line` write an array's slot or length: a `double` or an `i32`
/// through an address computed from the array's handle? (A local's slot is an
/// alloca or a global, never an `inttoptr`.)
fn is_array_write(all: &str, line: &str) -> bool {
    let l = line.trim_start();
    if !(l.starts_with("store double ") || l.starts_with("store i32 ")) {
        return false;
    }
    let ptr = l
        .split("ptr ")
        .nth(1)
        .unwrap_or("")
        .split([',', ' '])
        .next()
        .unwrap();
    all.contains(&format!("  {ptr} = inttoptr i64 "))
}

struct Seen {
    writes: usize,
    checked_bookkeeping: usize,
}

/// The rules, over every body of a function that holds one store.
fn check(ir: &str, name: &str, op: &str) -> Seen {
    let mut all = Seen {
        writes: 0,
        checked_bookkeeping: 0,
    };
    let mut taken = false;
    for blocks in bodies(ir, name) {
        taken |= blocks.keys().any(|l| l.starts_with(op));
        let seen = check_body(&blocks, name);
        all.writes += seen.writes;
        all.checked_bookkeeping += seen.checked_bookkeeping;
    }
    assert!(taken, "{name} does not take the `{op}` store:\n{ir}");
    all
}

fn check_body(blocks: &Blocks, name: &str) -> Seen {
    let text: String = blocks
        .iter()
        .map(|(l, b)| format!("{l}:\n{}\n", b.join("\n")))
        .collect();
    let is_check = |b: &str| b.starts_with("stack_guard.call");
    let mut seen = Seen {
        writes: 0,
        checked_bookkeeping: 0,
    };
    for (label, lines) in blocks {
        let writes = lines.iter().any(|l| is_array_write(&text, l));
        let layout_note = lines
            .iter()
            .any(|l| LAYOUT_NOTES.iter().any(|c| l.contains(c)));
        let next = reachable(blocks, label);
        if writes {
            seen.writes += 1;
            // The writing block holds no call (a check would go in front of
            // the whole block, between the layout note and the writes), and
            // it ends in a branch.
            for l in lines.iter().filter(|l| l.contains(" call ")) {
                assert!(
                    l.contains("@llvm.") || l.contains(" asm "),
                    "{name}: a call in the writing block {label}: {l}"
                );
            }
            assert!(
                lines.iter().any(|l| l.trim_start().starts_with("br ")),
                "{name}: the writing block {label} ends in a branch"
            );
            for b in &next {
                assert!(
                    !is_check(b),
                    "{name}: the stack check {b} comes after the write in {label}:\n{text}"
                );
                assert!(
                    !blocks[b].iter().any(|l| is_bookkeeping(l)),
                    "{name}: the bookkeeping in {b} comes after the write in {label}:\n{text}"
                );
            }
        }
        if layout_note {
            for b in &next {
                assert!(
                    !is_check(b),
                    "{name}: the stack check {b} comes after the layout note in {label}:\n{text}"
                );
                assert!(
                    !blocks[b].iter().any(|l| is_bookkeeping(l)),
                    "{name}: the bookkeeping in {b} comes after the layout note in {label}:\n{text}"
                );
            }
        }
        if is_check(label) {
            seen.checked_bookkeeping += next
                .iter()
                .filter(|b| blocks[*b].iter().any(|l| is_bookkeeping(l)))
                .count();
        }
    }
    seen
}

/// One store form: it is emitted, a stack check stands in front of its
/// bookkeeping, and the rules hold.
fn holds(which: Reenters, name: &str, op: &str) {
    let seen = check(&ir(which), name, op);
    assert!(seen.writes > 0, "{name}: no write found");
    assert!(
        seen.checked_bookkeeping > 0,
        "{name}: no stack check stands in front of a note or barrier, so the rules prove nothing"
    );
}

#[test]
fn the_guarded_store_makes_every_call_before_its_first_write() {
    holds(Reenters::All, "putAny", "dynarr.set.laynote.");
    holds(Reenters::All, "putArr", "idxset.runtime_key.laynote.");
    holds(Reenters::All, "putField", "dynarr.set.laynote.");
}

/// `a[4] = v` has two arms, in bounds and the extend at the length.
#[test]
fn the_in_bounds_arm_makes_every_call_before_its_first_write() {
    arm("idxset.inbounds");
}

#[test]
fn the_dense_extend_makes_every_call_before_its_first_write() {
    arm("idxset.extend");
}

/// The rules over the blocks of one arm of `a[4] = v`.
fn arm(stem: &str) {
    for which in [Reenters::Notes, Reenters::Barriers] {
        for name in ["putConst", "putNumber"] {
            let mut checked = 0;
            for mut blocks in bodies(&ir(which), name) {
                // The other arm is unreachable: cut the edges into it.
                blocks.retain(|l, _| {
                    let other = l.starts_with("idxset.inbounds") || l.starts_with("idxset.extend");
                    !other || l.starts_with(stem)
                });
                checked += check_body(&blocks, name).checked_bookkeeping;
            }
            assert!(checked > 0, "{name}: no check in front of `{stem}`");
        }
    }
}

#[test]
fn the_append_at_length_makes_every_call_before_its_first_write() {
    holds(Reenters::All, "appendLen", "append.fast.");
}

#[test]
fn a_dynamic_push_makes_every_call_before_its_first_write() {
    holds(
        Reenters::All,
        "pushAny",
        "apush.pointer_layout.bookkeeping.",
    );
}

#[test]
fn a_numeric_push_makes_every_call_before_its_first_write() {
    holds(Reenters::All, "pushSum", "apush.gc_bookkeeping.");
}

/// A push onto the body's own fresh array: its allocation keeps the check at
/// the entry, so only the order itself is asserted.
#[test]
fn a_push_onto_a_fresh_array_makes_every_call_before_its_first_write() {
    let seen = check(&ir(Reenters::All), "pushFresh", "apush.inbounds.");
    assert!(seen.writes > 0, "no write found");
}

/// The rep-keyed store (`index_set_rep`) admits only values and arrays that
/// owe no note and no barrier: its writes are followed by no call at all.
#[test]
fn a_rep_keyed_store_calls_nothing_after_its_first_write() {
    for name in ["putRep", "putFlag"] {
        let seen = check(&ir(Reenters::All), name, "arep.set.add");
        assert!(seen.writes > 0, "{name}: no write found");
    }
}
