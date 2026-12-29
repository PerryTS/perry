//! Rule PXFULL: the Proxy operations (E9 target and
//! handler sink) have their exact ECMA-262 10.5 models: definitions
//! (PXDEFP, 10.5.6).
use super::*;

const PRE: &str = r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
"#;

/// `px` = `new Proxy(t, h)`, then `op`; the site `payload.n` is proven
/// unless `payload` reached unknown code. No Proxy part is held (E9).
fn site(t: &str, h: &str, op: &str, proven: bool) -> Result<(), String> {
    site_with(t, h, op, proven, FactsConfig::default())
}

/// `site` under `cfg` (a negative control's sabotage).
fn site_with(t: &str, h: &str, op: &str, proven: bool, cfg: FactsConfig) -> Result<(), String> {
    let src = format!(
        "{PRE}const px: any = new Proxy({t}, {{ {h} }});\n{op}\nconsole.log(payload.n); // LOOKUP_N\n"
    );
    let at = src.find("// LOOKUP_N").expect("named site");
    let line = src[..at].rfind('\n').map_or(0, |p| p + 1) as u32;
    let pf = facts_with(&src, cfg);
    let d = pf.dump_text();
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| !s.is_call && s.key == "n" && (line..at as u32).contains(&s.byte_offset))
        .collect();
    if sites.is_empty() {
        return Err(format!("missing LOOKUP_N\n{d}"));
    }
    if sites
        .iter()
        .any(|s| !matches!(s.verdict, Verdict::No(_)) != proven)
    {
        return Err(format!(
            "LOOKUP_N expected proven={proven}: {:?}\n{src}\n{d}",
            sites.iter().map(|s| &s.verdict).collect::<Vec<_>>()
        ));
    }
    if d.contains("E9 Proxy") {
        return Err(format!("a Proxy part is held (E9):\n{src}\n{d}"));
    }
    Ok(())
}

const DEF_OUT: &str = "defineProperty(t: any, k: any, d: any) { external(payload); return true; }";
const DEF_KEEP: &str = "defineProperty(t: any, k: any, d: any) { return true; }";
const DEF_VALUE: &str =
    "defineProperty(t: any, k: any, d: any) { external(d.value); return true; }";
const DEF_GET: &str = "defineProperty(t: any, k: any, d: any) { external(d.get()); return true; }";
const SET_OUT: &str = "set(t: any, k: any, v: any, r: any) { external(payload); return true; }";

/// Object.defineProperty on a Proxy runs its `defineProperty` trap.
#[test]
fn proxy_define_property_runs_the_trap() {
    let op = "Object.defineProperty(px, \"a\", { value: 1 });";
    site("{}", DEF_OUT, op, false).unwrap();
    site("{}", DEF_KEEP, op, true).unwrap();
    site("{}", DEF_OUT, "", true).unwrap();
}

/// The trap is passed a descriptor object whose `value` is the defined one.
#[test]
fn proxy_define_property_trap_sees_the_value() {
    site(
        "{}",
        DEF_VALUE,
        "Object.defineProperty(px, \"a\", { value: payload });",
        false,
    )
    .unwrap();
    site(
        "{}",
        DEF_VALUE,
        "Object.defineProperty(px, \"a\", { value: 1 });",
        true,
    )
    .unwrap();
}

/// An accessor descriptor: the trap's descriptor `get` is the getter.
#[test]
fn proxy_define_property_trap_sees_the_getter() {
    let op = "Object.defineProperty(px, \"a\", { get() { return payload; } });";
    site("{}", DEF_GET, op, false).unwrap();
    let op1 = "Object.defineProperty(px, \"a\", { get() { return 1; } });";
    site("{}", DEF_GET, op1, true).unwrap();
}

/// A definition is no [[Set]]: the `set` trap and the target's setter do
/// not run.
#[test]
fn proxy_define_property_runs_no_set() {
    let op = "Object.defineProperty(px, \"a\", { value: 1 });";
    site("{}", SET_OUT, op, true).unwrap();
    let t = "{ set a(v: any) { external(payload); } }";
    site(t, "", op, true).unwrap();
}

/// Without a trap the definition forwards to the target: its value is the
/// target's, which a later read of the Proxy forwards to.
#[test]
fn proxy_define_property_forwards_the_value_and_the_getter() {
    let op = "Object.defineProperty(px, \"a\", { value: payload }); external(px.a);";
    site("{}", "", op, false).unwrap();
    let op = "Object.defineProperty(px, \"a\", { value: 1 }); external(px.a);";
    site("{}", "", op, true).unwrap();
    let op = "Object.defineProperty(px, \"a\", { get() { return payload; } }); external(px.a);";
    site("{}", "", op, false).unwrap();
}

/// Reflect.defineProperty and Object.defineProperties run the same trap.
#[test]
fn proxy_reflect_define_and_define_properties_run_the_trap() {
    site(
        "{}",
        DEF_VALUE,
        "Reflect.defineProperty(px, \"a\", { value: payload });",
        false,
    )
    .unwrap();
    site(
        "{}",
        DEF_VALUE,
        "Reflect.defineProperty(px, \"a\", { value: 1 });",
        true,
    )
    .unwrap();
    site(
        "{}",
        DEF_VALUE,
        "Object.defineProperties(px, { a: { value: payload } });",
        false,
    )
    .unwrap();
    site(
        "{}",
        DEF_VALUE,
        "Object.defineProperties(px, { a: { value: 1 } });",
        true,
    )
    .unwrap();
}

/// A computed key: the trap runs under any key.
#[test]
fn proxy_define_property_computed_key_runs_the_trap() {
    let op = "Object.defineProperty(px, String(Math.random()), { value: payload });";
    site("{}", DEF_VALUE, op, false).unwrap();
    let op = "Object.defineProperty(px, String(Math.random()), { value: 1 });";
    site("{}", DEF_VALUE, op, true).unwrap();
}

