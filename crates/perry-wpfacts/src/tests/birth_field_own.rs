//! A literal born in a summarized body gets its own content per instance
//! (`Cons::BirthField`, summary/build.rs `literal_births`). The rule sits on
//! the holder node, which may hold more than the born literal: the for-of
//! iterator's node also holds the iterable (gen_rest/collections.rs
//! `Expr::GetIterator`), and its slot is fed by the template's own source
//! once the body is woken. The birth writes only its own literal's tokens:
//! the loop value never lands in the iterated object's elements.

use super::*;
use crate::model::{Cons, Key, Model, NO_CTX, Template, TmplKind, Tok, TokKind, prim};

fn arr(m: &mut Model) -> (u32, Tok) {
    let tm = m.tmpls.len() as u32;
    m.tmpls.push(Template {
        kind: TmplKind::Arr {
            module: 0,
            site: tm,
            hole_free: true,
            plain: false,
        },
        display: format!("arr{tm}"),
        birth_keys: vec![],
        definite: vec![],
        declared: Vec::new(),
        reserved: Vec::new(),
        inert_definite: Vec::new(),
        inert_reads: Vec::new(),
        parent: None,
        ctor: None,
        native_parent: None,
        accessor_keys: vec![],
        has_computed_members: false,
        named_writes: false,
        field_init: None,
        proto_members: vec![],
        parent_value: None,
        parent_links: Vec::new(),
        null_proto: false,
        chain_miss: false,
        chain_miss_open: false,
        species: None,
        per_evaluation: false,
        static_methods: Vec::new(),
    });
    (tm, m.tok(TokKind::Obj(tm, NO_CTX)))
}

/// The rule itself: a holder that holds the born literal and a foreign
/// object writes the birth's content into the literal only.
#[test]
fn birth_field_writes_only_the_born_literal() {
    let mut m = copy_solver_model();
    let (born, tb) = arr(&mut m);
    let (_, tf) = arr(&mut m);
    let holder = m.node_l("holder");
    m.add_tok(holder, tb);
    m.add_tok(holder, tf);
    let src = m.node_l("src");
    m.add_prim(src, prim::NUM);
    let key = Key::any();
    m.cons(holder, Cons::BirthField { key, src, tm: born });
    m.solve();
    let fb = m.field_any(tb);
    let ff = m.field_any(tf);
    assert!(
        m.nodes[fb as usize].prim & prim::NUM != 0,
        "the born literal gets its content"
    );
    assert_eq!(
        m.nodes[ff as usize].prim & prim::NUM,
        0,
        "a foreign value the holder holds gets none"
    );
}

/// A Proxy `new Proxy(target, handler)` with its parts: target node holding
/// an object, handler node holding `handler` (an object, or ⊤).
fn proxy(m: &mut Model, handler: Tok) -> (u32, Tok, Tok) {
    let (_, tt) = arr(m);
    let target = m.node_l("proxy-target");
    m.add_tok(target, tt);
    let h = m.node_l("proxy-handler");
    m.add_tok(h, handler);
    let p = m.proxies.len() as u32;
    m.proxies.push(crate::solve::proxy::ProxyRec {
        target,
        handler: h,
        ops: Default::default(),
        callable: false,
        on_callable: Vec::new(),
    });
    (p, m.tok(TokKind::Proxy(p)), tt)
}

