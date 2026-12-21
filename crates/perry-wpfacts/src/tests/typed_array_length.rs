//! ECMA-262 23.2.3.21: a typed array has no own `length`; `ta.length` finds
//! the %TypedArray%.prototype accessor, whose getter returns a Number. The
//! accessor has no setter, so a [[Set]] of `length` (a named store or one
//! under a key that may be "length") is OrdinarySet (10.4.5.5, 10.1.9.2)
//! returning false: it makes no own property. Only [[DefineOwnProperty]]
//! makes an own `length`, and only a changed prototype chain or a
//! redefined prototype accessor answers something else.
//! `escapes`: node runs a method of `o`, so the facts must not prove it.

use super::*;

fn verdict(body: &str) -> Verdict {
    let src = format!(
        r#"
        declare function external(x?: unknown): any;
        class Svc {{ size = 3; leak() {{ external(this); }} }}
        function g(a: any) {{ return a.size; }}
        const c = Math.random() < 0.5;
        const ta: any = new Float32Array(6);
        const h: any = {{ a: 1 }};
        const o: any = new Svc();
        {body}
        h[ta.length] = o;
        external(h.a);
        console.log(g(o));
        "#
    );
    site(&facts(&src), "size").verdict.clone()
}

fn proven(v: &Verdict) -> bool {
    !matches!(v, Verdict::No(_))
}

macro_rules! case {
    ($name:ident, $escapes:expr_2021, $body:expr_2021) => {
        #[test]
        fn $name() {
            let v = verdict($body);
            assert_eq!(!proven(&v), $escapes, "{v:?}");
        }
    };
}

// Open under the runtime lock: a BufferHeader view (a Node Buffer, a plain
// Uint8Array) takes a [[Set]] of `length` as an own data property
// (perry-runtime buffer/own_props.rs `buffer_set_own_prop`, reached from
// object/field_set_by_name.rs and object/polymorphic_index.rs without the
// inherited accessor), and the model's typed-array template does not keep
// its kind. The assertion is ECMA-262's answer for a Float32Array.
macro_rules! lock_case {
    ($name:ident, $body:expr_2021) => {
        #[test]
        #[ignore = "runtime lock: a BufferHeader view makes an own length on [[Set]]; kind not tracked"]
        fn $name() {
            let v = verdict($body);
            assert!(proven(&v), "{v:?}");
        }
    };
}

// (a) a BigInt stored under a key that may be "x" or 3 is an element or an
// ordinary property `x`; never an own `length`.
case!(
    typed_array_length_after_any_key_bigint_store,
    false,
    r#"const kk: any = c ? "x" : 3; ta[kk] = (1n as any);"#
);
// (a2) the same under a key nothing names (unknown code returns it).
lock_case!(
    typed_array_length_after_unknown_key_bigint_store,
    r#"
        declare function external(x?: unknown): any;const kk: any = external(); ta[kk] = (1n as any);"#
);
// (b) the same with the view's buffer exposed (B1): another view of the
// buffer writes elements only.
// Open: every HARD mark escapes the view (`mark_hard` -> `mark_escape_why`),
// B1 included, so rule C1 (not escaped) keeps the own field there: C2.
#[test]
#[ignore = "C2: a B1 HARD mark escapes the view itself"]
fn typed_array_length_with_buffer_exposed() {
    let v = verdict(
        r#"
        declare function external(x?: unknown): any;const kk: any = external(); ta[kk] = (1n as any); external(ta.buffer);"#,
    );
    assert!(proven(&v), "{v:?}");
}
// (c) control: an own `length` defined by [[DefineOwnProperty]] is read.
// Its value is the key `h.a` reads (`"a"`): `h[1n]` would store under "1",
// which `h.a` never reads, so it showed nothing of the read.
case!(
    typed_array_length_defined_own_is_read,
    true,
    r#"Object.defineProperty(ta, "length", { value: "a" });"#
);
// (d) control: a replaced prototype answers its own `length`. As in (c),
// its value is the key `h.a` reads (`"a"`): `h[1n]` would store under "1"
// (ECMA-262 7.1.19), which `h.a` never reads, so it showed nothing of the
// read once the prototype change wrote no own field (SETPROTO-NOSEED).
case!(
    typed_array_length_prototype_replaced,
    true,
    r#"Object.setPrototypeOf(ta, { length: "a" });"#
);
// (e) a plain [[Set]] of `length` fails (no setter): still the Number.
lock_case!(
    typed_array_length_plain_set_fails,
    r#"try { ta.length = (5n as any); } catch (e) {}"#
);

