//! Rule TA-ATTACHED (`Model::ta_attached`): the owner seal
//! (`bindings::sealed_owner`, the `indexed_owner` of a binding) and the
//! length rule TA-LEN (`Model::ta_fixed_len`) ask one predicate. ECMA-262
//! 25.1.3.5 DetachArrayBuffer empties the one data block, so a transfer
//! through ANY view of an owner's buffer detaches the owner: the owner is
//! then no plain owner, although nothing named its own `buffer`.

use crate::FactsConfig;
use crate::bindings::IndexedOwner;

const STREAM: &str =
    "let c: any; new ReadableStream({ type: \"bytes\", start(x: any) { c = x; } } as any);";

fn program(birth: &str, body: &str) -> String {
    format!(
        "function sum(a: any, n: number): number {{ let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }}\n\
         const a = {birth};\n\
         a[3] = 41;\n\
         {body}\n\
         a[4] = 7;\n\
         console.log(a.length, sum(a, 9));\n"
    )
}

/// The owner fact of the top-level binding `a`.
fn owner_of(src: &str) -> Option<IndexedOwner> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        diagnostics: true,
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let facts = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!facts.stats.aborted);
    let mut id = None;
    perry_hir::tdz_check::for_each_stmt_deep(&hir.init, &mut |s| {
        if let perry_hir::Stmt::Let { id: i, name, .. } = s
            && name == "a"
        {
            id = Some(*i);
        }
    });
    let id = id.expect("binding a");
    let locals = &facts.bindings_for("t.ts")?.locals;
    let (_, b) = locals.iter().find(|(i, _)| *i == id)?;
    b.indexed_owner.clone()
}

fn owner(body: &str) -> Option<IndexedOwner> {
    owner_of(&program("new Uint32Array(16)", body))
}

#[test]
fn control_an_untouched_owner_is_sealed_with_its_length() {
    let o = owner("").expect("owner");
    assert_eq!(
        (o.kind, o.min_len, o.exact_len, o.fixed_len),
        (5, 16, Some(16), Some(16))
    );
}

#[test]
fn a_subarray_alone_keeps_the_owner_and_its_length() {
    for body in [
        "const v = a.subarray(1, 3); v[0] = 5;",
        "const v = a.subarray(1, 9).subarray(1, 3); v[0] = 5; console.log(v.length, v.byteOffset);",
        "let s = 0; for (let i = 0; i < 4; i++) { const v = a.subarray(i, i + 2); s += v[0]; } console.log(s);",
    ] {
        let o = owner(body).unwrap_or_else(|| panic!("owner: {body}"));
        assert_eq!((o.exact_len, o.fixed_len), (Some(16), Some(16)), "{body}");
    }
}

#[test]
fn control_a_transfer_of_its_own_buffer_unseals_the_owner() {
    assert_eq!(owner("(a.buffer as any).transfer();"), None);
}

#[test]
fn a_transfer_through_a_view_unseals_the_owner() {
    for body in [
        "(a.subarray(1, 3).buffer as any).transfer();",
        "const v = a.subarray(1, 3); const b: any = v.buffer; b.transfer();",
        "const v = a.subarray(1, 3); const b: any = v.buffer; b.transferToFixedLength(4);",
        "(a.subarray(1, 9).subarray(1, 3).buffer as any).transfer();",
        "const v = a.subarray(1, 3); function f(x: any) { x.buffer.transfer(); } f(v);",
    ] {
        assert_eq!(owner(body), None, "{body}");
    }
}

#[test]
fn a_transfer_list_through_a_view_unseals_the_owner() {
    for body in [
        "structuredClone(1, { transfer: [a.subarray(1, 3).buffer] } as any);",
        "const ch = new MessageChannel(); ch.port1.postMessage(1, [a.subarray(1, 3).buffer] as any); ch.port1.close();",
    ] {
        assert_eq!(owner(body), None, "{body}");
    }
}