/// Rule PXBIRTH: a Proxy the holder holds is a foreign value of the holder:
/// the birth defines on the new literal (CreateDataPropertyOrThrow on the
/// literal, 13.2.5.5 / 13.2.4.1), so no internal method of the Proxy runs
/// (no [[DefineOwnProperty]] 10.5.6, no trap, no forward). The Proxy does
/// not escape and its target gets none of the content, whether the
/// handler is a program object or ⊤ (no handler code is reached).
#[test]
fn birth_field_runs_nothing_on_a_proxy_the_holder_holds() {
    for top_handler in [false, true] {
        let mut m = copy_solver_model();
        let (born, tb) = arr(&mut m);
        let h = match top_handler {
            false => arr(&mut m).1,
            true => crate::model::TOP,
        };
        let (p, tp, tt) = proxy(&mut m, h);
        let holder = m.node_l("holder");
        m.add_tok(holder, tb);
        m.add_tok(holder, tp);
        let src = m.node_l("src");
        m.add_prim(src, prim::NUM);
        m.cons(
            holder,
            Cons::BirthField {
                key: Key::any(),
                src,
                tm: born,
            },
        );
        m.solve();
        let fb = m.field_any(tb);
        assert!(
            m.nodes[fb as usize].prim & prim::NUM != 0,
            "the born literal gets its content"
        );
        assert!(
            !m.proxies[p as usize]
                .ops
                .contains_key(&crate::solve::proxy::ProxyOp::Escape),
            "the Proxy does not escape (top handler: {top_handler})"
        );
        assert!(!m.is_escaped(tt), "the Proxy target does not escape");
        let ft = m.field_any(tt);
        assert_eq!(
            m.nodes[ft as usize].prim & prim::NUM,
            0,
            "the Proxy target gets none"
        );
    }
}

/// Control: a ⊤ sink on a node holding the Proxy is still its escape
/// (rule PXESC): the target escapes.
#[test]
fn proxy_at_a_top_sink_still_escapes() {
    let mut m = copy_solver_model();
    let (_, th) = arr(&mut m);
    let (p, tp, tt) = proxy(&mut m, th);
    let n = m.node_l("sink");
    m.add_tok(n, tp);
    let reason = m.reason("test sink");
    m.cons(n, Cons::TopSink { reason });
    m.solve();
    assert!(
        m.proxies[p as usize]
            .ops
            .contains_key(&crate::solve::proxy::ProxyOp::Escape)
    );
    assert!(m.is_escaped(tt), "the Proxy target escapes");
}

#[test]
fn proxy_accessor_waits_for_callable_target_and_preserves_identity() {
    let mut m = copy_solver_model();
    let handler = m.tok(TokKind::ObjectProto);
    let (p, px, holder_tok) = proxy(&mut m, handler);
    let holder = m.node_l("accessor holder");
    m.add_tok(holder, holder_tok);
    let f = m.node_l("accessor function");
    let key = m.atom("prop");
    m.add_tok(f, px);
    m.cons(
        f,
        Cons::Accessor {
            holder,
            key,
            setter: true,
        },
    );
    m.solve();
    assert!(
        !m.accessors.contains_key(&(holder_tok, key)),
        "non-callable setter installed"
    );
    let callable = m.tok(TokKind::Builtin(crate::model::BuiltinNs::Object));
    let target = m.proxies[p as usize].target;
    m.add_tok(target, callable);
    m.solve();
    let (_, setters) = &m.accessors[&(holder_tok, key)];
    assert!(setters.contains(&px), "late callable Proxy setter missing");
    assert!(!setters.contains(&callable), "setter lost Proxy identity");
}

#[test]
fn proxy_symbol_descriptor_replays_when_target_becomes_callable() {
    use crate::model::{BuiltinNs, NO_NODE};
    let mut m = copy_solver_model();
    let handler = m.tok(TokKind::ObjectProto);
    let (p, px, _) = proxy(&mut m, handler);
    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let o = m.node_l("global holder");
    m.add_tok(o, g);
    let key = m.node_l("symbol key");
    m.add_prim(key, prim::SYMBOL);
    let get = m.node_l("get");
    let set = m.node_l("set");
    let value = m.node_l("value");
    m.add_tok(set, px);
    let reason = m.reason("define property");
    let c = m.define_rule(crate::model::DefineAny {
        o,
        key,
        get,
        set,
        value,
        reason,
        site: u32::MAX,
        accessor: true,
        annexb: false,
        desc: NO_NODE,
        en: crate::model::NO_NODE,
    });
    for n in [o, key, get, set] {
        m.cons(n, c);
    }
    m.solve();
    assert!(
        m.symbol_descriptors.is_empty(),
        "non-callable setter installed"
    );
    let target = m.proxies[p as usize].target;
    let callable = m.tok(TokKind::Builtin(BuiltinNs::Object));
    m.add_tok(target, callable);
    m.solve();
    let global = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let &(_, setters) = m
        .symbol_descriptors
        .get(&global)
        .expect("late Symbol setter");
    assert_eq!(m.nodes[setters as usize].pts.to_sorted(), vec![px]);
}

