//! R-REGION-INT-REP: a scalar the function holds in an integer slot enters an
//! indexed-owner region as that integer, is carried as it, and leaves as it.
//! The entry compares integers, and tests nothing a range already decides.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsRep, ProgramFactsView};
use crate::{compile_module, CompileOptions};
use perry_hir::Module;

const PATH: &str = r#"
export function path(costs: Uint8Array, sums: Uint32Array, at: number, lo: number, hi: number, d: number, seed: number): number {
  let length = 1;
  let distance = 0;
  let first = lo;
  let max = hi;
  let dist = d;
  let i = at;
  let best = seed;
  for (let len = first; len <= max; len++) {
    const trial = costs[len] + sums[i + len];
    if (trial < best) {
      best = trial;
      length = len;
      distance = dist;
    }
  }
  return best * 65536 + length * 256 + distance;
}
"#;

/// Every local of [`PATH`] the facts hold as an integer, inside int32.
const NARROW: [(&str, (i64, i64)); 6] = [
    ("length", (1, 258)),
    ("distance", (0, 32768)),
    ("first", (3, 259)),
    ("max", (0, 258)),
    ("dist", (1, 32768)),
    ("i", (0, 4096)),
];

fn lower(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "rep.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "rep", "rep.ts").expect("lowers")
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
    let m = lower(src);
    let mut elision = ElisionFacts::default();
    for (name, range) in locals {
        let id = let_id(&m, name);
        elision.number_inputs.insert(id);
        elision.local_reps.insert(id, FactsRep::I64);
        elision.int64_ranges.insert(id, *range);
    }
    let opts = CompileOptions {
        // The assertions read x86-64 IR: Apple arm64 converts to int32 in one
        // instruction and names the slow edge after another block.
        target: Some("x86_64-unknown-linux-gnu".into()),
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("compiles")).expect("UTF-8")
}

/// The own blocks of every region in `ir`, one text per function that has a
/// region: each `indexed.owner.<part>` whose part passes `keep`. The original
/// loop (`indexed.owner.slow`, `for.*`) is never among them, nor is
/// `indexed.owner.done`, where the code after the loop goes on.
fn regions(ir: &str, keep: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for function in ir.split("\ndefine ").skip(1) {
        if !function.contains("\nindexed.owner.fast") {
            continue;
        }
        let mut text = String::new();
        let mut inside = false;
        for line in function.lines().skip(1) {
            if !line.starts_with(' ') && line.ends_with(':') {
                inside = line.strip_prefix("indexed.owner.").is_some_and(|part| {
                    !part.starts_with("slow") && !part.starts_with("done") && keep(part)
                });
            } else if line == "}" {
                break;
            }
            if inside {
                text.push_str(line);
                text.push('\n');
            }
        }
        out.push(text);
    }
    assert!(!out.is_empty(), "a region:\n{ir}");
    out
}
fn whole(ir: &str) -> Vec<String> {
    regions(ir, |_| true)
}
fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}
/// The slots `text` stores a value of type `ty` into.
fn stored<'a>(text: &'a str, ty: &str) -> BTreeSet<&'a str> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("store ")?.strip_prefix(ty))
        .filter_map(|l| l.split(", ptr ").nth(1))
        .collect()
}
/// How many i64 values `text` compares with both ends of `0..=INT32_MAX` and
/// leaves for the original loop unless both hold.
fn extents_tested(text: &str) -> usize {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    lines
        .windows(4)
        .filter(|w| {
            let parts = (|| {
                let (low, value) = w[0].split_once(" = icmp sge i64 ")?;
                let (high, bound) = w[1].split_once(" = icmp sle i64 ")?;
                let (ok, both) = w[2].split_once(" = and i1 ")?;
                Some((low, value.strip_suffix(", 0")?, high, bound, ok, both))
            })();
            parts.is_some_and(|(low, value, high, bound, ok, both)| {
                bound == format!("{value}, 2147483647")
                    && both == format!("{low}, {high}")
                    && w[3].starts_with(&format!("br i1 {ok}, label %indexed.owner.admitted."))
                    && w[3].contains(", label %indexed.owner.slow.")
            })
        })
        .count()
}
/// In every region, `wide` has `more` of `needle` than `narrow`.
fn assert_more(wide: &[String], narrow: &[String], needle: &str, more: usize) {
    assert_eq!(wide.len(), narrow.len());
    for (w, n) in wide.iter().zip(narrow) {
        assert_eq!(
            count(w, needle),
            count(n, needle) + more,
            "`{needle}`:\n{w}"
        );
    }
}

