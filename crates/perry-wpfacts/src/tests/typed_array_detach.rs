//! Rule TA-LEN (`Model::ta_fixed_len`) sees every detach of a view's buffer
//! the program reaches without naming the buffer:
//! - R-GETTER-VALUE: `%TypedArray%.prototype.buffer`'s getter taken as a
//!   value (a descriptor's `get`, `__lookupGetter__`) and called with the
//!   view (`call`, `apply`, `Reflect.apply`, a bound copy) or
//!   `Reflect.get(proto, "buffer", view)` hands out the view's buffer, which
//!   a `transfer` detaches;
//! - R-DETACH-VIEW: a byte stream's `enqueue(view)`, a BYOB reader's
//!   `read(view)` and `respondWithNewView(view)` transfer the view's buffer
//!   (WHATWG Streams TransferArrayBuffer).
//!   Observed through the elements of the program Array the read fills
//!   (`Rep::Arr` elem F64 while the length holds, Boxed once a read may be
//!   `undefined`).

use crate::FactsConfig;
use crate::bindings::{ElemRep, Rep};

fn elem(body: &str) -> ElemRep {
    let src = format!(
        "function fill(dst: any, src: any, off: number) {{\n\
           for (let i = 0; i < 4; i++) dst[i] = src[i + off];\n\
         }}\n\
         const a = [0, 0, 0, 0];\n\
         const TAP: any = Object.getPrototypeOf(Uint8Array.prototype);\n\
         function work() {{\n\
           const ta = new Float32Array(4);\n\
           {body}\n\
           fill(a, ta, 0);\n\
         }}\n\
         work();\n\
         console.log(a[0] + a[3]);"
    );
    let r = super::array_reps::reps_with(&src, FactsConfig::default());
    match r.get("a") {
        Some(Rep::Arr(x)) => x.elem,
        other => panic!("no Arr rep for a: {other:?}"),
    }
}

/// `elem` with the view `ta` made by `body` at top level.
fn elem_of(body: &str) -> ElemRep {
    let src = format!(
        "function fill(dst: any, src: any, off: number) {{\n\
           for (let i = 0; i < 4; i++) dst[i] = src[i + off];\n\
         }}\n\
         const a = [0, 0, 0, 0];\n\
         {body}\n\
         fill(a, ta, 0);\n\
         console.log(a[0] + a[3]);"
    );
    let r = super::array_reps::reps_with(&src, FactsConfig::default());
    match r.get("a") {
        Some(Rep::Arr(x)) => x.elem,
        other => panic!("no Arr rep for a: {other:?}"),
    }
}

#[test]
fn control_nothing_detaches() {
    assert_eq!(elem("ta[1] = 2;"), ElemRep::F64);
}

#[test]
fn control_a_buffer_read_exposes() {
    assert_eq!(elem("(ta.buffer as any).transfer();"), ElemRep::Boxed);
}

const GET: &str = "const g: any = Object.getOwnPropertyDescriptor(TAP, \"buffer\")!.get;";

#[test]
fn descriptor_getter_call_detaches() {
    assert_eq!(
        elem(&format!("{GET} g.call(ta).transfer();")),
        ElemRep::Boxed
    );
}

#[test]
fn descriptor_getter_apply_detaches() {
    assert_eq!(
        elem(&format!("{GET} g.apply(ta, []).transfer();")),
        ElemRep::Boxed
    );
}

#[test]
fn descriptor_getter_reflect_apply_detaches() {
    assert_eq!(
        elem(&format!("{GET} Reflect.apply(g, ta, []).transfer();")),
        ElemRep::Boxed
    );
}

#[test]
fn descriptor_getter_bound_detaches() {
    assert_eq!(
        elem(&format!("{GET} g.bind(ta)().transfer();")),
        ElemRep::Boxed
    );
}

#[test]
fn reflect_get_with_receiver_detaches() {
    assert_eq!(
        elem("(Reflect.get(TAP, \"buffer\", ta) as any).transfer();"),
        ElemRep::Boxed
    );
}

#[test]
fn reflect_get_length_with_receiver_keeps_the_length() {
    assert_eq!(
        elem("console.log((Reflect.get(TAP, \"length\", ta) as any) + 1);"),
        ElemRep::F64
    );
}

#[test]
fn super_buffer_on_a_view_detaches() {
    assert_eq!(
        elem(
            "const h: any = { b() { return super.buffer; } }; Object.setPrototypeOf(h, TAP); h.b.call(ta).transfer();"
        ),
        ElemRep::Boxed
    );
}

#[test]
fn super_length_on_a_view_keeps_the_length() {
    // `super.length` from a home object on %TypedArray%.prototype answers
    // as `this.length` does (the getter on the receiver, no mark).
    let read = |r: &str| {
        elem(&format!(
            "const h: any = {{ n() {{ return {r}.length; }} }}; Object.setPrototypeOf(h, TAP); console.log(h.n.call(ta) + 1);"
        ))
    };
    assert_eq!(read("super"), read("this"));
}