// Rule C1-B1: a HARD mark of kind B1 alone (a `.buffer` / `.byteOffset`
// read, a view over a buffer another holder has) keeps the getter: the
// buffer refers to none of its views, so its holders write bytes, resize,
// grow or detach it, which changes only the Number the getter returns.

/// After the solve: for every typed array (not a marker), its HARD kind and
/// whether rule C1 still holds (`ta_length_getter`, gate not opened).
fn c1_after(src: &str) -> Vec<(Option<crate::model::Hard>, bool)> {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "c1.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(
        perry_hir::lower_module(ast, "c1", "c1.ts").unwrap(),
    ));
    let mut g = crate::r#gen::Gen::new(vec![("c1.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    let m = &g.m;
    let out: Vec<_> = (0..m.toks.len() as u32)
        .filter(|&t| m.typed_array_elements(t) && m.ta_len_gates.contains_key(&t))
        .map(|t| (m.hard.get(&t).map(|&(k, _)| k), m.ta_length_getter(t)))
        .collect();
    assert!(!out.is_empty(), "no typed array read its length");
    out
}

fn c1_holds_under_b1(src: &str) {
    for (k, held) in c1_after(src) {
        assert_eq!(k, Some(crate::model::Hard::B1Exposed));
        assert!(held, "rule C1 declined under B1 alone");
    }
}

/// The oxipng deflate shape (deflate.ts `new DataView(data.buffer,
/// data.byteOffset, n)`): `.buffer` and `.byteOffset` mark B1.
#[test]
fn c1_b1_dataview_over_buffer() {
    c1_holds_under_b1(
        r#"
        function f(data: Uint8Array): number {
          const n = data.length;
          const dv = new DataView(data.buffer, data.byteOffset, n);
          dv.setUint32(0, 7, true);
          let s = 0;
          for (let i = 0; i < n; i++) s += data[i];
          return s + data.length;
        }
        console.log(f(new Uint8Array(16)));
        "#,
    );
}

/// A length-tracking view of a resizable buffer resized through the
/// exposed buffer: the getter's Number changes (23.2.3.21), the getter
/// stays the one `length` there is.
#[test]
fn c1_b1_resize_through_exposed_buffer() {
    c1_holds_under_b1(
        r#"
        const v = new Uint8Array(new ArrayBuffer(8, { maxByteLength: 16 }));
        const b: any = v.buffer;
        const n0 = v.length;
        b.resize(3);
        console.log(n0, v.length);
        "#,
    );
}

/// `transfer()` detaches the exposed buffer: the getter answers +0.
#[test]
fn c1_b1_detach_through_exposed_buffer() {
    c1_holds_under_b1(
        r#"
        const v = new Uint8Array(6);
        const b: any = v.buffer;
        const n0 = v.length;
        const nb = b.transfer();
        console.log(n0, v.length, nb.byteLength);
        "#,
    );
}

/// The buffer handed to unknown code: it holds no path back to the view.
#[test]
fn c1_b1_buffer_to_unknown_code() {
    c1_holds_under_b1(
        r#"
        declare function external(x?: unknown): any;
        const v = new Uint8Array(6);
        external(v.buffer);
        console.log(v.length);
        "#,
    );
}

/// Control: a definition after the B1 mark replaces the kind and opens the
/// gate (`mark_hard_walk`).
#[test]
fn c1_b1_then_define_declines() {
    for (k, held) in c1_after(
        r#"
        const v: any = new Uint8Array(6);
        const b = v.buffer;
        console.log(v.length, b.byteLength);
        Object.defineProperty(v, "length", { value: 2 });
        console.log(v.length);
        "#,
    ) {
        assert_eq!(k, Some(crate::model::Hard::E5DefineProperty));
        assert!(!held);
    }
}

/// Control: the view itself handed to unknown code declines (escaped).
#[test]
fn c1_b1_view_to_unknown_code_declines() {
    for (_, held) in c1_after(
        r#"
        declare function external(x?: unknown): any;
        const v = new Uint8Array(6);
        const b = v.buffer;
        external(v);
        console.log(v.length, b.byteLength);
        "#,
    ) {
        assert!(!held);
    }
}