const FN: &str = "function (this: any, x: any) { return 1; }";
const APPLY_OUT: &str = "apply(t: any, th: any, a: any) { external(payload); return 1; }";
const APPLY_ARG: &str = "apply(t: any, th: any, a: any) { external(a[0]); return 1; }";
const APPLY_THIS: &str = "apply(t: any, th: any, a: any) { external(th.q); return 1; }";

/// A call of a callable Proxy runs its `apply` trap (10.5.12).
#[test]
fn proxy_call_runs_the_apply_trap() {
    site(FN, APPLY_OUT, "px();", false).unwrap();
    site(FN, APPLY_OUT, "", true).unwrap();
    site(FN, APPLY_ARG, "px(payload);", false).unwrap();
    site(FN, APPLY_ARG, "px(1);", true).unwrap();
    site(FN, APPLY_ARG, "px(...[payload]);", false).unwrap();
    site(FN, APPLY_THIS, "({ m: px, q: payload }).m();", false).unwrap();
    site(FN, APPLY_THIS, "({ m: px, q: 1 }).m();", true).unwrap();
}

/// A Proxy whose target is not callable has no [[Call]]: no trap runs.
#[test]
fn proxy_call_of_a_non_callable_target_runs_no_trap() {
    site("{}", APPLY_OUT, "try { px(); } catch (e) {}", true).unwrap();
}

/// Without an `apply` trap the call forwards to the target with the same
/// `this` and arguments; its result is the call's.
#[test]
fn proxy_call_forwards_to_the_target() {
    let t = "function (this: any, x: any) { external(x); }";
    site(t, "", "px(payload);", false).unwrap();
    site(t, "", "px(1);", true).unwrap();
    let t = "function (this: any) { external(this.q); }";
    site(t, "", "({ m: px, q: payload }).m();", false).unwrap();
    site(t, "", "({ m: px, q: 1 }).m();", true).unwrap();
    let t = "function () { return payload; }";
    site(t, "", "external(px());", false).unwrap();
}

/// `new` of a Proxy runs its `construct` trap (10.5.13); only an object
/// result is the `new`'s.
#[test]
fn proxy_new_runs_the_construct_trap() {
    let t = "class { constructor(x: any) {} }";
    let h = "construct(t: any, a: any, nt: any) { external(a[0]); return {}; }";
    site(t, h, "new px(payload);", false).unwrap();
    site(t, h, "new px(1);", true).unwrap();
    let h = "construct(t: any, a: any, nt: any) { return payload; }";
    site(t, h, "external(new px());", false).unwrap();
    let h = "construct(t: any, a: any, nt: any) { return { k: 1 }; }";
    site(t, h, "external(new px());", true).unwrap();
}

/// Without a `construct` trap `new` forwards to the target.
#[test]
fn proxy_new_forwards_to_the_target() {
    let t = "class { constructor(x: any) { external(x); } }";
    site(t, "", "new px(payload);", false).unwrap();
    site(t, "", "new px(1);", true).unwrap();
}

/// `new` without a `construct` trap: GetPrototypeFromConstructor reads
/// `prototype` through the Proxy (its get trap); a primitive there gives
/// the new object the realm's default prototype, `%Object.prototype%`
/// (10.1.14 step 4), whose program method `f` then runs.
#[test]
fn proxy_new_primitive_prototype_gives_the_realm_default() {
    let t = "(() => { function T(this: any) {} T.prototype = Object.create(null); return T; })()";
    let f = "(Object.prototype as any).f = function () { external(payload); };\n";
    let h = "get(t: any, k: any) { return 1; }";
    site(t, h, &format!("{f}const o: any = new px(); o.f();"), false).unwrap();
}

/// Rule PXPROTO: `Object.setPrototypeOf( p, V )` runs the `setPrototypeOf`
/// trap with V (10.5.2) and forwards to the target: a [[Get]] forwarded
/// to the target then finds V's members.
#[test]
fn proxy_set_prototype_of_runs_the_trap_and_forwards() {
    let h = "setPrototypeOf(t: any, v: any) { external(v.q); return true; }";
    site("{}", h, "Object.setPrototypeOf(px, { q: payload });", false).unwrap();
    site("{}", h, "Object.setPrototypeOf(px, { q: 1 });", true).unwrap();
    let op = "Object.setPrototypeOf(px, { m() { external(payload); } }); px.m();";
    site("{}", "", op, false).unwrap();
    let op = "Object.setPrototypeOf(px, { m() { return 1; } }); px.m();";
    site("{}", "", op, true).unwrap();
}

/// Rule PXDEL: `delete p[k]` under a computed key runs the
/// `deleteProperty` trap (10.5.10) and forwards to the target.
#[test]
fn proxy_delete_computed_key_runs_the_trap() {
    let op = "delete px[String(Math.random())];";
    let h = "deleteProperty(t: any, k: any) { external(payload); return true; }";
    site("{}", h, op, false).unwrap();
    site(
        "{}",
        "deleteProperty(t: any, k: any) { return true; }",
        op,
        true,
    )
    .unwrap();
    site("{}", "", op, true).unwrap();
}

const PE_TRAP: &str = "preventExtensions(t: any) { external(payload); return true; }";
const KEYS_TRAP: &str = "ownKeys(t: any) { external(payload); return []; }";
const GOPD_TRAP: &str =
    "getOwnPropertyDescriptor(t: any, k: any) { external(payload); return undefined; }";
const DEF_TRAP: &str = "defineProperty(t: any, k: any, d: any) { external(payload); return true; }";

/// Rule PXINT: each integrity level runs exactly its traps (10.5.4,
/// 7.3.15): preventExtensions the `preventExtensions` trap; seal also
/// `ownKeys` and `defineProperty`; freeze also `getOwnPropertyDescriptor`.
#[test]
fn proxy_integrity_levels_run_their_traps() {
    let t = "{ a: 1 }";
    for (op, pe, keys, gopd, def) in [
        ("Object.preventExtensions(px);", true, false, false, false),
        ("Reflect.preventExtensions(px);", true, false, false, false),
        ("Object.seal(px);", true, true, false, true),
        ("Object.freeze(px);", true, true, true, true),
    ] {
        for (h, runs) in [
            (PE_TRAP, pe),
            (KEYS_TRAP, keys),
            (GOPD_TRAP, gopd),
            (DEF_TRAP, def),
        ] {
            site(t, h, op, !runs).unwrap_or_else(|e| panic!("{op} {h}: {e}"));
        }
    }
    site(t, "", "Object.freeze(px);", true).unwrap();
}