#[test]
fn descriptor_follows_late_receiver_key_field_and_accessor() {
    let mut m = copy_solver_model();
    let (_, first) = arr(&mut m);
    let (_, later) = arr(&mut m);
    let (_, value) = arr(&mut m);
    let o = m.node_l("receiver");
    let k = m.node_l("key");
    let fields = ["value", "get", "set"].map(|name| m.node_l(name));
    m.cons(k, Cons::DescriptorKey { object: o, fields });
    let a = m.atom("first");
    let b = m.atom("later");
    let strings = m.str_set(&[a]);
    m.add_s(k, &[], prim::STR, strings);
    m.add_tok(o, first);
    m.solve();
    let v = m.field(later, b);
    m.add_tok(v, value);
    m.add_tok(o, later);
    m.solve();
    assert!(!m.nodes[fields[0] as usize].pts.contains_tok(value));
    let more = m.str_set(&[b]);
    m.add_s(k, &[], prim::STR, more);
    m.solve();
    assert!(m.nodes[fields[0] as usize].pts.contains_tok(value));
    let f = m.node_l("setter");
    let setter = m.tok(TokKind::Builtin(crate::model::BuiltinNs::Object));
    m.add_tok(f, setter);
    m.cons(
        f,
        Cons::Accessor {
            holder: o,
            key: b,
            setter: true,
        },
    );
    m.solve();
    assert!(m.nodes[fields[2] as usize].pts.contains_tok(setter));
}

#[test]
fn worker_descriptor_projects_only_matching_worker_births() {
    use crate::model::{BuiltinNs, WK_TO_STRING_TAG};
    for side in [false, true] {
        let mut m = copy_solver_model();
        m.worker_side = vec![false, side];
        let global = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
        let own = Key::Named(m.atom("self"));
        let symbol = Key::Named(m.atom(WK_TO_STRING_TAG));
        for (key, expected) in [(own, side), (symbol, false)] {
            let dst = m.node_l("descriptor value");
            crate::builtins::descriptor_birth_values(&mut m, global, key, dst);
            m.solve();
            assert_eq!(m.nodes[dst as usize].pts.contains_tok(global), expected);
        }
    }
}

#[test]
fn typed_array_descriptor_preserves_its_declared_getter() {
    use crate::model::{Native, WK_TO_STRING_TAG};
    let mut m = copy_solver_model();
    let proto = crate::builtins::realm_proto_tok(&mut m, "%TypedArray%.prototype");
    let holder = m.node_l("typed array prototype");
    m.add_tok(holder, proto);
    let symbol = Key::Named(m.atom(WK_TO_STRING_TAG));
    let fields = ["value", "get", "set"].map(|name| m.node_l(name));
    m.cons(
        holder,
        Cons::OwnDescriptor {
            key: Some(symbol),
            fields,
        },
    );
    m.solve();

    let getter = m.tok(TokKind::BuiltinFn(Native::Member {
        identity: "%TypedArray%.prototype[\"@@toStringTag\"].<get>",
        holder: None,
    }));
    assert!(m.nodes[fields[0] as usize].pts.is_empty());
    assert_eq!(m.nodes[fields[0] as usize].prim, 0);
    assert_eq!(m.nodes[fields[1] as usize].pts.to_sorted(), vec![getter]);
    assert!(m.nodes[fields[2] as usize].pts.is_empty());
}

