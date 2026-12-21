//! R-TA-BIRTH-PRIM (`ta_elements::primitive_birth`): `new K(x)` is an owner
//! birth whatever primitives `x` holds, and the Number interval of `x` is
//! never its length. The negative control `PERRY_FACTS_SABOTAGE=tabirthlen`
//! takes that interval as the length.

use crate::FactsConfig;

const SRC: &str = r#"
const on = process.argv.length > 2;
const un = new Uint8Array(undefined as any); un[0] = 1;
const nu = new Uint16Array(null as any); nu[0] = 1;
const bo = new Int32Array(on as any); bo[0] = 1;
const st = new Float64Array(String(process.argv.length) as any); st[0] = 1;
const mi = new Uint8Array((on ? 8 : undefined) as any); mi[3] = 1;
const ex = new Uint8Array(8); ex[4] = 1;
const bf = Buffer.alloc((on ? 8 : undefined) as any); bf[5] = 1;
const cp = new Uint8Array((on ? [1, 2] : undefined) as any); cp[1] = 1;
// refused
const vo = new Uint8Array({ valueOf() { return 8; } } as any); vo[0] = 1;
const ab = new Uint8Array(new ArrayBuffer(8)); ab[0] = 1;
const ua = new Uint8Array((on ? 8 : new ArrayBuffer(8)) as any); ua[0] = 1;
const ub = new Uint8Array((on ? undefined : new ArrayBuffer(8)) as any); ub[0] = 1;
const tp = new Uint8Array((globalThis as any)[String(process.argv[2])]); tp[0] = 1;
class Writer {
  buf: Uint8Array;
  cap: number;
  constructor(h: number) { this.cap = h; this.buf = new Uint8Array(this.cap); }
  grow(n: number): void {
    let c = this.cap;
    while (c < n) c *= 2;
    const next = new Uint8Array(c);
    next.set(this.buf);
    this.buf = next;
    this.cap = c;
  }
  put(i: number, v: number): void { const out = this.buf; out[i] = v; }
}
const w = new Writer(4);
w.put(1, 2);
w.grow(process.argv.length * 9);
w.put(9, 3);
function emit(sink: any, v: number): void { const bytes = sink.bytes; bytes[1] = v; }
class Sink { bytes: any; constructor() { this.bytes = new Uint8Array(8); } }
class Counter { total = 0; }
function emitAll(sink: Sink | Counter): void { emit(sink, 3); }
emitAll(new Sink());
function only(x: any): void { x[2] = 1; }
try { emitAll(new Counter()); only(undefined); } catch (e) { console.log("threw"); }
function emitV(sink: any, v: number): void { const bytes = sink.bytes; bytes[3] = v; }
class VSink { bytes: any; constructor() { this.bytes = new Uint8Array(8).subarray(2); } }
function emitAllV(sink: VSink | Counter): void { emitV(sink, 4); }
emitAllV(new VSink());
try { emitAllV(new Counter()); } catch (e) { console.log("threw"); }
console.log(un.length, nu.length, bo.length, st.length, mi.length, ex.length, bf.length,
  cp.length, vo.length, ab.length, ua.length, ub.length, tp.length, w.buf.length);
"#;

struct Solved {
    hir: perry_hir::Module,
    facts: crate::ProgramFacts,
}

fn solve(sabotage: Option<&str>) -> Solved {
    let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        diagnostics: true,
        max_work: Some(50_000_000),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    let facts = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!facts.stats.aborted);
    Solved { hir, facts }
}

impl Solved {
    /// The dump line of the element site at `text` (SWC offsets are 1-based).
    fn site(&self, text: &str) -> String {
        assert_eq!(SRC.matches(text).count(), 1, "`{text}` names one site");
        let offset = SRC.find(text).expect("site in source") + 1;
        let head = format!("# ta_element module=0 offset={offset} ");
        self.facts
            .rep_probe
            .iter()
            .find(|l| l.starts_with(&head))
            .unwrap_or_else(|| panic!("no `{head}` line for {text}"))[head.len()..]
            .to_string()
    }

    fn owner(&self, name: &str) -> Option<&crate::bindings::IndexedOwner> {
        let mut id = None;
        perry_hir::tdz_check::for_each_stmt_deep(&self.hir.init, &mut |s| {
            if let perry_hir::Stmt::Let { id: i, name: n, .. } = s {
                if n == name {
                    id = Some(*i);
                }
            }
        });
        let id = id.expect("binding");
        let locals = &self.facts.bindings_for("t.ts")?.locals;
        let (_, b) = locals.iter().find(|(i, _)| *i == id)?;
        b.indexed_owner.as_ref()
    }
}

#[test]
fn a_birth_from_any_primitive_is_an_owner() {
    let s = solve(None);
    for (text, want) in [
        ("un[0]", "kind=1"),
        ("nu[0]", "kind=3"),
        ("bo[0]", "kind=4"),
        ("st[0]", "kind=7"),
        ("mi[3]", "kind=1"),
        ("ex[4]", "kind=1"),
        ("bf[5]", "kind=1"),
        ("cp[1]", "kind=1"),
    ] {
        assert_eq!(s.site(text), want, "{text}");
    }
}

/// A field's `undefined` before the constructor's store reaches the length
/// argument; the receiver read from the field is nullish.
#[test]
fn the_writer_shape_is_a_nullish_owner_site() {
    assert_eq!(solve(None).site("out[i]"), "kind=1 nullish");
}

/// A copy of a site whose receiver is `undefined` alone (a sink without the
/// field) adds the nullish bit and no more; a site with no other copy has no
/// kind.
#[test]
fn a_nullish_only_copy_adds_the_bit() {
    let s = solve(None);
    assert_eq!(s.site("bytes[1] = v"), "kind=1 nullish");
    assert_eq!(s.site("x[2]"), "refused=receiver:nullish-only");
}

/// R-TA-SITE-NULLISH-VIEW: the same with a view. The copy whose receiver is
/// `undefined` alone (another inlined copy of the site) adds the bit to the
/// view the other copy holds.
#[test]
fn a_nullish_only_copy_adds_the_bit_to_a_view() {
    assert_eq!(solve(None).site("bytes[3] = v"), "kind=1 view nullish");
}

#[test]
fn an_object_argument_is_refused() {
    let s = solve(None);
    for text in ["vo[0]", "ab[0]", "ua[0]", "ub[0]", "tp[0]"] {
        assert_eq!(s.site(text), "refused=receiver:not-owner", "{text}");
    }
    for name in ["vo", "ab", "ua", "ub", "tp", "cp"] {
        assert!(s.owner(name).is_none(), "{name}");
    }
}

#[test]
fn the_argument_interval_is_no_length() {
    let s = solve(None);
    for name in ["un", "nu", "bo", "st", "mi", "bf"] {
        let o = s
            .owner(name)
            .unwrap_or_else(|| panic!("{name} is an owner"));
        assert_eq!(
            (o.min_len, o.exact_len, o.fixed_len),
            (0, None, None),
            "{name}"
        );
    }
    let o = s.owner("ex").expect("ex is an owner");
    assert_eq!((o.min_len, o.exact_len), (8, Some(8)));
    let sab = solve(Some("tabirthlen"));
    let o = sab.owner("mi").expect("mi is an owner");
    assert_eq!(
        (o.min_len, o.exact_len, o.fixed_len),
        (8, Some(8), Some(8)),
        "the negative control claims the interval"
    );
}
