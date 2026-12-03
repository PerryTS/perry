//! CASCADE: an operation of the realm writes the keys its algorithm names
//! and no other. A write of EVERY key of a runtime object (`Object.prototype`,
//! a builtin prototype or namespace: `Model::native_writes` under `None`)
//! makes each member read of it opaque, and the reads of those members
//! carry it on to every object they reach. Each test below is one coarse
//! model that wrote every key where the runtime writes one:
//! `Error.captureStackTrace` (own `stack` alone), the Array.prototype
//! mutators on an array-like realm object (its index keys alone), and
//! `crypto.subtle.digest` (no key of its operands).

use crate::model::{Model, TokKind};

fn solved(src: &str) -> Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 5_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g.m
}

fn realm(m: &Model, t: u32) -> bool {
    matches!(
        m.toks[t as usize],
        TokKind::ObjectProto | TokKind::NativeProto(..) | TokKind::Builtin(_)
    )
}

/// The runtime objects written under every key.
fn any_key_written(m: &Model) -> Vec<String> {
    m.native_writes
        .keys()
        .filter(|&&(t, k)| k.is_none() && t != crate::model::TOP && realm(m, t))
        .map(|&(t, _)| m.tok_name(t))
        .collect()
}

/// The runtime objects written under the key `key`.
fn written_under(m: &Model, key: &str) -> Vec<String> {
    m.native_writes
        .keys()
        .filter(|&&(t, k)| {
            t != crate::model::TOP && realm(m, t) && k.is_some_and(|a| m.atoms[a as usize] == key)
        })
        .map(|&(t, _)| m.tok_name(t))
        .collect()
}

/// F1: `Error.captureStackTrace(o)` (perry-runtime error_capture_stack.rs
/// `install_lazy_stack_accessor`) defines the own `stack` accessor of `o`
/// or throws a TypeError: on a builtin namespace or prototype that is a
/// write of `stack` alone.
#[test]
fn capture_stack_trace_on_a_realm_object_writes_stack_alone() {
    let m = solved(
        "function mark(o: any) { Error.captureStackTrace(o); }\n\
         mark(Math); mark(Object.prototype); mark(Array.prototype); mark({ a: 1 });\n\
         console.log(Math.max(1, 2), [1].indexOf(1));\n",
    );
    let any = any_key_written(&m);
    assert!(any.is_empty(), "written under every key: {any:?}");
    let stack = written_under(&m, "stack");
    assert!(!stack.is_empty(), "the own `stack` definition is recorded");
}

/// F2: ECMA-262 23.1.3.* `pop` / `shift` / `splice` / `unshift` /
/// `reverse` / `copyWithin` / `sort` on an array-like `this` delete only
/// ToString(index) keys (DeletePropertyOrThrow) and set `length`: on a
/// builtin namespace or prototype the numeric range (`#num`) and `length`,
/// no named member.
#[test]
fn array_mutators_on_a_realm_object_delete_its_indices_alone() {
    let m = solved(
        "const o: any = Math; const p: any = Object.prototype;\n\
         try { Array.prototype.pop.call(o); } catch (e) { console.log(1); }\n\
         try { Array.prototype.splice.call(p, 0, 1); } catch (e) { console.log(2); }\n\
         try { Array.prototype.reverse.call(o); } catch (e) { console.log(3); }\n\
         console.log(Math.max(1, 2), [1].indexOf(1));\n",
    );
    let any = any_key_written(&m);
    assert!(any.is_empty(), "written under every key: {any:?}");
    let num = written_under(&m, crate::model::NUM_KEY);
    assert!(!num.is_empty(), "the index deletes are recorded under #num");
}

/// F3: `crypto.subtle.digest(algorithm, data)` (perry-stdlib
/// webcrypto/digest.rs `js_webcrypto_digest`) reads `algorithm.name` and
/// copies the bytes of `data`: no operand is handed to other code, no
/// runtime object is written.
#[test]
fn subtle_digest_writes_no_runtime_object() {
    let m = solved(
        "const data = new Uint8Array([1, 2, 3]);\n\
         const algo: any = { name: \"SHA-256\" };\n\
         crypto.subtle.digest(algo, data).then((d: any) => console.log(d.byteLength));\n\
         crypto.subtle.digest(\"SHA-1\", data).then((d: any) => console.log(d.length), (e: any) => console.log(e.name));\n",
    );
    let any = any_key_written(&m);
    assert!(any.is_empty(), "written under every key: {any:?}");
}