#[test]
fn integer_locals_enter_are_carried_and_leave_as_integers() {
    let ir = ir(PATH, &NARROW);
    for r in whole(&ir) {
        // No scalar is rebuilt as a double and tested for integrality.
        for gone in ["fptosi", "sitofp i64", "fcmp oeq", "freeze"] {
            assert_eq!(count(&r, gone), 0, "`{gone}` in the region:\n{r}");
        }
        // Ranges inside 0..=INT32_MAX decide both extents and the leaf `i`.
        assert_eq!(count(&r, "2147483647"), 0, "no extent test:\n{r}");
    }
    // `length` and `distance` are i64 lanes at every write, at the entry and
    // in each copy of the loop; `best` is the one double lane.
    for r in regions(&ir, |part| !part.starts_with("exit")) {
        assert_eq!(stored(&r, "i64").len(), 2, "integer lanes:\n{r}");
        assert_eq!(stored(&r, "double").len(), 1, "one double lane:\n{r}");
    }
    // The exit moves both integers to their int32 slots.
    for exit in regions(&ir, |part| part.starts_with("exit")) {
        assert_eq!(count(&exit, "load i64"), 2, "{exit}");
        assert_eq!(count(&exit, "store i32"), 2, "{exit}");
        assert_eq!(count(&exit, "load double"), 1, "only `best`:\n{exit}");
    }
}

#[test]
fn locals_without_an_integer_slot_keep_the_double_entry() {
    for r in whole(&ir(PATH, &[])) {
        assert!(count(&r, "fcmp oeq") >= 2, "both extents are tested:\n{r}");
        assert!(count(&r, "fptosi") >= 2, "{r}");
    }
}

#[test]
fn an_extent_outside_its_window_is_compared_as_an_integer() {
    let narrow = whole(&ir(PATH, &NARROW));
    let with = |first: (i64, i64), max: (i64, i64)| {
        let mut locals = NARROW;
        locals[2].1 = first;
        locals[3].1 = max;
        whole(&ir(PATH, &locals))
    };
    // A start that may be negative, a bound that may pass INT32_MAX, both:
    // one test of the two ends for each, and never a double.
    for (first, max, tests) in [
        ((-5, 259), (0, 258), 1),
        ((3, 259), (0, 1 << 40), 1),
        ((-5, 259), (0, 1 << 40), 2),
        // `max + 1` is the extent: INT32_MAX itself is outside.
        ((3, 259), (0, i64::from(i32::MAX) - 1), 0),
        ((3, 259), (0, i64::from(i32::MAX)), 1),
        ((0, 259), (-1, 258), 0),
        ((-1, 259), (-2, 258), 2),
    ] {
        let wide = with(first, max);
        for r in &wide {
            for gone in ["fptosi", "sitofp i64", "fcmp oeq"] {
                assert_eq!(count(r, gone), 0, "`{gone}`:\n{r}");
            }
            assert_eq!(extents_tested(r), tests, "{first:?} {max:?}:\n{r}");
            assert_eq!(count(r, ", 2147483647"), tests, "{first:?} {max:?}:\n{r}");
        }
        assert_more(&wide, &narrow, "icmp sge i64", tests);
    }
}

#[test]
fn an_index_leaf_past_int32_is_compared_with_its_low_word() {
    let narrow = whole(&ir(PATH, &NARROW));
    for (range, tests) in [
        ((0, 1 << 40), 1),
        ((-(1 << 40), 0), 1),
        ((i64::from(i32::MIN), i64::from(i32::MAX)), 0),
    ] {
        let mut locals = NARROW;
        locals[5].1 = range;
        let wide = whole(&ir(PATH, &locals));
        assert_more(&wide, &narrow, "icmp eq i64", tests);
        for r in &wide {
            assert_eq!(count(r, "fcmp oeq"), 0, "{r}");
        }
    }
}