/// A subclass view, a view of a resizable or growable buffer and a view of
/// WebAssembly memory have no birth length: their length is never fixed.
#[test]
fn views_without_a_birth_length() {
    for body in [
        "class V extends Float32Array {}\nconst ta = new V(4);",
        "const rab = new (ArrayBuffer as any)(16, { maxByteLength: 32 }); const ta = new Float32Array(rab);",
        "const rab = new (ArrayBuffer as any)(16, { maxByteLength: 32 }); const ta = new Float32Array(rab, 0, 4); rab.resize(4);",
        "const g = new (SharedArrayBuffer as any)(16, { maxByteLength: 32 }); const ta = new Float32Array(g, 0, 4);",
        "const mem = new WebAssembly.Memory({ initial: 1 }); const ta = new Float32Array(mem.buffer, 0, 4); mem.grow(1);",
    ] {
        assert_eq!(elem_of(body), ElemRep::Boxed, "{body}");
    }
}

#[test]
fn super_buffer_in_a_subclass_detaches() {
    assert_eq!(
        elem_of(
            "class V extends Float32Array { buf(): any { return super.buffer; } }\n\
             const ta = new V(4); ta.buf().transfer();"
        ),
        ElemRep::Boxed
    );
}

#[test]
fn super_length_in_a_subclass_keeps_today() {
    assert_eq!(
        elem_of(
            "class V extends Float32Array { len(): any { return super.length; } }\n\
             const ta = new V(4); console.log(ta.len() + 1);"
        ),
        elem_of("class V extends Float32Array {}\nconst ta = new V(4);")
    );
}

#[test]
fn lookup_getter_detaches() {
    assert_eq!(
        elem(
            "(Object.prototype as any).__lookupGetter__.call(ta, \"buffer\").call(ta).transfer();"
        ),
        ElemRep::Boxed
    );
}

#[test]
fn length_getter_by_value_keeps_the_length() {
    assert_eq!(
        elem(
            "const g: any = Object.getOwnPropertyDescriptor(TAP, \"length\")!.get; console.log(g.call(ta) + 1);"
        ),
        ElemRep::F64
    );
}

#[test]
fn byte_stream_enqueue_detaches() {
    assert_eq!(
        elem(
            "new ReadableStream({ type: \"bytes\", start(c: any) { c.enqueue(ta); c.close(); } } as any);"
        ),
        ElemRep::Boxed
    );
}

#[test]
fn byob_read_detaches() {
    assert_eq!(
        elem(
            "const rs: any = new ReadableStream({ type: \"bytes\", pull(c: any) { c.byobRequest.respond(1); } } as any); rs.getReader({ mode: \"byob\" }).read(ta);"
        ),
        ElemRep::Boxed
    );
}

#[test]
fn respond_with_new_view_detaches() {
    assert_eq!(
        elem(
            "const rs: any = new ReadableStream({ type: \"bytes\", pull(c: any) { c.byobRequest.respondWithNewView(ta); } } as any); rs.getReader({ mode: \"byob\" }).read(new Uint8Array(4));"
        ),
        ElemRep::Boxed
    );
}

#[test]
fn a_stream_detach_reaches_another_view_of_the_buffer() {
    assert_eq!(
        elem(
            "const sub = ta.subarray(0, 2); new ReadableStream({ type: \"bytes\", start(c: any) { c.enqueue(sub); c.close(); } } as any);"
        ),
        ElemRep::Boxed
    );
}

#[test]
fn typed_store_calls_the_concrete_setter_with_the_view() {
    let install = r#"Object.defineProperty(Float32Array.prototype, "mark", {
        set(this: any, value: number) { this.buffer.transfer(); }
    });"#;
    assert_eq!(
        elem(&format!("{install} (ta as any).mark = 1;")),
        ElemRep::Boxed
    );
    assert_eq!(
        elem(&format!("{install} (ta as any).other = 1;")),
        ElemRep::F64
    );
}

#[test]
fn typed_store_undefined_key_reaches_the_shared_setter() {
    assert_eq!(
        elem(
            r#"Object.defineProperty(TAP, "undefined", {
        set(v: number) { (ta.buffer as any).transfer(); }
    });
    const keys = [0]; ta[keys[4]] = 1;"#
        ),
        ElemRep::Boxed
    );
}

#[test]
fn typed_store_canonical_key_only_converts_the_value() {
    // Test the view directly. A numeric accessor is also mirrored on
    // ObjectProto, so even fill's *destination Array* may see its setter.
    for key in ["1.5", "-0", "NaN", "Infinity", "01"] {
        let src = format!(
            r#"
            const ta = new Float32Array(4);
            Object.defineProperty(Object.getPrototypeOf(Float32Array.prototype), "{key}", {{
                set(this: any, v: number) {{ this.buffer.transfer(); }}
            }});
            (ta as any)["{key}"] = 1;
        "#
        );
        let ast = perry_parser::parse_typescript(&src, "t.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
        let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
        g.m.max_work = 50_000_000;
        g.register_all();
        g.link_exports();
        g.walk_all();
        g.feed_parent_values();
        g.m.summarize_and_replay();
        g.m.solve();
        assert!(!g.m.aborted);
        let store = g
            .element_sites
            .iter()
            .find(|e| e.op == crate::derive::ElementOp::Write)
            .unwrap();
        let receivers = g.m.nodes[store.recv as usize].pts.to_sorted();
        assert_eq!(receivers.len(), 1);
        let canonical = key != "01";
        assert_eq!(
            g.m.ta_fixed_len(receivers[0]),
            canonical.then_some(4),
            "{key}"
        );
        assert_eq!(
            g.m.quiet_ta_store_key(store.recv, store.idx, true),
            canonical,
            "{key}"
        );
        assert_eq!(
            g.m.quiet_ta_store_key(store.recv, store.idx, false),
            canonical,
            "{key}"
        );
    }
}