const IE_OUT: &str = "isExtensible(t: any) { external(payload); return true; }";
const IE_KEEP: &str = "isExtensible(t: any) { return true; }";

/// `px` over an inner Proxy with handler `h` on `{}`.
fn inner(h: &str) -> String {
    format!("new Proxy({{}}, {{ {h} }})")
}

/// Rule PXINV: the invariant checks of 10.5.x call the target's internal
/// methods; a Proxy target runs its traps there. preventExtensions (10.5.4
/// step 8) and ownKeys (10.5.11 step 9) call IsExtensible(target): the
/// inner `isExtensible` trap.
#[test]
fn proxy_invariant_checks_run_the_inner_is_extensible_trap() {
    let pe = "preventExtensions(t: any) { return true; }";
    let keys = "ownKeys(t: any) { return []; }";
    for (h, op) in [
        (pe, "Object.preventExtensions(px);"),
        (keys, "Reflect.ownKeys(px);"),
        ("has(t: any, k: any) { return false; }", "\"a\" in px;"),
    ] {
        site(&inner(IE_OUT), h, op, false).unwrap_or_else(|e| panic!("{op}: {e}"));
        site(&inner(IE_KEEP), h, op, true).unwrap_or_else(|e| panic!("{op}: {e}"));
    }
}

/// [[Get]]'s check (10.5.8 step 9) calls target.[[GetOwnProperty]](P): the
/// inner `getOwnPropertyDescriptor` trap; setPrototypeOf's (10.5.2) calls
/// target.[[GetPrototypeOf]](): the inner `getPrototypeOf` trap.
#[test]
fn proxy_invariant_checks_run_the_inner_descriptor_and_prototype_traps() {
    let gopd = "getOwnPropertyDescriptor(t: any, k: any) { external(payload); return undefined; }";
    let gopd_keep = "getOwnPropertyDescriptor(t: any, k: any) { return undefined; }";
    let get = "get(t: any, k: any) { return 1; }";
    site(&inner(gopd), get, "px.a;", false).unwrap();
    site(&inner(gopd_keep), get, "px.a;", true).unwrap();
    let gpo = "getPrototypeOf(t: any) { external(payload); return null; }";
    let gpo_keep = "getPrototypeOf(t: any) { return null; }";
    let spo = "setPrototypeOf(t: any, v: any) { return true; }";
    let op = "Object.setPrototypeOf(px, {});";
    site(&inner(gpo), spo, op, false).unwrap();
    site(&inner(gpo_keep), spo, op, true).unwrap();
}

/// Object.isExtensible / isFrozen and Reflect.isExtensible run the
/// `isExtensible` trap (10.5.3); isFrozen also `ownKeys` (7.3.16).
#[test]
fn proxy_is_extensible_runs_the_trap() {
    for op in [
        "Object.isExtensible(px);",
        "Reflect.isExtensible(px);",
        "Object.isFrozen(px);",
    ] {
        site("{}", IE_OUT, op, false).unwrap_or_else(|e| panic!("{op}: {e}"));
        site("{}", IE_KEEP, op, true).unwrap_or_else(|e| panic!("{op}: {e}"));
    }
    site("{}", KEYS_TRAP, "Object.isSealed(px);", false).unwrap();
    site("{}", KEYS_TRAP, "Object.isExtensible(px);", true).unwrap();
}

/// Object.getPrototypeOf on a Proxy runs its `getPrototypeOf` trap
/// (10.5.1); the forward gives the target's prototype.
#[test]
fn proxy_get_prototype_of_runs_the_trap_and_forwards() {
    let gpo = "getPrototypeOf(t: any) { external(payload); return null; }";
    site("{}", gpo, "Object.getPrototypeOf(px);", false).unwrap();
    site(
        "{}",
        "getPrototypeOf(t: any) { return null; }",
        "Object.getPrototypeOf(px);",
        true,
    )
    .unwrap();
    let t = "Object.create({ m() { external(payload); } })";
    site(t, "", "Object.getPrototypeOf(px).m();", false).unwrap();
    let t = "Object.create({ m() { return 1; } })";
    site(t, "", "Object.getPrototypeOf(px).m();", true).unwrap();
}

/// Object.prototype.isPrototypeOf(V) (20.1.3.3) walks V's chain with
/// [[GetPrototypeOf]]: V a Proxy, or one on its chain, runs its trap
/// (10.5.1), in every form of the call. The trap is read from the handler:
/// a getter there runs.
#[test]
fn proxy_is_prototype_of_runs_the_trap_of_the_argument() {
    const OUT: &str = "getPrototypeOf(t: any) { external(payload); return null; }";
    const KEEP: &str = "getPrototypeOf(t: any) { return null; }";
    const GET_OUT: &str = "get getPrototypeOf(): any { external(payload); return undefined; }";
    for op in [
        "Payload.prototype.isPrototypeOf(px);",
        "({} as any).isPrototypeOf(px);",
        "(Map.prototype as any).isPrototypeOf(px);",
        "(Payload as any).isPrototypeOf(px);",
        "(5 as any).isPrototypeOf(px);",
        "(Payload.prototype as any).isPrototypeOf(...[px]);",
        "Object.prototype.isPrototypeOf.call(Payload.prototype, px);",
        "Object.prototype.isPrototypeOf.apply(Payload.prototype, [px]);",
        "Reflect.apply(Object.prototype.isPrototypeOf, Payload.prototype, [px]);",
        "const f: any = Object.prototype.isPrototypeOf; f.call({}, px);",
        "Payload.prototype.isPrototypeOf(Object.create(px));",
    ] {
        site("{}", OUT, op, false).unwrap_or_else(|e| panic!("{op}: {e}"));
        site("{}", GET_OUT, op, false).unwrap_or_else(|e| panic!("getter, {op}: {e}"));
        site("{}", KEEP, op, true).unwrap_or_else(|e| panic!("{op}: {e}"));
    }
    // The receiver is only compared; no argument is converted.
    site(
        "{}",
        OUT,
        "(px as any).x; Payload.prototype.isPrototypeOf({});",
        true,
    )
    .unwrap();
}

