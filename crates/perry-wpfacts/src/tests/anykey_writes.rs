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

/// The `PERRY_FACTS_STOP_ON_ANYKEY` check (`topstop::capture_anykey_on`) on
/// `src`, solved whole program under the work bound `bound` (`Some(small)`:
/// past the switch, widened): the any-key write blocks it captured, and
/// whether the solve widened.
fn anykey_blocks(src: &str, bound: Option<u64>) -> (Vec<String>, bool) {
    crate::topstop::capture_anykey_on();
    let mut cfg = crate::FactsConfig::default();
    cfg.max_work = bound;
    let pf = super::facts_with(src, cfg);
    (crate::topstop::take_captured(), pf.stats.widened)
}

const CAPTURE_STACK: &str = "function mark(o: any) { Error.captureStackTrace(o); }\n\
     mark(Math); mark(Object.prototype); mark(Array.prototype); mark({ a: 1 });\n\
     console.log(Math.max(1, 2), [1].indexOf(1));\n";
const ARRAY_MUTATORS: &str = "const o: any = Math; const p: any = Object.prototype;\n\
     try { Array.prototype.pop.call(o); } catch (e) { console.log(1); }\n\
     try { Array.prototype.splice.call(p, 0, 1); } catch (e) { console.log(2); }\n\
     try { Array.prototype.reverse.call(o); } catch (e) { console.log(3); }\n\
     console.log(Math.max(1, 2), [1].indexOf(1));\n";
/// Q1 (NATIVE-SITE): one call runs two `Object` statics, `create` and
/// `defineProperty`; the descriptor value handed to `defineProperty` is a
/// builtin namespace. Neither static writes it: `create` defines the keys
/// of its properties argument on the object it makes (ECMA-262 20.1.2.2),
/// `defineProperty` the key `k` of its target (20.1.2.4).
const TWO_STATICS: &str = "const fs: any[] = [Object.create, Object.defineProperty];\n\
     const target: any = { a: 1 };\n\
     const out: any[] = [];\n\
     for (const f of fs) { try { out.push(f(target, \"k\", { value: Math, configurable: true })); } catch (e) { out.push(e); } }\n\
     console.log(out.length, Math.max(1, 2), target.k);\n";
/// NATIVE-RUN: one call site applies `Array.prototype.pop` to a program
/// array-like and to a builtin namespace. On the program object the model
/// keeps the E7 delete; on `Math` it deletes the index keys alone (CASCADE
/// F2). Past the work bound the two runs at the call must not share the
/// receiver node, or the program run's E7 reaches `Math`.
const SHARED_RECEIVERS: &str = "function popIt(o: any) { try { return Array.prototype.pop.call(o); } catch (e) { return e; } }\n\
     const objs: any[] = [{ 0: 1, length: 1 }, Math, { 0: 2, 1: 3, length: 2 }];\n\
     const out: any[] = [];\n\
     for (const o of objs) { out.push(popIt(o)); }\n\
     console.log(out.length, Math.max(1, 2), [1].indexOf(1));\n";

/// PROCON4 exact keys (next console-dim.external.js): a data define on
/// `console` whose key is one of finitely many String constants replaces
/// the own property under that key alone (ECMA-262 20.1.2.4 step 2,
/// ToPropertyKey of a String is that String, 7.1.19).
const CONSOLE_DEFINE: &str = "function patch(name: string) {\n\
       const d: any = Object.getOwnPropertyDescriptor(console, name);\n\
       if (d && typeof d.value === \"function\") {\n\
         const orig = d.value;\n\
         const w = function (this: any, ...a: any[]) { return orig.apply(this, a); };\n\
         Object.defineProperty(console, name, { value: w });\n\
       }\n\
     }\n\
     patch(\"error\"); patch(\"log\"); patch(\"warn\");\n\
     console.log(Math.max(1, 2));\n";

#[test]
fn console_define_under_constant_keys_writes_those_keys_alone() {
    let m = solved(CONSOLE_DEFINE);
    let any = any_key_written(&m);
    assert!(any.is_empty(), "written under every key: {any:?}");
    for k in ["error", "log", "warn"] {
        let w = written_under(&m, k);
        assert!(!w.is_empty(), "{k}: the named define is recorded");
    }
}

/// Annex B `__defineGetter__` on a runtime object (pino proto.js): B.2.2.2
/// defines under ToPropertyKey(P) alone, and only a callable getter (step
/// 2). A literal key and a key of String constants name their keys; an
/// object key with a getter that is no function throws and defines nothing.
const ANNEXB_REALM: &str = "function def(k: string) { (Math as any).__defineGetter__(k, function () { return 1; }); }\n\
     def(\"a\"); def(\"b\");\n\
     (Math as any).__defineGetter__(\"c\", function () { return 2; });\n\
     try { (Object as any).__defineGetter__({ x: 1 }, Object.prototype); } catch (e) { console.log(e); }\n\
     console.log(Math.max(1, 2), (Math as any).a, (Math as any).c);\n";

#[test]
fn annexb_define_on_a_realm_object_writes_its_keys_alone() {
    let m = solved(ANNEXB_REALM);
    let any = any_key_written(&m);
    assert!(any.is_empty(), "written under every key: {any:?}");
    for k in ["a", "b", "c"] {
        assert!(
            !written_under(&m, k).is_empty(),
            "{k}: the named define is recorded"
        );
    }
}

/// The check finds a program's own store under a key it does not name onto
/// a builtin namespace (the runtime writes ToPropertyKey(k), which may be
/// any key), with its program position.
#[test]
fn the_anykey_check_names_a_store_under_an_unknown_key() {
    let (b, _) = anykey_blocks(
        "const k = String(Math.random());\n(Math as any)[k] = 1;\nconsole.log(Math.max(1, 2));\n",
        None,
    );
    assert!(
        b.iter()
            .any(|b| b.starts_with("ANYKEY ") && b.contains("Math") && b.contains("where:   t.ts")),
        "{b:?}"
    );
}

/// The check on every fixture above, in the full solve and past the work
/// bound (widened): no runtime object is written under every key.
#[test]
fn the_anykey_check_passes_on_the_fixtures() {
    for src in [
        CAPTURE_STACK,
        ARRAY_MUTATORS,
        TWO_STATICS,
        SHARED_RECEIVERS,
        CONSOLE_DEFINE,
        ANNEXB_REALM,
    ] {
        for bound in [None, Some(1_000)] {
            let (b, widened) = anykey_blocks(src, bound);
            assert_eq!(widened, bound.is_some(), "{src}");
            assert!(b.is_empty(), "bound {bound:?}: {src}\n{}", b.join("\n"));
        }
    }
}