#[test]
fn a_byte_stream_taking_a_view_unseals_the_owner() {
    for body in [
        format!("{STREAM} c.enqueue(a.subarray(1, 3));"),
        format!("{STREAM} const v = a.subarray(1, 3); c.enqueue(v);"),
        "const rs: any = new ReadableStream({ type: \"bytes\", pull(c: any) { c.byobRequest.respond(1); } } as any); \
         rs.getReader({ mode: \"byob\" }).read(a.subarray(1, 3));"
            .to_string(),
        "const rs: any = new ReadableStream({ type: \"bytes\", pull(c: any) { \
           c.byobRequest.respondWithNewView(a.subarray(1, 3)); } } as any); \
         rs.getReader({ mode: \"byob\" }).read(new Uint8Array(8));"
            .to_string(),
    ] {
        assert_eq!(owner(&body), None, "{body}");
    }
}

#[test]
fn a_data_view_or_second_view_over_a_views_buffer_unseals_on_the_transfer() {
    for body in [
        "const dv = new DataView(a.subarray(1, 3).buffer); (dv.buffer as any).transfer();",
        "const u = new Uint8Array(a.subarray(1, 3).buffer, 4, 8); (u.buffer as any).transfer();",
        "const u = new Uint8Array(a.subarray(1, 3).buffer, 4, 8); structuredClone(u, { transfer: [u.buffer] } as any);",
    ] {
        assert_eq!(owner(body), None, "{body}");
    }
}

#[test]
fn a_buffer_view_transfer_unseals_the_buffer_owner() {
    for body in [
        "(a.subarray(1, 3).buffer as any).transfer();",
        "(a.slice(1, 3).buffer as any).transfer();",
    ] {
        assert_eq!(owner_of(&program("Buffer.alloc(16)", body)), None, "{body}");
    }
    let o = owner_of(&program(
        "Buffer.alloc(16)",
        "const v = a.subarray(1, 3); v[0] = 5;",
    ))
    .expect("a Buffer.alloc owner with a view");
    assert_eq!((o.kind, o.exact_len), (1, Some(16)));
}

/// What a consumer of `fixed_len` may rely on: in every solved program, a
/// typed array with a fixed length is attached, and so is every sealed
/// owner (one predicate, `ta_attached`).
#[test]
fn a_fixed_length_and_a_sealed_owner_are_attached() {
    let bodies = [
        "".to_string(),
        "const v = a.subarray(1, 3); v[0] = 5;".to_string(),
        "(a.buffer as any).transfer();".to_string(),
        "(a.subarray(1, 3).buffer as any).transfer();".to_string(),
        "structuredClone(1, { transfer: [a.subarray(1, 3).buffer] } as any);".to_string(),
        format!("{STREAM} c.enqueue(a.subarray(1, 3));"),
        "const dv = new DataView(a.subarray(1, 3).buffer); console.log(dv.getUint8(0));".to_string(),
        "const m = new WebAssembly.Memory({ initial: 1 }); const w = new Uint8Array(m.buffer); m.grow(1); console.log(w.length);".to_string(),
        "const r = new Uint8Array(new (ArrayBuffer as any)(8, { maxByteLength: 16 })); (r.buffer as any).resize(4); console.log(r.length);".to_string(),
    ];
    let (mut fixed, mut sealed) = (0, 0);
    for body in bodies {
        let src = program("new Uint32Array(16)", &body);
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
        let w = crate::owner_writes::OwnerWrites::new(&g.m);
        for t in 0..g.m.toks.len() as u32 {
            if g.m.ta_fixed_len(t).is_some() {
                fixed += 1;
                assert!(g.m.ta_attached(t), "fixed length, not attached: {body}");
            }
            if crate::bindings::sealed_owner(&w, t).is_some() {
                sealed += 1;
                assert!(g.m.ta_attached(t), "sealed owner, not attached: {body}");
            }
        }
    }
    assert!(fixed > 0 && sealed > 0, "the programs have such arrays");
}