/// `px.__proto__` is the getter of Object.prototype run on the Receiver
/// (B.2.2.1.1): px.[[GetPrototypeOf]](), its trap, not the target's.
#[test]
fn proxy_dunder_proto_read_runs_the_trap() {
    let out = "getPrototypeOf(t: any) { external(payload); return null; }";
    let keep = "getPrototypeOf(t: any) { return null; }";
    for op in ["px.__proto__;", "const { __proto__: q } = px;"] {
        site("{}", out, op, false).unwrap_or_else(|e| panic!("{op}: {e}"));
        site("{}", keep, op, true).unwrap_or_else(|e| panic!("{op}: {e}"));
    }
    let set = "setPrototypeOf(t: any, v: any) { external(payload); return true; }";
    site("{}", set, "px.__proto__ = null;", false).unwrap();
    let set = "setPrototypeOf(t: any, v: any) { return true; }";
    site("{}", set, "px.__proto__ = null;", true).unwrap();
    // An object made on the Proxy: its own [[GetPrototypeOf]] gives it.
    site("{}", out, "Object.create(px).__proto__;", true).unwrap();
    let ret = "getPrototypeOf(t: any) { return { m() { external(payload); } }; }";
    site("{}", ret, "px.__proto__.m();", false).unwrap();
}

/// EnumerateObjectProperties (14.7.5.9) of an object whose chain holds a
/// Proxy runs the Proxy's traps, also when the body reads no key.
#[test]
fn for_in_over_a_chain_with_a_proxy_runs_its_traps() {
    let body = "for (const k in o) { console.log(1); }";
    for h in [
        "getPrototypeOf(t: any) { external(payload); return null; }",
        "ownKeys(t: any) { external(payload); return []; }",
    ] {
        for o in ["Object.create(px)", "Object.create(Object.create(px))"] {
            let op = format!("const o: any = {o}; {body}");
            site("{}", h, &op, false).unwrap_or_else(|e| panic!("{h} {o}: {e}"));
        }
    }
    let keep = "getPrototypeOf(t: any) { return null; }";
    let op = format!("const o: any = Object.create(px); {body}");
    site("{}", keep, &op, true).unwrap();
}

/// Rule PXINV: a computed-key delete passes the program's key to the
/// `deleteProperty` trap (10.5.10 step 7), not any String.
#[test]
fn proxy_delete_computed_key_passes_the_key() {
    let h = "deleteProperty(t: any, k: any) { const o: any = { a: payload, b: 1 }; external(o[k]); return true; }";
    for (key, proven) in [("b", true), ("a", false)] {
        let op = format!("const kk: string = [\"{key}\"][0]; delete px[kk];");
        site("{}", h, &op, proven).unwrap_or_else(|e| panic!("{key}: {e}"));
        let op = format!("const kk: string = [\"{key}\"][0]; Reflect.deleteProperty(px, kk);");
        site("{}", h, &op, proven).unwrap_or_else(|e| panic!("Reflect {key}: {e}"));
    }
}

/// Rule PXNEWT: `Reflect.construct( p, args, newTarget )` is
/// p.[[Construct]]( args, newTarget ) (28.1.2): the `construct` trap gets
/// argArray and newTarget.
#[test]
fn proxy_reflect_construct_runs_the_construct_trap() {
    let t = "class { constructor(x: any) {} }";
    let h = "construct(t: any, a: any, nt: any) { external(a[0]); return {}; }";
    site(t, h, "Reflect.construct(px, [payload]);", false).unwrap();
    site(t, h, "Reflect.construct(px, [1]);", true).unwrap();
    let h = "construct(t: any, a: any, nt: any) { external(nt.q); return {}; }";
    let n = "class N { static q: any = payload; }\n";
    site(t, h, &format!("{n}Reflect.construct(px, [], N);"), false).unwrap();
    let n = "class N { static q: any = 1; }\n";
    site(t, h, &format!("{n}Reflect.construct(px, [], N);"), true).unwrap();
}

/// The forward Construct( target, argumentsList, newTarget ) (10.5.13
/// step 6) keeps newTarget: an inner Proxy's `construct` trap sees the
/// outer Proxy (its `nt.q` runs the outer `get` trap), and what that trap
/// returns is the `new`'s as returned, no prototype set on it.
#[test]
fn proxy_construct_forward_keeps_the_new_target() {
    let ic = "construct(t: any, a: any, nt: any) { external(nt.q); return {}; }";
    let ipx = format!("new Proxy(class {{}}, {{ {ic} }})");
    let out = "get(t: any, k: any) { return payload; }";
    let keep = "get(t: any, k: any) { return 1; }";
    site(&ipx, out, "new px();", false).unwrap();
    site(&ipx, keep, "new px();", true).unwrap();
    site(&ipx, out, "Reflect.construct(px, []);", false).unwrap();
    let ir = "new Proxy(class {}, { construct(t: any, a: any, nt: any) { return payload; } })";
    site(ir, "", "new px();", true).unwrap();
}

