//! A native function beside ⊤ at a callee. ⊤ stands for any value of the
//! program or of unknown code, but for no builtin object (P-N1), so the call
//! of ⊤ does not cover what a native beside it does with one: write it,
//! return it, hand it to a callback, or call a function that throws it. The
//! native's own model runs there as it runs alone, on every call path
//! (`Cons::Call`, `CallThis`, `New`, `BuiltinCallee` and the `bind_via`
//! replay) and in every worklist order (ECMA-262 7.3.14 Call, 10.3.1).
//!
//! Each case writes `Array.prototype.m` through a native that shares its
//! callee with ⊤. The read of `m` on an array then meets that write.

use super::*;
use crate::model::WlOrder;
use crate::tests::order_independence::order_free;

/// `get()` is a declared function: its result is ⊤.
const HEAD: &str = "declare function get(): any;\nconst k = String(process.argv[2]).length > 1;\nconst V: any = { w: 1, n: 2 };\n";
const READ: &str = "const q: any = [3];\nconsole.log(/*A*/ q.m);\n";
const ORDERS: [WlOrder; 7] = [
    WlOrder::Fifo,
    WlOrder::Lifo,
    WlOrder::Shuffle(1),
    WlOrder::Shuffle(2),
    WlOrder::Shuffle(3),
    WlOrder::Shuffle(4),
    WlOrder::Shuffle(5),
];

fn run(body: &str, order: WlOrder) -> (String, ProgramFacts) {
    let src = format!("{HEAD}{body}");
    let pf = facts_with(
        &src,
        FactsConfig {
            dynamic_code: Some("E14 test".into()),
            wl_order: Some(order),
            ..Default::default()
        },
    );
    (src, pf)
}

/// The verdict of the first `.key` site after `/*A*/`.
fn verdict(src: &str, pf: &ProgramFacts, key: &str) -> String {
    let at = src.find("/*A*/").expect("marker") as u32;
    let s = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.byte_offset >= at)
        .min_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("no .{key} site\n{}", pf.dump_text()));
    format!("{:?}", s.verdict)
}

fn m_verdict(body: &str, order: WlOrder) -> String {
    let (src, pf) = run(&format!("{body}{READ}"), order);
    verdict(&src, &pf, "m")
}

/// `f` holds ⊤ first, then `native`.
fn callee(native: &str) -> String {
    format!("const bx: any = {{ f: get() }};\nif (k) bx.f = {native};\nconst f: any = bx.f;\n")
}

/// The write of `body` reaches the read in every order. `body` without its
/// write (`clean`) keeps the verdict of a program that writes nothing: the
/// read can tell the two apart.
fn writes(name: &str, body: &str, clean: &str) {
    for order in ORDERS {
        let base = m_verdict("", order);
        assert_eq!(m_verdict(clean, order), base, "{name} {order:?}: control");
        assert_ne!(
            m_verdict(body, order),
            base,
            "{name} {order:?}: the native's write of Array.prototype.m is lost"
        );
    }
}

/// `call` with `Array.prototype` in it, and with a program array instead.
fn native_case(name: &str, native: &str, call: &str) {
    let head = callee(native);
    writes(
        name,
        &format!("{head}{}", call.replace("TARGET", "Array.prototype")),
        &format!(
            "const own: any = [9];\n{head}{}",
            call.replace("TARGET", "own")
        ),
    );
}

#[test]
fn a_native_beside_top_writes_the_builtin_object_it_is_given() {
    let v = "{ value: V, configurable: true }";
    native_case(
        "Object.defineProperty",
        "Object.defineProperty",
        &format!("f(TARGET, \"m\", {v});\n"),
    );
    native_case(
        "Reflect.defineProperty",
        "Reflect.defineProperty",
        &format!("f(TARGET, \"m\", {v});\n"),
    );
    native_case(
        "Object.defineProperties",
        "Object.defineProperties",
        &format!("f(TARGET, {{ m: {v} }});\n"),
    );
    native_case("Object.assign", "Object.assign", "f(TARGET, { m: V });\n");
    native_case("Reflect.set", "Reflect.set", "f(TARGET, \"m\", V);\n");
}

/// The builtin object reaches the native inside an ordinary array.
#[test]
fn a_native_beside_top_reaches_a_builtin_object_through_its_operand() {
    native_case(
        "Reflect.apply",
        "Reflect.apply",
        "f(Object.assign, null, [TARGET, { m: V }]);\n",
    );
    native_case(
        "Object.values",
        "Object.values",
        "f({ p: TARGET })[0].m = V;\n",
    );
    native_case(
        "Array.from callback",
        "Array.from",
        "f([TARGET], (p: any) => { p.m = V; });\n",
    );
}

/// The native answers with a builtin object, also from an ordinary operand.
#[test]
fn a_native_beside_top_returns_a_builtin_object() {
    let head = callee("Object.getPrototypeOf");
    writes(
        "Object.getPrototypeOf",
        &format!("{head}f([1]).m = V;\n"),
        &format!("{head}f([1]);\n"),
    );
    native_case(
        "new Map",
        "Map",
        "const mp: any = new f();\nmp.set(\"p\", TARGET);\nmp.get(\"p\").m = V;\n",
    );
}

