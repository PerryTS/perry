//! R-TA-VIEW and R-ITER-SELF (`ta_elements`, `Cons::IterSelf`): element
//! sites whose receiver is a `subarray` view of a `new Uint8Array(n)` owner,
//! the families whose buffer is observed, and a for-of over a class with
//! both `next()` and `[Symbol.iterator]()`.

use crate::FactsConfig;

fn solve() -> crate::ProgramFacts {
    let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        diagnostics: true,
        max_work: Some(50_000_000),
        sabotage: std::env::var("PERRY_FACTS_SABOTAGE").ok(),
        ..FactsConfig::default()
    };
    crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// SWC offsets are 1-based.
fn at(text: &str) -> u32 {
    assert_eq!(SRC.matches(text).count(), 1, "`{text}` names one site");
    SRC.find(text).expect("site in source") as u32 + 1
}

/// The dump line of the element site at `text`.
fn line(pf: &crate::ProgramFacts, text: &str) -> String {
    let head = format!("# ta_element module=0 offset={} ", at(text));
    pf.rep_probe
        .iter()
        .find(|l| l.starts_with(&head))
        .unwrap_or_else(|| panic!("no `{head}` line"))[head.len()..]
        .to_string()
}

fn is_view_site(pf: &crate::ProgramFacts, text: &str) -> bool {
    let offset = at(text);
    pf.bindings_for("t.ts")
        .expect("module bindings")
        .ta_view_elements
        .contains(&offset)
}

const SRC: &str = r#"
const N = Number(process.argv[2] || "8");
const own = new Uint8Array(16);
const v = own.subarray(2, 10);
const vv = v.subarray(1);
let s = 0;
for (let i = 0; i < v.length; i++) s += v[i] + vv[i];
const n = v.length;
const born = new Uint8Array(n);
born[0] = 1;

const p = new Uint8Array(8);
const pv = p.subarray(1);
const seen = p.subarray(2).buffer;
s += pv[0];

const q = new Uint8Array(8);
const qv = q.subarray(1);
s += qv.byteOffset + qv[1];

const r1 = new Uint8Array(8);
const r2 = new Uint8Array(8);
function wrap(a: Uint8Array) {
  return a.subarray(1);
}
const w2 = wrap(r2);
wrap(r1);
const r1b = r1.buffer;
const r2v = r2.subarray(2);
s += w2[0] + r2v[1];

class Steps {
  k = 0;
  next(): { done: boolean; value: number } | string {
    return "self";
  }
  [Symbol.iterator]() {
    return {
      next: () => (this.k < N ? { done: false, value: this.k++ } : { done: true, value: 0 }),
    };
  }
}
// The births sit in functions: the for-of guard's array-arm copy of a loop
// body never runs for these sources, and a birth there has an empty input.
function fill(x: any) {
  const b = new Uint8Array(x);
  b[0] = 2;
}
function fill2(y: any) {
  const c = new Uint8Array(y);
  c[0] = 3;
}
for (const x of new Steps()) {
  fill(x);
}
const bare: any = {
  next() {
    return { done: false, value: new ArrayBuffer(4) };
  },
};
bare[Symbol.iterator] = undefined;
function walk(o: any) {
  for (const y of o) {
    fill2(y);
  }
}
if (N < 0) walk(bare);
console.log(s, seen, r1b, born[0]);
"#;

#[test]
fn views_of_a_closed_owner_are_proven() {
    let pf = solve();
    assert_eq!(line(&pf, "v[i] + vv[i]"), "kind=1 view");
    assert_eq!(line(&pf, "vv[i];"), "kind=1 view");
    assert!(is_view_site(&pf, "v[i] + vv[i]"));
    // Rule C1 through the view's B1 mark: its `length` is a Number.
    assert_eq!(line(&pf, "born[0] = 1"), "kind=1");
}

#[test]
fn an_observed_buffer_opens_the_whole_family() {
    let pf = solve();
    assert_eq!(line(&pf, "pv[0]"), "refused=receiver:view-open");
    // A named `byteOffset` read is a Number from an internal slot: it keeps
    // no memory (R-DV-READONLY's `tok_read`), so `qv` stays a proven view.
    assert_eq!(line(&pf, "qv[1]"), "kind=1 view");
}

#[test]
fn an_exposed_owner_opens_only_views_over_it() {
    let pf = solve();
    // The view `wrap` makes may be over `r1`, whose buffer is read.
    assert_eq!(line(&pf, "w2[0]"), "refused=receiver:view-open");
    // The own view of `r2` shares no buffer with `r1`.
    assert_eq!(line(&pf, "r2v[1]"), "kind=1 view");
}

#[test]
fn iter_self_only_where_the_method_may_be_missing() {
    let pf = solve();
    // `Steps` iterates through its method: `x` never holds what its own
    // `next()` returns.
    assert_eq!(line(&pf, "b[0] = 2"), "kind=1");
    // Control: no method, the value steps itself (an ArrayBuffer reaches
    // `y`, so the birth may be a view).
    assert_ne!(line(&pf, "c[0] = 3"), "kind=1");
}