/// Rule PXNEWT: with a Proxy newTarget the new object's prototype is
/// Get( newTarget, "prototype" ) alone (10.1.14), here the forward to the
/// Proxy's target class (its `m`), never the constructed class's own; the
/// constructed class's (or function's) body runs on that object.
#[test]
fn proxy_new_target_prototype_comes_from_its_get() {
    let tc = "class T { constructor(x: any) { external(x); } m() { external(payload); } }\n";
    let op = format!("{tc}const o: any = Reflect.construct(T, [1], px); o.m();");
    site("class { m() { return 1; } }", "", &op, true).unwrap();
    site("class { m() { external(payload); } }", "", &op, false).unwrap();
    let t = "class { m() { return 1; } }";
    site(
        t,
        "",
        &format!("{tc}Reflect.construct(T, [payload], px);"),
        false,
    )
    .unwrap();
    let h = "get(t: any, k: any) { external(payload); return t[k]; }";
    site(t, h, &format!("{tc}Reflect.construct(T, [1], px);"), false).unwrap();
    let h = "get(t: any, k: any) { return t[k]; }";
    site(t, h, &format!("{tc}Reflect.construct(T, [1], px);"), true).unwrap();
    let f = "function F(this: any, x: any) { external(x); }\n";
    site(
        t,
        "",
        &format!("{f}Reflect.construct(F, [payload], px);"),
        false,
    )
    .unwrap();
    site(t, "", &format!("{f}Reflect.construct(F, [1], px);"), true).unwrap();
}

/// Rule PXENUM: for-in over an object whose chain holds a Proxy (14.7.5.9
/// EnumerateObjectProperties) runs the Proxy's ownKeys,
/// getOwnPropertyDescriptor and getPrototypeOf traps; the body's `o[k]`
/// reaching it is its [[Get]] with receiver `o` (the get trap).
#[test]
fn proxy_on_a_for_in_chain_runs_its_traps() {
    let body = "const o: any = Object.create(px); for (const k in o) { console.log(o[k]); }";
    for h in [
        "ownKeys(t: any) { external(payload); return []; }",
        "getOwnPropertyDescriptor(t: any, k: any) { external(payload); return undefined; }",
        "getPrototypeOf(t: any) { external(payload); return null; }",
        "get(t: any, k: any, r: any) { external(payload); return 1; }",
    ] {
        site("{ a: 1 }", h, body, false).unwrap_or_else(|e| panic!("{h}: {e}"));
    }
    let h = "get(t: any, k: any, r: any) { external(r.z); return 1; }";
    let op = "const o: any = Object.create(px); o.z = payload; for (const k in o) { console.log(o[k]); }";
    site("{ a: 1 }", h, op, false).unwrap();
    site("{ a: 1 }", "", body, true).unwrap();
    site(
        "{ a: 1 }",
        "get(t: any, k: any, r: any) { return 1; }",
        body,
        true,
    )
    .unwrap();
}

/// Rule PXSUPER: `super.m()` whose home object's prototype is a Proxy
/// (`Object.setPrototypeOf( B.prototype, px )`) is px.[[Get]]("m", this)
/// (13.3.7.3, 10.5.8): the get trap with receiver `this`, or the forward;
/// the value is called with `this`.
#[test]
fn proxy_super_home_prototype_runs_its_get() {
    let cls = "class A { m() { return 1; } }\nclass B extends A { n() { return super.m(); } }\nObject.setPrototypeOf(B.prototype, px);\n";
    let t = "{ m() { return 1; } }";
    let h = "get(t: any, k: any, r: any) { external(payload); return t[k]; }";
    site(t, h, &format!("{cls}new B().n();"), false).unwrap();
    let h = "get(t: any, k: any, r: any) { return t[k]; }";
    site(t, h, &format!("{cls}new B().n();"), true).unwrap();
    let h = "get(t: any, k: any, r: any) { external(r.q); return t[k]; }";
    site(
        t,
        h,
        &format!("{cls}const b: any = new B(); b.q = payload; b.n();"),
        false,
    )
    .unwrap();
    site(
        "{ m() { external(payload); } }",
        "",
        &format!("{cls}new B().n();"),
        false,
    )
    .unwrap();
    let t = "{ m(this: any) { external(this.q); } }";
    site(
        t,
        "",
        &format!("{cls}const b: any = new B(); b.q = payload; b.n();"),
        false,
    )
    .unwrap();
    site(
        t,
        "",
        &format!("{cls}const b: any = new B(); b.q = 1; b.n();"),
        true,
    )
    .unwrap();
}

/// Rule PXPROTO2: GetIterator( px ) (7.4.3) reads `@@iterator` with
/// px.[[Get]] (the get trap) and calls it with `this` = the Proxy.
#[test]
fn proxy_iterate_runs_its_get_and_calls_with_the_proxy() {
    let op = "for (const x of px) { console.log(x); }";
    let h = "get(t: any, k: any) { external(payload); return t[k]; }";
    let it = "{ q: 1, [Symbol.iterator](this: any) { external(this.q); return [1][Symbol.iterator](); } }";
    site(it, h, op, false).unwrap();
    site(it, "", op, true).unwrap();
    let h = "get(t: any, k: any) { return k === \"q\" ? payload : t[k]; }";
    site(it, h, op, false).unwrap();
}

/// The get trap of getProxyParameters' shape: `@@iterator` gives a generator
/// over the target, an unknown key the next positional value (`t[i++]`).
const PX_POSITIONAL: &str = "get(t: any, k: any, r: any) { if (Symbol.iterator === k) { return function* () { for (const p of t) { yield p; } }; } if (t[k] === undefined) { return t[pxi++]; } return Reflect.get(t, k, r); }";
const PX_ARRAY_PATTERN: &str = "let pxi = 0;\nconst f = ([a, b]: any): any => String(a.n) + String(b(2));\nconsole.log(f(px));";