#[test]
fn a_callback_of_a_native_beside_top_throws_a_builtin_object() {
    native_case(
        "Array.from throw",
        "Array.from",
        "try { f([1], () => { throw TARGET; }); } catch (e: any) { e.m = V; }\n",
    );
}

/// The call paths that do not go through a plain call of a local.
#[test]
fn every_call_path_runs_the_native_beside_top() {
    // A Proxy's `p.def(...)`: [[Get]], then Call(f, p, args).
    native_case(
        "CallThis",
        "Object.assign",
        "const p: any = new Proxy({ def: f } as any, {});\np.def(TARGET, { m: V });\n",
    );
    // A method call whose receiver holds ⊤.
    let recv = "const r: any = k ? get() : Object;\n";
    writes(
        "receiver",
        &format!("{recv}r.assign(Array.prototype, {{ m: V }});\n"),
        &format!("{recv}r.assign([9], {{ m: V }});\n"),
    );
    // The second site of one member node: the `bind_via` replay.
    let member = "const o: any = { def: k ? get() : Object.assign };\no.def([8], { m: V });\n";
    writes(
        "second site",
        &format!("{member}o.def(Array.prototype, {{ m: V }});\n"),
        &format!("{member}o.def([9], {{ m: V }});\n"),
    );
}

/// `r` holds ⊤ and a native; the getter's `this` is that native. Whether the
/// model of `__defineGetter__` ran depended on which of the two arrived
/// first, and the site's receivers with it.
#[test]
fn the_facts_do_not_depend_on_whether_top_or_the_native_arrives_first() {
    let body = "const isp: any = (Object.prototype as any).isPrototypeOf;\nconst box: any = { r: isp };\nif (k) box.r = get();\nconst r: any = box.r;\nconst key = k ? process.argv[3] : \"zz\";\nif (k) r.__defineGetter__(key, function (this: any) { return this.nodes; });\nconsole.log(typeof r);\n";
    let dump = |o| order_free(&run(body, o).1.dump_text());
    let fifo = dump(WlOrder::Fifo);
    assert!(fifo.contains(".nodes"), "{fifo}");
    for order in ORDERS {
        assert_eq!(dump(order), fifo, "{order:?}");
    }
}

/// A program function stored on a builtin object is still bound at a call
/// whose receiver holds ⊤ beside it: what it writes to its argument is seen.
#[test]
fn a_program_member_of_a_builtin_beside_top_is_bound() {
    let head =
        "(Math as any).mine = function (x: any) { x.m = V; };\nconst r: any = k ? get() : Math;\n";
    writes(
        "Math.mine",
        &format!("{head}r.mine(Array.prototype);\n"),
        &format!("{head}r.mine([9]);\n"),
    );
}

/// The same call hands its argument to unknown code too, which may keep it
/// and change it later. An object that reaches `got` only through the member
/// is therefore not proven there, though it is when the receiver is the
/// builtin alone; without the member nothing reaches `got`.
#[test]
fn the_argument_of_a_member_beside_top_escapes() {
    let v = |member: &str, recv: &str, order| {
        let body = format!(
            "class P {{ v = 1; }}\nlet got: any = 0;\n{member}const r: any = {recv};\nr.mine(new P());\nconsole.log(/*A*/ got.v);\n"
        );
        let (src, pf) = run(&body, order);
        verdict(&src, &pf, "v")
    };
    let mine = "(Math as any).mine = function (x: any) { got = x; };\n";
    let top = "k ? get() : Math";
    for order in ORDERS {
        let beside = v(mine, top, order);
        assert!(
            beside.starts_with("No(\"escape: passed to foreign code"),
            "{order:?}: {beside}"
        );
        assert_eq!(v(mine, "Math", order), "OwnDataOrAbsent", "{order:?}");
        assert_eq!(v("", top, order), "OwnDataOrAbsent", "{order:?}");
    }
}

/// The call of ⊤ still makes the arguments escape as writers.
#[test]
fn a_top_callee_still_escapes_its_arguments() {
    let body = "const o = { m() { return 1; } };\nconst f: any = k ? get() : Object.freeze;\nf(o);\nconsole.log(/*A*/ o.m());\n";
    let (src, pf) = run(body, WlOrder::Fifo);
    let v = verdict(&src, &pf, "m");
    assert!(!v.starts_with("T0Mono"), "{v}");
}

/// The Function constructor beside ⊤ may be the callee: interpreted code may
/// run, in every order.
#[test]
fn the_function_constructor_beside_top_starts_interpreted_code() {
    let dynamic = |body: &str, order| {
        run(body, order)
            .1
            .interp
            .as_deref()
            .is_some_and(|g| g.contains("Function(...)"))
    };
    let beside = format!("{}f(String(process.argv[3]))();\n", callee("Function"));
    let named = "function g() {}\nconst x: any = k ? get() : g;\nx.constructor(String(process.argv[3]))();\n";
    let other = format!("{}f(String(process.argv[3]));\n", callee("Number"));
    for order in ORDERS {
        assert!(dynamic(&beside, order), "{order:?}");
        assert!(dynamic(named, order), "{order:?}");
        assert!(!dynamic(&other, order), "{order:?}: control");
    }
}
