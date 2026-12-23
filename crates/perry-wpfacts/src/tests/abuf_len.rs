//! Rule R-ABUF-LEN (ECMA-262 25.1.4.1 step 2, 25.2.3.1 step 2):
//! `new ArrayBuffer(x)` and `new SharedArrayBuffer(x)` read `x` by ToIndex
//! alone and allocate a fresh data block (25.1.3.1, 25.2.2.1). The new
//! buffer shares no bytes with `x`; only a view's constructor keeps its
//! argument's bytes (23.2.5.1.3, 25.3.2.1). RED before the rule: a buffer
//! constructor reached through a value (`new buf.constructor(buf)`, as
//! three.js `BufferAttribute.clone`) put `Cons::ShareBuffer` on its
//! argument, so the NEW buffer was B1 ("typed array over a shared buffer")
//! and, being no typed array, had every field written by unknown code.
use super::*;
use crate::model::{Hard, Model, TmplKind, TokKind};

/// The solved model of `src`, with the rule's two switches set by `set`.
fn model(src: &str, set: impl FnOnce(&mut Model)) -> Model {
    let src = &format!("export {{}};\n{src}");
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    set(&mut g.m);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// How many objects of the builtin kind `what` exist, and how many of them
/// are B1 (their bytes shared with another object).
fn b1(m: &Model, what: &str) -> (usize, usize) {
    let of_kind: Vec<u32> = (0..m.toks.len() as u32)
        .filter(|&t| match m.toks[t as usize] {
            TokKind::Obj(tm, _) => {
                matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what: w, .. } if w == what)
            }
            _ => false,
        })
        .collect();
    let hard = of_kind
        .iter()
        .filter(|t| matches!(m.hard.get(t), Some((Hard::B1Exposed, _))))
        .count();
    (of_kind.len(), hard)
}

fn kind(pf: &ProgramFacts, key: &str) -> crate::derive::KindFact {
    let fs: Vec<_> = pf
        .templates
        .iter()
        .flat_map(|t| &t.fields)
        .filter(|f| f.key == key)
        .collect();
    assert!(!fs.is_empty(), "no field {key}");
    fs[0].kind.clone()
}

/// node prints `0 k 7 1 s`.
const FROM_BUFFER: &str = r#"const a = new ArrayBuffer(8);
new Uint8Array(a)[0] = 7;
const C: any = a.constructor;
const b: any = new C(a);
b.tag = "k";
const o: any = { keep: 1 };
o[b.tag] = "s";
console.log(b.byteLength, b.tag, new Uint8Array(a)[0], o.keep, o.k);
"#;

/// RED before the rule: `b` was B1, `b.tag` any string, `o[b.tag] = "s"`
/// a store under any key, so `keep` held a string too.
#[test]
fn a_buffer_built_from_a_buffer_shares_nothing() {
    let m = model(FROM_BUFFER, |_| {});
    let (n, hard) = b1(&m, "ArrayBuffer");
    assert!(n >= 2 && hard == 0, "{hard} of {n} ArrayBuffers B1");
    let pf = facts(FROM_BUFFER);
    let k = kind(&pf, "keep");
    assert!(
        !k.top && k.prims == crate::model::prim::NUM,
        "keep: {}\n{}",
        k.desc(),
        pf.dump_text()
    );
}

/// The switch restores the old model (the state the rule replaces).
#[test]
fn abuf_len_off_shares_again() {
    let m = model(FROM_BUFFER, |m| m.abuf_len_off = true);
    let (n, hard) = b1(&m, "ArrayBuffer");
    assert!(hard >= 1, "{hard} of {n} ArrayBuffers B1");
}

/// A typed array, a DataView or a SharedArrayBuffer as the length: ToIndex
/// again (node: `new ArrayBuffer(new Uint8Array([4])).byteLength` is 4 and
/// the two share no byte). SharedArrayBuffer is the same constructor path.
#[test]
fn a_buffer_built_from_a_view_shares_nothing() {
    let m = model(
        r#"const a = new ArrayBuffer(8);
const t = new Uint8Array([4]);
const C: any = a.constructor;
const s0 = new SharedArrayBuffer(8);
const S: any = s0.constructor;
const b1: any = new C(t);
const b2: any = new C(new DataView(a));
const b3: any = new S(t);
const b4: any = new S(s0);
const b5: any = new C(s0);
console.log(b1.byteLength, b2.byteLength, b3.byteLength, b4.byteLength, b5.byteLength);
"#,
        |_| {},
    );
    for what in ["ArrayBuffer", "SharedArrayBuffer"] {
        let (n, hard) = b1(&m, what);
        assert!(n >= 2 && hard == 0, "{hard} of {n} {what} B1");
    }
}