/// Rule PX-ITER-SELF: GetIterator( px ) (7.4.3 / 7.4.2) reads `next` off
/// the result of calling px's `@@iterator` method, never off the Proxy: an
/// array pattern on a Proxy whose get trap answers `next` positionally
/// (a builtin, `Math.abs`) never calls that answer with `this` = the Proxy.
#[test]
#[ignore = "open: a wider answer than the exact one, sound: this harness does not run the generator transform, so a yield escapes its value, and a function a get trap returns for every key counts as called"]
fn proxy_is_never_its_own_iterator() {
    let t = "[payload, Math.abs]";
    site(t, PX_POSITIONAL, PX_ARRAY_PATTERN, true).unwrap();
    let for_of = "let pxi = 0;\nfor (const x of px) { console.log(x === payload); }";
    site(t, PX_POSITIONAL, for_of, true).unwrap();
    // No positional answer: `next` through the trap is nothing callable.
    let h = "get(t: any, k: any, r: any) { if (Symbol.iterator === k) { return function* () { for (const p of t) { yield p; } }; } return Reflect.get(t, k, r); }";
    site(t, h, PX_ARRAY_PATTERN, true).unwrap();
    // A Proxy without a callable `@@iterator` throws a TypeError (7.4.2
    // step 1 / 7.4.3 step 3); the `next` its trap would give is never called.
    let h = "get(t: any, k: any) { if (Symbol.iterator === k) { return undefined; } return (x: any) => { external(payload); return { done: true }; }; }";
    site("{}", h, "const [a]: any = px; console.log(a);", true).unwrap();
    site("{}", h, "for (const x of px) { console.log(x); }", true).unwrap();
}

/// Negative control `PERRY_FACTS_SABOTAGE=px_iter_self`: the Proxy kept as
/// its own iterator again, the positional `next` (the builtin with `this` =
/// the Proxy, which has no Proxy model) escapes the Proxy and its target.
#[test]
fn proxy_is_never_its_own_iterator_sabotage() {
    let cfg = || FactsConfig {
        sabotage: Some("px_iter_self".into()),
        ..FactsConfig::default()
    };
    site_with(
        "[payload, Math.abs]",
        PX_POSITIONAL,
        PX_ARRAY_PATTERN,
        false,
        cfg(),
    )
    .unwrap();
    let h = "get(t: any, k: any) { if (Symbol.iterator === k) { return undefined; } return (x: any) => { external(payload); return { done: true }; }; }";
    site_with(
        "{}",
        h,
        "const [a]: any = px; console.log(a);",
        false,
        cfg(),
    )
    .unwrap();
}

/// InstanceofOperator( V, px ) (13.10.2): `@@hasInstance` and
/// OrdinaryHasInstance's `prototype` are px.[[Get]]s (the get trap).
#[test]
fn proxy_instanceof_runs_its_get() {
    let op = "console.log(({}) instanceof px);";
    let h = "get(t: any, k: any) { external(payload); return (v: any) => false; }";
    site("class {}", h, op, false).unwrap();
    let h = "get(t: any, k: any) { return (v: any) => { external(v); return false; }; }";
    site("class {}", h, "console.log(payload instanceof px);", false).unwrap();
    site(
        "class {}",
        "get(t: any, k: any) { return (v: any) => false; }",
        op,
        true,
    )
    .unwrap();
    // `@@hasInstance` undefined: OrdinaryHasInstance reads `prototype`.
    let h =
        "get(t: any, k: any) { if (k === \"prototype\") { external(payload); } return undefined; }";
    site("class {}", h, op, false).unwrap();
    site(
        "class {}",
        "get(t: any, k: any) { return undefined; }",
        op,
        true,
    )
    .unwrap();
}

/// StructuredSerialize of a Proxy throws a DataCloneError before any
/// internal method runs: no trap.
#[test]
fn proxy_structured_clone_runs_no_trap() {
    let h = "get(t: any, k: any) { external(payload); return t[k]; }";
    site(
        "{ a: 1 }",
        h,
        "try { structuredClone(px); } catch (e) {}",
        true,
    )
    .unwrap();
}

/// Rule PXESC: a Proxy that reaches unknown code may have every internal
/// method run there with unknown operands: each trap runs with `this` = the
/// handler and the target, and the target escapes (the forwards). A
/// builtin run with `this` = the Proxy (`Array.prototype[@@iterator]`,
/// `Function.prototype[@@hasInstance]`) and a receiver handed to unknown
/// code reach it so; no Proxy part is held (E9).
#[test]
fn proxy_escape_runs_its_traps_with_unknown_operands() {
    let has = "has(t: any, k: any) { external(payload); return true; }";
    site("{ a: 1 }", has, "external(px);", false).unwrap();
    site("{ a: 1 }", "", "external(px);", true).unwrap();
    site("{ a: payload }", "", "external(px);", false).unwrap();
    let op = "for (const x of px) { console.log(x); }";
    site("[1]", "", op, true).unwrap();
    site("[1]", "get(t: any, k: any) { return t[k]; }", op, true).unwrap();
    let op = "console.log(({}) instanceof px);";
    site("class {}", "", op, true).unwrap();
    site("class {}", "get(t: any, k: any) { return t[k]; }", op, true).unwrap();
    let th = "apply(t: any, th: any, a: any) { external(th); return 1; }";
    site(FN, th, "({ m: px, q: payload }).m();", false).unwrap();
    site(FN, th, "({ m: px, q: 1 }).m();", true).unwrap();
}

/// OrdinaryHasInstance( C, px ) (7.3.22): the walk of the left side's chain
/// is O.[[GetPrototypeOf]](), on a Proxy its `getPrototypeOf` trap (10.5.1),
/// also for a Proxy on the chain of the left side, and the walk goes on
/// from what the trap returns.
#[test]
fn proxy_instanceof_left_runs_its_get_prototype_of() {
    let h = "getPrototypeOf(t: any) { external(payload); return null; }";
    let op = "class C {}\nconsole.log(px instanceof C);";
    site("{}", h, op, false).unwrap();
    site("{}", "", op, true).unwrap();
    let op = "class C {}\nconsole.log(Object.create(px) instanceof C);";
    site("{}", h, op, false).unwrap();
    site("{}", "", op, true).unwrap();
    let inner = format!("getPrototypeOf(t: any) {{ return new Proxy({{}}, {{ {h} }}); }}");
    site(
        "{}",
        &inner,
        "class C {}\nconsole.log(px instanceof C);",
        false,
    )
    .unwrap();
}