const MIX: &str = r#"
export function mix(bytes: Uint8Array, n: number, seed: number): number {
  let h = seed;
  if (n > 9) h = h + 4294967296;
  let last = n;
  for (let j = 0; j < last; j++) {
    h = (h ^ bytes[j]) & 1048575;
  }
  return h;
}
"#;

#[test]
fn a_bit_lane_the_slot_does_not_prove_takes_the_slots_integer() {
    // `h` is written as an int32, and its i64 slot may hold more: carried as
    // the i64 it is, the entry tests nothing of it.
    // The copy that resumes the loop at its own iteration starts at `j`, an
    // integer as well.
    let held = ir(
        MIX,
        &[("h", (0, 1 << 40)), ("last", (0, 4096)), ("j", (0, 4096))],
    );
    for r in regions(&held, |part| !part.starts_with("exit")) {
        for gone in ["fptosi", "sitofp", "fcmp", "toint32"] {
            assert_eq!(count(&r, gone), 0, "`{gone}`:\n{r}");
        }
    }
    for exit in regions(&held, |part| part.starts_with("exit")) {
        // One `h` leaves each copy of the loop: the i64 its lane holds is the
        // i64 its slot gets.
        let lanes: Vec<&str> = exit
            .lines()
            .filter_map(|l| Some(l.trim().split_once(" = load i64, ")?.0))
            .collect();
        assert_eq!(lanes.len(), count(&exit, "indexed.owner.exit."), "{exit}");
        for h in lanes {
            assert_eq!(count(&exit, &format!("store i64 {h}, ptr ")), 1, "{exit}");
        }
    }
    // Without the slot the int32 lane converts its entry value and tests it.
    for r in whole(&ir(MIX, &[("last", (0, 4096))])) {
        assert!(count(&r, "label %toint32.fast") >= 1, "{r}");
    }
}

const CRC: &str = r#"
export function crc(page: Uint8Array, table: Uint32Array, n: number): number {
  let crc = -1;
  for (let i = 0; i < n; i++) {
    let c = START;
    for (let j = 0; j < 4096; j++) c = (c >>> 8) ^ table[(c ^ page[j]) & 255];
    crc = c;
  }
  return crc >>> 0;
}
"#;

#[test]
fn a_local_the_body_declares_is_carried_as_the_integer_it_is() {
    let nested = |start: &str| {
        let ir = ir(
            &CRC.replace("START", start),
            &[("crc", (-1 << 31, (1 << 31) - 1))],
        );
        regions(&ir, |part| {
            part.starts_with("nested") && !part.starts_with("nested.exit")
        })
    };
    // Entered with an integer of its lane, `c` never is a double.
    for start in ["-1", "crc", "crc ^ i"] {
        for r in nested(start) {
            assert!(r.contains("xor i32"), "{start}:\n{r}");
            for gone in ["double", "toint32"] {
                assert_eq!(count(&r, gone), 0, "`{gone}` with {start}:\n{r}");
            }
        }
    }
    // Its first value may be no int32.
    for start in ["4294967295", "n", "crc >>> 0", "crc * 0.5"] {
        for r in nested(start) {
            assert!(count(&r, "load double") >= 1, "{start}:\n{r}");
        }
    }
}

/// A local some iteration may leave unwritten leaves with the value it entered
/// with, so an int32 slot takes only an int32, also where every write is one.
#[test]
fn a_local_a_turn_may_leave_unwritten_is_tested_at_the_entry() {
    let source = MIX.replace(
        "h = (h ^ bytes[j]) & 1048575;",
        "if (bytes[j] > 9) h = h ^ bytes[j];",
    );
    // The entry goes on only where the integer, as a double, has the bits of
    // the value it was made from.
    let text = ir(&source, &[("last", (0, 4096))]);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let bits = |name: &str| {
        lines
            .iter()
            .any(|l| l.starts_with(&format!("{name} = bitcast double ")) && l.ends_with(" to i64"))
    };
    let tested = lines.windows(2).any(|w| {
        w[0].split_once(" = icmp eq i64 ")
            .is_some_and(|(same, sides)| {
                sides.split(", ").all(bits)
                    && w[1].starts_with(&format!("br i1 {same}, "))
                    && w[1].contains("label %indexed.owner.slow")
            })
    });
    assert!(tested, "{text}");
}