/// ToIndex(length) is ToNumber, which runs ToPrimitive on an object
/// (7.1.22, 7.1.4, 7.1.1): the program's `valueOf`, `toString` or
/// `@@toPrimitive` runs, and what it stores is seen. node prints
/// `4 1` / `3 1` / `2 1` for the three.
#[test]
fn the_length_argument_still_runs_to_primitive() {
    for ctor in ["ArrayBuffer", "SharedArrayBuffer"] {
        for len in [
            "{ valueOf() { st.hit = new K(); return 4; } }",
            "{ toString() { st.hit = new K(); return \"3\"; } }",
            "{ [Symbol.toPrimitive](h: string) { st.hit = new K(); return 2; } }",
        ] {
            for callee in ["C0", "C0.prototype.constructor"] {
                let src = format!(
                    r#"class K {{ k = 1; }}
const st: any = {{ hit: null }};
const len: any = {len};
const C0 = {ctor};
const C: any = {callee};
const b = new C(len);
console.log(b.byteLength, st.hit.k);
"#
                );
                let pf = facts(&src);
                let k = kind(&pf, "hit");
                assert!(
                    k.top || k.objs.iter().any(|o| o.contains('K')),
                    "{ctor} {callee} {len}: hit holds no K: {} {:?}",
                    k.desc(),
                    k.objs
                );
            }
        }
    }
}

/// A view constructor reached through a value over an existing buffer.
const VIEWS: &str = r#"const ab = new ArrayBuffer(8);
const u0 = new Uint8Array(2);
const d0 = new DataView(new ArrayBuffer(1));
const U: any = u0.constructor;
const D: any = d0.constructor;
const u: any = new U(ab);
const d: any = new D(ab);
d.setUint8(1, 2);
console.log(u[1]);
"#;

/// Control: a view keeps its argument's bytes (23.2.5.1.3, 25.3.2.1), so
/// the views over `ab` stay B1. `PERRY_FACTS_SABOTAGE=abufview` (no view
/// shares) turns this red.
#[test]
fn a_view_built_from_a_buffer_still_shares() {
    let m = model(VIEWS, |_| {});
    let (nt, ht) = b1(&m, "TypedArray");
    let (nd, hd) = b1(&m, "DataView");
    assert!(ht >= 1, "{ht} of {nt} typed arrays B1");
    assert!(hd >= 1, "{hd} of {nd} DataViews B1");
}

#[test]
fn abufview_sabotage_is_seen_by_the_view_control() {
    let m = model(VIEWS, |m| m.abuf_view_sabotage = true);
    let (_, ht) = b1(&m, "TypedArray");
    let (_, hd) = b1(&m, "DataView");
    assert!(ht == 0 && hd == 0, "sabotage leaves {ht} + {hd} views B1");
}

/// Control: the views the program text names (`new Uint8Array(ab)`,
/// `Buffer.from(ab)`) are untouched by the rule: over a buffer another
/// view reads they are B1 with the rule on and off.
#[test]
fn named_views_over_a_buffer_are_unchanged() {
    let src = r#"const ab = new ArrayBuffer(8);
const u = new Uint8Array(ab);
const v = new Uint8Array(u.buffer);
const nb = Buffer.from(ab);
v[0] = 1; nb[2] = 3;
console.log(u[0], u[2]);
"#;
    let on = model(src, |_| {});
    let off = model(src, |m| m.abuf_len_off = true);
    for what in ["TypedArray", "Buffer", "ArrayBuffer"] {
        assert_eq!(b1(&on, what), b1(&off, what), "{what}");
    }
    let (nt, ht) = b1(&on, "TypedArray");
    assert!(ht >= 1, "{ht} of {nt} typed arrays B1");
}