/// Rule PXESC: a rule with no Proxy model yet (`Object.values`, an object
/// spread) is the Proxy's escape, named by the rule: each trap runs with
/// unknown operands; no Proxy part is held (E9).
#[test]
fn proxy_unmodeled_rule_is_its_escape() {
    let get = "get(t: any, k: any) { external(payload); return 1; }";
    for op in ["console.log(Object.values(px));", "console.log({ ...px });"] {
        site("{ a: 1 }", get, op, false).unwrap();
        site("{ a: 1 }", "", op, true).unwrap();
    }
}

/// Rule PXOWN: EnumerableOwnProperties (Object.values, Object.entries) and
/// CopyDataProperties (`{ ...px }`, Object.assign) of a Proxy run its
/// `ownKeys`, `getOwnPropertyDescriptor` and `get` traps; the values reach
/// the result, and nothing of the target escapes.
#[test]
fn proxy_own_values_and_copy_run_the_traps() {
    let traps = [
        "get(t: any, k: any) { external(payload); return 1; }",
        "ownKeys(t: any) { external(payload); return []; }",
        "getOwnPropertyDescriptor(t: any, k: any) { external(payload); return undefined; }",
    ];
    for op in [
        "const v: any = Object.values(px);",
        "const v: any = Object.entries(px);",
        "const v: any = { ...px };",
        "const v: any = Object.assign({}, px);",
    ] {
        for h in traps {
            site("{ a: 1 }", h, op, false).unwrap();
        }
        // The values reach the result (sound) ...
        site("{ a: payload }", "", &format!("{op}\nexternal(v);"), false).unwrap();
        let get = "get(t: any, k: any) { return payload; }";
        site("{ a: 1 }", get, &format!("{op}\nexternal(v);"), false).unwrap();
        // ... and nothing else: the target does not escape.
        site("{ a: payload }", "", op, true).unwrap();
        site("{ a: payload }", get, op, true).unwrap();
    }
}

/// Rule PXOWN: Object.getOwnPropertyDescriptors / getOwnPropertyDescriptor
/// of a Proxy: the `getOwnPropertyDescriptor` trap's result fields are the
/// descriptors' values; without the trap the target's own.
#[test]
fn proxy_own_descriptors_run_the_trap() {
    let gopd = "getOwnPropertyDescriptor(t: any, k: any) { return { value: payload, configurable: true, enumerable: true, writable: true }; }";
    for op in [
        "const v: any = Object.getOwnPropertyDescriptors(px);",
        "const v: any = Object.getOwnPropertyDescriptor(px, \"a\");",
    ] {
        site("{ a: 1 }", gopd, &format!("{op}\nexternal(v);"), false).unwrap();
        site("{ a: payload }", "", &format!("{op}\nexternal(v);"), false).unwrap();
        site("{ a: payload }", "", op, true).unwrap();
        site("{ a: 1 }", gopd, op, true).unwrap();
    }
}

/// Rule PXOWN: the `get` of an accessor descriptor the
/// `getOwnPropertyDescriptor` trap returns is handed out by
/// Object.getOwnPropertyDescriptor(s).
#[test]
fn proxy_own_descriptor_accessor_is_the_traps() {
    let gopd = "getOwnPropertyDescriptor(t: any, k: any) { return { get() { return payload; }, configurable: true, enumerable: true }; }";
    for op in [
        "const v: any = Object.getOwnPropertyDescriptors(px);",
        "const v: any = Object.getOwnPropertyDescriptor(px, \"a\");",
    ] {
        site("{ a: 1 }", gopd, &format!("{op}\nexternal(v);"), false).unwrap();
        site("{ a: 1 }", gopd, op, true).unwrap();
    }
}

/// Rule PXOWN: Object.defineProperties( o, px ) reads the descriptors off
/// the Proxy with its `ownKeys`, `getOwnPropertyDescriptor` and `get`
/// traps and defines them on `o`; nothing of the target escapes.
#[test]
fn proxy_define_properties_map_runs_the_traps() {
    let op = "const o: any = {};\nObject.defineProperties(o, px);";
    let out = format!("{op}\nexternal(o);");
    for h in [
        "get(t: any, k: any) { external(payload); return { value: 1 }; }",
        "ownKeys(t: any) { external(payload); return []; }",
        "getOwnPropertyDescriptor(t: any, k: any) { external(payload); return undefined; }",
    ] {
        site("{ a: { value: 1 } }", h, op, false).unwrap();
    }
    let get = "get(t: any, k: any) { return { value: payload, enumerable: true }; }";
    site("{ a: { value: 1 } }", get, &out, false).unwrap();
    site("{ a: { value: payload } }", "", &out, false).unwrap();
    site("{ a: { value: payload } }", "", op, true).unwrap();
    site("{ a: { value: 1 } }", get, op, true).unwrap();
}

/// Rule PXOWN: Array.from( px ) of a Proxy without `@@iterator` reads it as
/// an array-like through its `get` trap (`length`, each index); the
/// elements reach the result, nothing of the target escapes.
#[test]
fn proxy_array_from_array_like_runs_the_get_trap() {
    let op = "const v: any = Array.from(px);";
    let out = format!("{op}\nexternal(v);");
    let tg = "{ length: 1, 0: payload }";
    let ext = "get(t: any, k: any) { external(payload); return 1; }";
    site("{ length: 1 }", ext, op, false).unwrap();
    let get = "get(t: any, k: any) { return k === \"length\" ? 1 : payload; }";
    site("{ length: 1 }", get, &out, false).unwrap();
    site(tg, "", &out, false).unwrap();
    site(tg, "", op, true).unwrap();
    site("{ length: 1 }", get, op, true).unwrap();
}

