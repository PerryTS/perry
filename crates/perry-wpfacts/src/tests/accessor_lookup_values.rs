//! Annex B lookup reads accessor function values; it does not invoke properties.
use super::*;

fn lookup_site(src: &str, proven: bool) -> Result<(), String> {
    let at = src.find("// LOOKUP_N").expect("named site");
    let line = src[..at].rfind('\n').map_or(0, |p| p + 1) as u32;
    let pf = facts(src);
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| !s.is_call && s.key == "n" && (line..at as u32).contains(&s.byte_offset))
        .collect();
    if sites.is_empty() {
        return Err(format!("missing LOOKUP_N\n{}", pf.dump_text()));
    }
    if sites
        .iter()
        .any(|s| !matches!(s.verdict, Verdict::No(_)) != proven)
    {
        return Err(format!(
            "LOOKUP_N expected proven={proven}: {:?}\n{}",
            sites.iter().map(|s| &s.verdict).collect::<Vec<_>>(),
            pf.dump_text()
        ));
    }
    Ok(())
}

#[test]
fn accessor_lookup_unused_query_does_not_run_unrelated_methods() {
    let mut failures = Vec::new();
    for receiver in ["{}", "[]", "function target() {}", "/x/.exec"] {
        for method in ["__lookupGetter__", "__lookupSetter__"] {
            let src = format!(
                r#"
declare function external(x: unknown): void;
class Payload {{ n = 1; }}
const payload = new Payload();
const receiver = {receiver};
receiver.extra = () => external(payload);
receiver.{method}("missing");
console.log(payload.n); // LOOKUP_N
"#
            );
            if let Err(e) = lookup_site(&src, true) {
                failures.push(format!(
                    "{receiver}.{method}: {}",
                    e.lines().next().unwrap()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "unused lookups: {failures:?}");
}

#[test]
fn accessor_lookup_returns_getter_functions_from_every_install_form() {
    let mut failures = Vec::new();
    for setup in [
        "const receiver = { get x() { return payload; } };",
        "class Holder { get x() { return payload; } } const receiver = new Holder();",
        "class Base { get x() { return payload; } } class Holder extends Base {} const receiver = new Holder();",
        "const receiver = {}; Object.defineProperty(receiver, 'x', { get: () => payload });",
        "const receiver = {}; receiver.__defineGetter__('x', () => payload);",
    ] {
        let src = format!(
            r#"
class Payload {{ n = 1; }}
const payload = new Payload();
{setup}
const getter = receiver.__lookupGetter__("x");
const value = getter.call(receiver);
console.log(value.n); // LOOKUP_N
"#
        );
        if let Err(e) = lookup_site(&src, true) {
            failures.push(format!("{setup}: {}", e.lines().next().unwrap()));
        }
    }
    assert!(failures.is_empty(), "getter values: {failures:?}");
}

#[test]
fn accessor_lookup_late_install_reaches_an_existing_query() {
    lookup_site(
        r#"
class Payload { n = 1; }
const payload = new Payload();
const receiver = {};
function query() { return receiver.__lookupGetter__("x"); }
query();
receiver.__defineGetter__("x", () => payload);
const getter = query();
const value = getter.call(receiver);
console.log(value.n); // LOOKUP_N
"#,
        true,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_data_and_opposite_accessor_shadow_the_inherited_getter() {
    let mut failures = Vec::new();
    for member in ["x = 0;", "set x(value) {}"] {
        let src = format!(
            r#"
declare function external(x: unknown): void;
class Payload {{ n = 1; }}
const payload = new Payload();
class Base {{ get x() {{ external(this.payload); return 0; }} }}
class Holder extends Base {{ {member} }}
const receiver = new Holder();
receiver.payload = payload;
receiver.extra = () => external(payload);
const getter = receiver.__lookupGetter__("x");
if (getter) getter.call(receiver);
console.log(payload.n); // LOOKUP_N
"#
        );
        if let Err(e) = lookup_site(&src, true) {
            failures.push(format!("{member}: {}", e.lines().next().unwrap()));
        }
    }
    assert!(failures.is_empty(), "descriptor shadows: {failures:?}");
}

#[test]
fn accessor_lookup_real_returned_getter_calls_remain_unproven() {
    lookup_site(
        r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
const receiver = { payload, get x() { external(this.payload); return 0; } };
const getter = receiver.__lookupGetter__("x");
getter.call(receiver);
console.log(payload.n); // LOOKUP_N
"#,
        false,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_real_returned_setter_calls_remain_unproven() {
    let mut failures = Vec::new();
    for setup in [
        "const receiver = { set x(value) { external(value); } };",
        "class Holder { set x(value) { external(value); } } const receiver = new Holder();",
        "const receiver = {}; Object.defineProperty(receiver, 'x', { set: (value) => external(value) });",
        "const receiver = {}; receiver.__defineSetter__('x', (value) => external(value));",
    ] {
        let src = format!(
            r#"
declare function external(x: unknown): void;
class Payload {{ n = 1; }}
const payload = new Payload();
{setup}
const setter = receiver.__lookupSetter__("x");
setter.call(receiver, payload);
console.log(payload.n); // LOOKUP_N
"#
        );
        if let Err(e) = lookup_site(&src, false) {
            failures.push(format!("{setup}: {}", e.lines().next().unwrap()));
        }
    }
    assert!(failures.is_empty(), "setter calls: {failures:?}");
}

#[test]
fn accessor_lookup_unknown_key_keeps_every_matching_getter() {
    lookup_site(
        r#"
declare function external(x: unknown): unknown;
class Payload { n = 1; }
const payload = new Payload();
const receiver = { get x() { return payload; }, get y() { return external(0); } };
const getter = receiver.__lookupGetter__(process.argv[0]);
const value = getter.call(receiver);
console.log(value.n); // LOOKUP_N
"#,
        false,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_unknown_receiver_keeps_unknown_callable_results() {
    lookup_site(
        r#"
declare function unknown(): any;
class Payload { n = 1; }
const payload = new Payload();
const getter = unknown().__lookupGetter__("x");
getter.call(null, payload);
console.log(payload.n); // LOOKUP_N
"#,
        false,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_key_coercion_keeps_its_real_effects() {
    lookup_site(
        r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
const key = { toString() { external(payload); return "x"; } };
const receiver = {};
receiver.__lookupGetter__(key);
console.log(payload.n); // LOOKUP_N
"#,
        false,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_opaque_accessor_stays_unproven() {
    lookup_site(
        r#"
declare function unknown(): any;
const receiver = {};
receiver.__defineGetter__("x", unknown());
const getter = receiver.__lookupGetter__("x");
const value = getter.call(receiver);
console.log(value.n); // LOOKUP_N
"#,
        false,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_proxy_descriptor_traps_keep_their_real_effects() {
    lookup_site(r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
const receiver = new Proxy({}, { getOwnPropertyDescriptor(target, key) { external(payload); return undefined; } });
receiver.__lookupGetter__("x");
console.log(payload.n); // LOOKUP_N
"#, false).unwrap();
}

/// B.2.2.4: an absent own descriptor goes on with O.[[GetPrototypeOf]](),
/// on a Proxy its `getPrototypeOf` trap (10.5.1).
#[test]
fn accessor_lookup_proxy_prototype_trap_keeps_its_real_effects() {
    lookup_site(
        r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
const receiver = new Proxy({}, { getPrototypeOf(target) { external(payload); return null; } });
receiver.__lookupGetter__("x");
console.log(payload.n); // LOOKUP_N
"#,
        false,
    )
    .unwrap();
}

/// The `set` field of the descriptor the trap returns is what
/// `__lookupSetter__` returns (B.2.2.5 step 3.b.i).
#[test]
fn accessor_lookup_proxy_descriptor_trap_setter_is_returned() {
    lookup_site(r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
const receiver = new Proxy({}, { getOwnPropertyDescriptor(target, key) { return { set: (v: unknown) => external(payload), configurable: true }; } });
const s = receiver.__lookupSetter__("x");
s(1);
console.log(payload.n); // LOOKUP_N
"#, false).unwrap();
}

/// Without traps, [[GetOwnProperty]] and [[GetPrototypeOf]] forward to the
/// target: its own getter is returned, and calling it runs it.
#[test]
fn accessor_lookup_proxy_without_traps_returns_the_target_getter() {
    lookup_site(
        r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
const receiver = new Proxy({ get x() { external(payload); return 0; } }, {});
const g = receiver.__lookupGetter__("x");
g();
console.log(payload.n); // LOOKUP_N
"#,
        false,
    )
    .unwrap();
}

/// Without traps and without a getter on the target's chain, nothing runs.
#[test]
fn accessor_lookup_proxy_without_traps_runs_nothing() {
    lookup_site(
        r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
const receiver = new Proxy({}, {});
receiver.__lookupGetter__("x");
console.log(payload.n); // LOOKUP_N
"#,
        true,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_primitive_key_coercion_keeps_its_real_effects() {
    for receiver in ["1", "true", "'s'"] {
        for method in ["__lookupGetter__", "__lookupSetter__"] {
            lookup_site(
                &format!(
                    r#"
declare function external(x: unknown): void;
class Payload {{ n = 1; }}
const payload = new Payload();
const key = {{ toString() {{ external(payload); return "x"; }} }};
const receiver = {receiver};
receiver.{method}(key);
console.log(payload.n); // LOOKUP_N
"#
                ),
                false,
            )
            .unwrap();
        }
    }
}

#[test]
fn accessor_lookup_unused_query_does_not_run_the_accessor() {
    for setup in [
        "const receiver = { get x() { external(payload); return 0; } };",
        "class Holder { get x() { external(payload); return 0; } } const receiver = new Holder();",
        "const receiver = {}; Object.defineProperty(receiver, 'x', { get: () => external(payload) });",
        "const receiver = {}; receiver.__defineGetter__('x', () => external(payload));",
    ] {
        lookup_site(
            &format!(
                r#"
declare function external(x: unknown): void;
class Payload {{ n = 1; }}
const payload = new Payload();
{setup}
receiver.__lookupGetter__("x");
console.log(payload.n); // LOOKUP_N
"#
            ),
            true,
        )
        .unwrap();
    }
}

#[test]
fn accessor_lookup_returns_setter_functions_from_every_install_form() {
    for setup in [
        "const receiver = { set x(value) { return payload; } };",
        "class Holder { set x(value) { return payload; } } const receiver = new Holder();",
        "class Base { set x(value) { return payload; } } class Holder extends Base {} const receiver = new Holder();",
        "const receiver = {}; Object.defineProperty(receiver, 'x', { set: (value) => payload });",
        "const receiver = {}; receiver.__defineSetter__('x', (value) => payload);",
    ] {
        lookup_site(
            &format!(
                r#"
class Payload {{ n = 1; }}
const payload = new Payload();
{setup}
const setter = receiver.__lookupSetter__("x");
const value = setter.call(receiver, 0);
console.log(value.n); // LOOKUP_N
"#
            ),
            true,
        )
        .unwrap();
    }
}

#[test]
fn accessor_lookup_getter_and_data_shadow_the_inherited_setter() {
    for member in ["x = 0;", "get x() { return 0; }"] {
        lookup_site(
            &format!(
                r#"
declare function external(x: unknown): void;
class Payload {{ n = 1; }}
const payload = new Payload();
class Base {{ set x(value) {{ external(value); }} }}
class Holder extends Base {{ {member} }}
const receiver = new Holder();
const setter = receiver.__lookupSetter__("x");
if (setter) setter.call(receiver, payload);
console.log(payload.n); // LOOKUP_N
"#
            ),
            true,
        )
        .unwrap();
    }
}

/// B.2.2.4/5 under an unknown key: a modeled receiver's chain answers
/// `undefined`, its program accessors, or a realm accessor function
/// (`Object.prototype.__proto__`'s): no value of the program beyond those.
#[test]
fn accessor_lookup_unknown_key_on_a_known_chain_returns_no_unknown_value() {
    let mut failures = Vec::new();
    for method in ["__lookupGetter__", "__lookupSetter__"] {
        let src = format!(
            r#"
class Payload {{ n = 1; }}
const payload = new Payload();
const receiver = {{ get x() {{ return 1; }}, set x(v) {{}} }};
const found: any = receiver.{method}(process.argv[0]);
if (found) found.held = payload;
console.log(payload.n); // LOOKUP_N
"#
        );
        if let Err(e) = lookup_site(&src, true) {
            failures.push(format!("{method}: {}", e.lines().next().unwrap()));
        }
    }
    assert!(failures.is_empty(), "any-key lookups: {failures:?}");
}

/// The tssrc shape (debug.ts `assertionCache` / `Debug[key] = ..`): a
/// computed read gives "some Object.prototype method", stored as a member
/// of a namespace object, so its call may be `__lookupGetter__` with an
/// unknown key on that object. Its result adds no unknown value. (Stored
/// under a named key: a store under any key is the changed-holder rule.)
#[test]
fn accessor_lookup_method_summary_call_adds_no_unknown_value() {
    let src = r#"
class Payload { n = 1; }
const payload = new Payload();
const ns = { check(x: unknown) { return payload; } };
const cache: Record<string, unknown> = {};
if (process.argv.length > 9) (ns as any).check = cache[process.argv[1]];
const r = ns.check(process.argv[0]);
console.log(r.n); // LOOKUP_N
"#;
    let at = src.find("// LOOKUP_N").unwrap();
    let line = src[..at].rfind('\n').map_or(0, |p| p + 1) as u32;
    let pf = facts(src);
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| !s.is_call && s.key == "n" && (line..at as u32).contains(&s.byte_offset))
        .collect();
    assert!(!sites.is_empty(), "missing LOOKUP_N\n{}", pf.dump_text());
    // The call's result holds the method's own result, the summary's
    // values (the receiver, primitives) and a realm accessor function:
    // no unknown value.
    assert!(
        sites.iter().all(|s| !s.top),
        "LOOKUP_N receiver holds an unknown value\n{}",
        pf.dump_text()
    );
}

/// A plain store through ⊤ is [[Set]] (ECMA-262 10.1.9.2): it makes a data
/// property on whatever ⊤ is and never installs an accessor, so the any-key
/// lookup finds only the program accessors and the realm's own.
#[test]
fn accessor_lookup_unknown_key_after_a_store_through_unknown_is_proven() {
    lookup_site(
        r#"
declare function unknown(): any;
class Payload { n = 1; }
const payload = new Payload();
unknown()[process.argv[1]] = () => 0;
const receiver = { get x() { return 1; } };
const found: any = receiver.__lookupGetter__(process.argv[0]);
if (found) found.held = payload;
console.log(payload.n); // LOOKUP_N
"#,
        true,
    )
    .unwrap();
}

/// Control: under the key `"__proto__"` the found function is the realm's
/// `__proto__` setter (20.1.3.8.2): called on the payload with `null` it
/// replaces the payload's prototype (E6).
#[test]
fn accessor_lookup_proto_key_found_setter_called_on_the_payload_stays_unproven() {
    lookup_site(
        r#"
class Payload { n = 1; }
const payload = new Payload();
const receiver = { get x() { return 1; } };
const found: any = receiver.__lookupSetter__("__proto__");
if (found) found.call(payload, null);
console.log(payload.n); // LOOKUP_N
"#,
        false,
    )
    .unwrap();
}

/// An unknown string key never names `__proto__` (DECISIONS 217): the
/// chain {receiver, Object.prototype} holds no setter under it (B.2.2.5),
/// the query answers `undefined` and nothing is called.
#[test]
fn accessor_lookup_unknown_key_names_no_proto_setter() {
    lookup_site(
        r#"
class Payload { n = 1; }
const payload = new Payload();
const receiver = { get x() { return 1; } };
const found: any = receiver.__lookupSetter__(process.argv[0]);
if (found) found.call(payload, null);
console.log(payload.n); // LOOKUP_N
"#,
        true,
    )
    .unwrap();
}

/// Rule PXCHAIN: a Proxy on an ordinary object's chain answers each
/// operation that reaches it there with its own internal method (its trap,
/// or the forward to its target), never by an E9 hold: `lookup_site` and no
/// Proxy part held. (Before PXCHAIN `Object.create(px)` degraded the Proxy.)
fn chain_site(src: &str, proven: bool) -> Result<(), String> {
    lookup_site(src, proven)?;
    let pf = facts(src);
    let d = pf.dump_text();
    if d.contains("E9 Proxy") {
        return Err(format!("a Proxy part is held (E9):\n{d}"));
    }
    Ok(())
}

const CHAIN_PRE: &str = r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
"#;

/// `px`'s handler `h` and target `t`, `receiver` = `Object.create(px)`, then `op`.
fn on_chain(t: &str, h: &str, op: &str) -> String {
    format!(
        "{CHAIN_PRE}const px = new Proxy({t}, {{ {h} }});\nconst receiver: any = Object.create(px);\n{op}\nconsole.log(payload.n); // LOOKUP_N\n"
    )
}

/// The Annex B loop's [[GetOwnProperty]] / [[GetPrototypeOf]] at a Proxy
/// on the chain run its `getOwnPropertyDescriptor` / `getPrototypeOf` traps
/// (B.2.2.4 steps 3.a / 3.c, 10.5.5, 10.5.1).
#[test]
fn accessor_lookup_proxy_on_the_chain_runs_its_descriptor_trap() {
    let h = "getOwnPropertyDescriptor(t: any, k: any) { external(payload); return undefined; }";
    chain_site(
        &on_chain("{}", h, "receiver.__lookupGetter__(\"x\");"),
        false,
    )
    .unwrap();
    // Not looked up: the trap does not run.
    chain_site(&on_chain("{}", h, ""), true).unwrap();
}

#[test]
fn accessor_lookup_proxy_on_the_chain_runs_its_prototype_trap() {
    let h = "getPrototypeOf(t: any) { external(payload); return null; }";
    chain_site(
        &on_chain("{}", h, "receiver.__lookupGetter__(\"x\");"),
        false,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_proxy_on_the_chain_returns_the_trap_getter() {
    let h = "getOwnPropertyDescriptor(t: any, k: any) { return { get: () => external(payload), configurable: true }; }";
    chain_site(
        &on_chain("{}", h, "const g = receiver.__lookupGetter__(\"x\");\ng();"),
        false,
    )
    .unwrap();
    // The getter returned, not called: nothing runs.
    chain_site(
        &on_chain("{}", h, "receiver.__lookupGetter__(\"x\");"),
        true,
    )
    .unwrap();
}

#[test]
fn accessor_lookup_trapless_proxy_on_the_chain_runs_nothing() {
    chain_site(
        &on_chain("{}", "", "receiver.__lookupGetter__(\"x\");"),
        true,
    )
    .unwrap();
}

/// Without a trap the lookup forwards to the target (10.5.5 step 6,
/// 10.5.1 step 5): the target's own getter is the answer.
#[test]
fn accessor_lookup_proxy_on_the_chain_forwards_to_the_target() {
    let t = "{ get x() { external(payload); return 1; } }";
    chain_site(
        &on_chain(t, "", "const g = receiver.__lookupGetter__(\"x\");\ng();"),
        false,
    )
    .unwrap();
    chain_site(&on_chain(t, "", "receiver.__lookupGetter__(\"x\");"), true).unwrap();
}

/// B.2.2.4 runs [[GetOwnProperty]] and [[GetPrototypeOf]] only: a `get`
/// trap does not run in the loop. (`receiver.__lookupGetter__` itself is a
/// [[Get]] of `__lookupGetter__` that reaches the trap, so the method is
/// called off `Object.prototype`.)
#[test]
fn accessor_lookup_proxy_on_the_chain_runs_no_get_trap() {
    let h = "get(t: any, k: any, r: any) { external(payload); return 1; }";
    let op = "Object.prototype.__lookupGetter__.call(receiver, \"x\");";
    chain_site(&on_chain("{}", h, op), true).unwrap();
    // Its descriptor trap does run there. (Its unknown callee holds the
    // realm, and the realm-function call through `.call` then hands the
    // receiver, whose chain holds the Proxy, to unknown code: an escape,
    // not a chain step, so no E9 check here.)
    let h = "getOwnPropertyDescriptor(t: any, k: any) { external(payload); return undefined; }";
    lookup_site(&on_chain("{}", h, op), false).unwrap();
}

/// [[Get]], `in` and [[Set]] reaching a Proxy on the chain run its
/// get / has / set traps (10.1.8.1 step 3, 10.1.7.1, 10.1.9.2 step 2.b);
/// without the trap they forward to the target, which runs nothing here.
#[test]
fn ordinary_ops_reaching_a_proxy_on_the_chain_run_its_traps() {
    for (op, trap) in [
        (
            "receiver.x;",
            "get(t: any, k: any, r: any) { external(payload); return 1; }",
        ),
        (
            "console.log(\"x\" in receiver);",
            "has(t: any, k: any) { external(payload); return true; }",
        ),
        (
            "receiver.x = 1;",
            "set(t: any, k: any, v: any, r: any) { external(payload); return true; }",
        ),
        (
            "const kk = String(Math.random());\nreceiver[kk];",
            "get(t: any, k: any, r: any) { external(payload); return 1; }",
        ),
        (
            "receiver.m();",
            "get(t: any, k: any, r: any) { return () => external(payload); }",
        ),
    ] {
        chain_site(&on_chain("{}", trap, op), false)
            .unwrap_or_else(|e| panic!("{op}: {}", &e[..e.len().min(400)]));
        chain_site(&on_chain("{}", "", op), true)
            .unwrap_or_else(|e| panic!("no trap, {op}: {}", &e[..e.len().min(400)]));
    }
}

/// The forward of [[Get]] / [[Set]] passes the original receiver
/// (10.5.8 step 6, 10.5.9 step 6): the target's getter and setter run.
#[test]
fn ordinary_ops_reaching_a_trapless_proxy_forward_to_the_target() {
    let t = "{ get x() { external(payload); return 1; }, set y(v: any) { external(payload); } }";
    chain_site(&on_chain(t, "", "receiver.x;"), false).unwrap();
    chain_site(&on_chain(t, "", "receiver.y = 1;"), false).unwrap();
    chain_site(&on_chain(t, "", "receiver.z = 1;\nreceiver.z;"), true).unwrap();
}

/// The `receiver` a chain trap is passed is the object the operation
/// started at (10.1.8.1 step 3: parent.[[Get]](P, Receiver)); the value a
/// `set` trap is passed is the stored one.
#[test]
fn chain_traps_are_passed_the_receiver_and_the_value() {
    // `receiver` holds `payload`: a trap handing its receiver out hands
    // `payload` out with it. (`Object.setPrototypeOf(payload, px)` is no
    // control: a class instance's prototype change is the E6 hold.)
    let op = "receiver.p = payload;\nreceiver.x;";
    // The receiver escapes to unknown code, and the Proxy on its chain
    // with it (unknown code may reach it): no E9 check for this one.
    let h = "get(t: any, k: any, r: any) { external(r); return 1; }";
    lookup_site(&on_chain("{}", h, op), false).unwrap();
    let h = "get(t: any, k: any, r: any) { external(t); return 1; }";
    chain_site(&on_chain("{}", h, op), true).unwrap();
    let set = "set(t: any, k: any, v: any, r: any) { external(v); return true; }";
    chain_site(&on_chain("{}", set, "receiver.x = payload;"), false).unwrap();
    let keep = "set(t: any, k: any, v: any, r: any) { return true; }";
    chain_site(&on_chain("{}", keep, "receiver.x = payload;"), true).unwrap();
}