#[test]
fn extracted_typed_array_tag_getter_runs_its_declared_effects() {
    let source = r#"
        const value = new Int8Array();
        const proto = Object.getPrototypeOf(Object.getPrototypeOf(value));
        const descriptor = Object.getOwnPropertyDescriptor(proto, Symbol.toStringTag);
        class Box { tag: any; constructor(v: any) { this.tag = v; } }
        console.log(typeof descriptor.get, new Box(descriptor.get.call(value)).tag);
    "#;
    crate::topstop::capture_on();
    let pf = facts(source);
    let stops = crate::topstop::take_captured();
    assert!(stops.is_empty(), "{stops:#?}");
    let tag = &field(tmpl(&pf, "Box"), "tag").kind;
    assert!(!tag.top && tag.prims & prim::STR != 0, "{tag:?}");
    assert_eq!(tag.prims & !(prim::STR | prim::UNDEF), 0);
}

#[test]
fn prototype_descriptor_excludes_inherited_keys_and_preserves_data_aliases() {
    use crate::model::{Native, WK_TO_STRING_TAG};
    let mut m = copy_solver_model();
    let typed = crate::builtins::realm_proto_tok(&mut m, "%TypedArray%.prototype");
    let int8 = crate::builtins::realm_proto_tok(&mut m, "Int8Array.prototype");
    let mut query = |holder, name: &str| {
        let o = m.node_l("prototype");
        m.add_tok(o, holder);
        let key = Key::Named(m.atom(name));
        let fields = ["value", "get", "set"].map(|name| m.node_l(name));
        m.cons(
            o,
            Cons::OwnDescriptor {
                key: Some(key),
                fields,
            },
        );
        m.solve();
        fields
    };
    let inherited = query(int8, WK_TO_STRING_TAG);
    let inherited_object_method = query(int8, "hasOwnProperty");
    let bytes = query(int8, "BYTES_PER_ELEMENT");
    let iter = query(typed, crate::builtins::WK_ITERATOR);
    let values = query(typed, "values");
    for absent in [inherited, inherited_object_method] {
        assert!(absent.iter().all(|n| m.nodes[*n as usize].pts.is_empty()));
    }
    assert_eq!(m.nodes[bytes[0] as usize].prim, prim::NUM);
    let f = m.tok(TokKind::BuiltinFn(Native::Member {
        identity: "%TypedArray%.prototype.values",
        holder: None,
    }));
    for fields in [iter, values] {
        assert_eq!(m.nodes[fields[0] as usize].pts.to_sorted(), vec![f]);
        assert!(m.nodes[fields[1] as usize].pts.is_empty());
    }
}

#[test]
fn prototype_descriptor_distinguishes_private_registered_and_string_keys() {
    use crate::model::{Native, SF_PREFIX};
    let mut m = copy_solver_model();
    let proto = crate::builtins::realm_proto_tok(&mut m, "node:http.IncomingMessage.prototype");
    let stream = crate::builtins::realm_proto_tok(&mut m, "node:stream.Readable.prototype");
    let runtime = crate::builtins::descriptor_prototype(&m, proto)
        .unwrap()
        .own
        .iter()
        .find(|p| p.key == "@runtime:kAttachAbortSignal")
        .unwrap();
    let private = m.runtime_symbol_atom(runtime.unique_symbol.unwrap());
    let registry = m.atom(&format!("{SF_PREFIX}nodejs.rejection"));
    let plain = m.atom("kAttachAbortSignal");
    for (holder, key, expected) in [
        (
            proto,
            private,
            Some("node:http.IncomingMessage.prototype[\"@runtime:kAttachAbortSignal\"]"),
        ),
        (proto, plain, None),
        (
            stream,
            registry,
            Some("node:stream.Readable.prototype[\"@runtime:nodejs.rejection\"]"),
        ),
        (stream, private, None),
    ] {
        let o = m.node_l("prototype");
        m.add_tok(o, holder);
        let fields = ["value", "get", "set"].map(|name| m.node_l(name));
        m.cons(
            o,
            Cons::OwnDescriptor {
                key: Some(Key::Named(key)),
                fields,
            },
        );
        m.solve();
        let wanted = expected.map(|identity| {
            m.tok(TokKind::BuiltinFn(Native::Member {
                identity,
                holder: None,
            }))
        });
        assert_eq!(
            m.nodes[fields[0] as usize].pts.to_sorted(),
            wanted.into_iter().collect::<Vec<_>>()
        );
    }
}