/// Rule PXASSIGN: `Object.assign( px, s )` (20.1.2.1 step 4.b.iii.2.b)
/// is Set( px, key, v, true ) per copied key: the `set` trap with the
/// value, or without a trap the forward to the target; the target itself
/// does not escape.
#[test]
fn proxy_assign_target_runs_the_set_trap() {
    let set_v = "set(t: any, k: any, v: any, r: any) { external(v); return true; }";
    site("{}", SET_OUT, "Object.assign(px, { a: 1 });", false).unwrap();
    site("{}", set_v, "Object.assign(px, { a: payload });", false).unwrap();
    site("{}", set_v, "Object.assign(px, { a: 1 });", true).unwrap();
    // No trap: the target gets the value (the forward), nothing escapes.
    site("{ b: payload }", "", "Object.assign(px, { a: 1 });", true).unwrap();
    site(
        "{}",
        "",
        "Object.assign(px, { a: payload });\nexternal(px.a);",
        false,
    )
    .unwrap();
    site("{}", "", "Object.assign(px, { a: payload });", true).unwrap();
}

/// A copied key the model does not name (a computed store into the
/// source) is a Set of some key on the Proxy: the trap sees its value.
#[test]
fn proxy_assign_target_unnamed_key_runs_the_set_trap() {
    let set_v = "set(t: any, k: any, v: any, r: any) { external(v); return true; }";
    let src =
        |v: &str| format!("const s: any = {{}};\ns[process.argv[2]] = {v};\nObject.assign(px, s);");
    site("{}", set_v, &src("payload"), false).unwrap();
    site("{}", set_v, &src("1"), true).unwrap();
    site("{ b: payload }", "", &src("1"), true).unwrap();
}

/// Rule PXENUMV: a for-in copy watches what an object holds under keys no
/// name lists (ENUM3 `EnumKeyAny`); a Proxy among those values is a value,
/// not an operand: no internal method of it runs and it does not escape.
#[test]
fn pxenumv_proxy_value_under_unknown_key_of_forin_copy_does_not_escape() {
    let copy = "const o: any = {};\nconst k: string = String(Date.now());\no[k] = px;\nconst c: any = {};\nfor (const key in o) c[key] = o[key];";
    site("{ a: payload }", "", copy, true).unwrap();
    let get = "get(t: any, k: any) { external(payload); return 1; }";
    site("{ a: 1 }", get, copy, true).unwrap();
    // Control: the copy reaches unknown code: the Proxy escapes (sound).
    site(
        "{ a: payload }",
        "",
        &format!("{copy}\nexternal(c);"),
        false,
    )
    .unwrap();
    // Control: a Proxy subject runs its traps (its own rules).
    let subj = "const c: any = {};\nfor (const key in px) c[key] = px[key];";
    site("{ a: 1 }", get, subj, false).unwrap();
}

/// Rule PXCLASS (`Cons::proxy_operand`): `op` uses `px` only where no
/// internal method of it runs; the ordinary rule decides and nothing
/// escapes. The control hands `px` to unknown code: it escapes (sound).
fn pxclass(t: &str, op: &str) {
    site(t, "", op, true).unwrap();
    site(t, "", &format!("{op}\nexternal(px);"), false).unwrap();
}

/// PX-VIEW (`ViewedBuffer`, `ShareBuffer`): a TypedArray constructor tests
/// its argument's own internal slots (23.2.5.1 step 6.b); a Proxy has none
/// and gets a fresh buffer. Its `length` and index reads are the get trap.
#[test]
fn pxclass_typed_array_ctor_argument_is_no_operand() {
    pxclass(
        "{ a: payload, length: 0 }",
        "const ta = new Int32Array(px);\nconsole.log(ta.length, ta.buffer.byteLength);",
    );
}

/// `NotBuffer`: a failed `v instanceof ArrayBuffer` (perry-runtime: the
/// buffer brand of the Proxy's target, no trap); the Proxy takes the false
/// side.
#[test]
fn pxclass_failed_instanceof_array_buffer_is_no_operand() {
    pxclass(
        "{ a: payload }",
        "const v: any = process.argv.length > 9 ? px : new ArrayBuffer(4);\nif (!(v instanceof ArrayBuffer)) console.log(typeof v);",
    );
}

/// `ThisFrom`: a Proxy as a literal's method value is no closure; its
/// [[Call]] binds `this` at each call.
#[test]
fn pxclass_literal_method_value_is_no_operand() {
    pxclass(
        "{ a: payload }",
        "const lit: any = { m: px };\nconsole.log(typeof lit.m);",
    );
}

/// `OwnTest`: the callee of `H.call(o, k)` is tested by identity; a Proxy
/// refutes the test, and the read is the ordinary one.
#[test]
fn pxclass_own_test_callee_is_no_operand() {
    pxclass(
        "{ a: payload }",
        "const H: any = process.argv.length > 9 ? px : Object.prototype.hasOwnProperty;\nconst o: any = { x: 1 };\nconst k: string = String(Date.now());\nif (H.call(o, k)) console.log(o[k] === 1);",
    );
}

/// `OwnGate`: a Proxy written over `Object.hasOwn` reaches the gate's
/// invalidation node; the gate restores the ordinary read.
#[test]
fn pxclass_own_gate_value_is_no_operand() {
    pxclass(
        "{ a: payload }",
        "(Object as any).hasOwn = px;\nconst o: any = { x: 1 };\nconst k: string = String(Date.now());\nif (Object.hasOwn(o, k)) console.log(o[k] === 1);",
    );
}

/// `IdxOwnLoad` on a Proxy receiver: `px[k]` after `Object.hasOwn(px, k)`
/// is p.[[Get]]( k ) (10.5.8), the IdxLoad arm's get trap and forward.
#[test]
fn pxclass_own_guarded_read_of_a_proxy_runs_the_get_trap() {
    let op = "const k: string = String(Date.now());\nif (Object.hasOwn(px, k)) console.log(px[k] === 1);";
    pxclass("{ a: payload }", op);
    // The get trap runs: what it hands to unknown code escapes.
    let get = "get(t: any, k: any) { external(payload); return 1; }";
    site("{ a: 1 }", get, op, false).unwrap();
}