/// A builtin function's registered symbol key gives the value the realm
/// declares there, by its descriptor and by a read, and an unknown symbol may name that key.
#[test]
fn function_descriptor_reads_its_registered_symbol_keys() {
    use crate::model::{Native, SF_PREFIX};
    let mut m = copy_solver_model();
    let custom = m.atom(&format!("{SF_PREFIX}nodejs.util.promisify.custom"));
    let other = m.atom(&format!("{SF_PREFIX}nodejs.rejection"));
    let plain = m.atom("nodejs.util.promisify.custom");
    let unknown = m.any_symbol_shape();
    for (function, form) in [
        ("node:stream.finished", "node:stream/promises.finished"),
        (
            "node:child_process.exec",
            "node:child_process.exec.<promise form>",
        ),
        ("node:fs.exists", "node:fs.exists.<promise form>"),
    ] {
        let member = |identity| {
            TokKind::BuiltinFn(Native::Member {
                identity,
                holder: None,
            })
        };
        let t = m.tok(member(function));
        let form = m.tok(member(form));
        for (key, held) in [
            (Key::Named(custom), true),
            (Key::Any(unknown), true),
            (Key::Named(other), false),
            (Key::Named(plain), false),
        ] {
            let dst = m.node_l("descriptor value");
            crate::builtins::descriptor_birth_values(&mut m, t, key, dst);
            m.solve();
            assert_eq!(
                m.nodes[dst as usize].pts.contains_tok(form),
                held,
                "{function}"
            );
            let read = m.node_l("member read");
            crate::builtins::tok_load(&mut m, t, key, read);
            m.solve();
            assert_eq!(
                m.nodes[read as usize].pts.contains_tok(form),
                held,
                "read of {function}"
            );
        }
    }
}

#[test]
fn own_prototype_descriptor_follows_only_writes_to_its_holder() {
    use crate::builtins::{WriteValue, note_native_accessor, note_native_data_write};
    let mut m = copy_solver_model();
    let proto = crate::builtins::realm_proto_tok(&mut m, "%TypedArray%.prototype");
    let parent = m.tok(TokKind::ObjectProto);
    let getter = m.tok(TokKind::Builtin(crate::model::BuiltinNs::Array));
    let o = m.node_l("prototype");
    m.add_tok(o, proto);
    let key = Key::Named(m.atom("extra"));
    let fields = ["value", "get", "set"].map(|name| m.node_l(name));
    m.cons(
        o,
        Cons::OwnDescriptor {
            key: Some(key),
            fields,
        },
    );
    m.solve();
    note_native_accessor(&mut m, parent, Some(key), getter, false);
    m.solve();
    assert!(fields.iter().all(|n| m.nodes[*n as usize].pts.is_empty()));
    note_native_accessor(&mut m, proto, Some(key), getter, false);
    m.solve();
    assert_eq!(m.nodes[fields[1] as usize].pts.to_sorted(), vec![getter]);
    assert!(m.nodes[fields[0] as usize].pts.is_empty());
    assert_eq!(m.nodes[fields[0] as usize].prim, 0);
    for bit in [prim::NUM, prim::STR] {
        let v = m.node_l("written data");
        m.add_prim(v, bit);
        note_native_data_write(&mut m, proto, Some(key), "store", WriteValue::Value(v));
        m.solve();
    }
    assert_eq!(m.nodes[fields[0] as usize].prim, prim::NUM | prim::STR);
}
