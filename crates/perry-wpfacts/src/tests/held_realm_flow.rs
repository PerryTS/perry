//! HOSTHELD: the flow of a call of a builtin or host member the runtime does
//! not lock, once unknown code holds the realm (`Model::realm_held`, ECMA-262
//! 9.3). Unknown code may have replaced the member with any function it made
//! (no `LockHolder` covers a namespace, a host object or the global object:
//! perry-abi lock.rs), so `ns.f(o)` may call unknown code with `o`, which may
//! then replace `o.m`: a later `o.m()` is not the program body. The realm is
//! held by an event anywhere in the program (the model is flow-insensitive),
//! so the event may come after the call in source order. Each twin without
//! unknown code keeps `o.m()` the program body (T0Mono).
use super::*;

const HELD: &str = "declare function sink(x: any): void;\nsink(0);\n";
/// The realm held by code beside the program: a call of an unknown value
/// holds it only where such code may name it (owner 2026-11-23, K8), so the
/// arms that expect a hold run beside an unseen module.
const FOREIGN: &str = "import { sink } from \"./unseen\";\nsink(0);\n";
const OBJ: &str = "const o = { m() { return 1; } };\n";

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = super::foreign_code(perry_hir::lower_module(&module, "t", &path).expect("lowers"));
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// The verdicts of the call sites of `m`, in source order.
fn m_calls(src: &str) -> Vec<String> {
    let pf = one(src);
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "m" && s.is_call)
        .collect();
    s.sort_by_key(|s| s.byte_offset);
    let v: Vec<String> = s.iter().map(|s| format!("{:?}", s.verdict)).collect();
    eprintln!("HOSTHELD {src:?}: {v:?}");
    assert!(!v.is_empty(), "no call site of m");
    v
}

fn mono(v: &[String]) -> bool {
    v.iter().any(|x| x == "T0Mono" || x.starts_with("T0Mono("))
}

/// `call` hands `o` to the member; then `o.m()`.
fn check(call: &str) {
    let body = format!("{OBJ}{call};\nconst r = o.m();\n");
    let free = m_calls(&body);
    assert!(mono(&free), "free twin lost the claim: {free:?}");
    let held = m_calls(&format!("{FOREIGN}{body}"));
    assert!(
        !mono(&held),
        "held realm: {call} may call unknown code with o: {held:?}"
    );
}

/// A global key (a program's or the realm's) or a namespace member with the
/// realm held: the unknown code that holds it replaces no key of the global
/// object and no member of an intrinsic namespace (owner decisions
/// 2026-11-18, closed world 11-14), so the call is the realm's or the
/// program's function: exact in both arms.
fn exact(call: &str) {
    let body = format!("{OBJ}{call};\nconst r = o.m();\n");
    let free = m_calls(&body);
    assert!(mono(&free), "free: {call}: {free:?}");
    let held = m_calls(&format!("{HELD}{body}"));
    assert!(mono(&held), "held: {call} is not replaced: {held:?}");
}

/// A member whose own rule hands `o` to unknown code beside foreign code
/// (unknown code may have replaced the stream's `write`; a native module's
/// argument).
fn held_only(call: &str) {
    let body = format!("{OBJ}{call};\nconst r = o.m();\n");
    let held = m_calls(&format!("{FOREIGN}{body}"));
    assert!(!mono(&held), "held realm: {call}: {held:?}");
}

/// A call perry-hir lowers to its own expression (`Expr::MathMax`,
/// `Expr::JsonStringify`, `Expr::ObjectKeys`, `Expr::ParseInt`, ...;
/// perry-hir lower/expr_call/module_static.rs): the compiled program runs
/// the runtime's operation and never reads the member off the namespace, so
/// a replacement unknown code made is not called. Exact in both arms: the
/// claim on `o.m()` stays.
fn fixed_op(call: &str) {
    let body = format!("{OBJ}{call};\nconst r = o.m();\n");
    let free = m_calls(&body);
    assert!(mono(&free), "free: {call}: {free:?}");
    let held = m_calls(&format!("{HELD}{body}"));
    assert!(
        mono(&held),
        "held: {call} is the compiled operation: {held:?}"
    );
}

#[test]
fn console_log_exact() {
    exact("console.log(o)")
}
#[test]
fn console_warn_exact() {
    exact("console.warn(o)")
}
#[test]
fn math_max_fixed_op() {
    fixed_op("Math.max(o as any, 1)")
}
#[test]
fn json_stringify_fixed_op() {
    fixed_op("JSON.stringify(o)")
}
#[test]
fn object_keys_fixed_op() {
    fixed_op("Object.keys(o)")
}
#[test]
fn reflect_ownkeys_fixed_op() {
    fixed_op("Reflect.ownKeys(o)")
}
#[test]
fn parse_int_fixed_op() {
    fixed_op("parseInt(o as any)")
}
#[test]
fn global_this_parse_int_exact() {
    exact("globalThis.parseInt(o as any)")
}
#[test]
fn symbol_for_fixed_op() {
    fixed_op("Symbol.for(o as any)")
}
#[test]
fn buffer_from_fixed_op() {
    fixed_op("Buffer.from(o as any)")
}
/// The warning object goes to every `warning` listener as is (env_misc.rs
/// `js_process_emit_warning`), and unknown code holding the realm may have
/// registered one: it may replace `o.m`. Both forms run one declaration.
#[test]
fn process_emit_warning_hands_the_warning_to_listeners() {
    check("process.emitWarning(o as any)");
    check("const { emitWarning } = process; emitWarning(o as any)")
}
#[test]
fn stdout_write_held() {
    held_only("process.stdout.write(o as any)")
}
/// `performance.mark` is a member of the realm's `performance` object,
/// which unknown code holding the realm does not replace (a namespace
/// member); its declaration only coerces `o` (ToPrimitive), handing it to
/// no one.
#[test]
fn performance_mark_exact() {
    exact("performance.mark(o as any)")
}
#[test]
fn math_max_value_call_exact() {
    exact("const f = Math.max; f(o as any, 1)")
}
#[test]
fn set_timeout_exact() {
    exact("setTimeout(() => {}, 0, o)")
}

/// The realm is held by an event later in source order than the call: in a
/// function run twice, the second `console.log(o)` runs after `sink(0)`,
/// and is the realm's `console.log` (owner decision 2026-11-18).
#[test]
fn console_log_exact_later_in_source() {
    let body = format!(
        "declare function sink(x: any): void;\n{OBJ}function f() {{ console.log(o); const r = o.m(); sink(0); }}\nf();\nf();\n"
    );
    let held = m_calls(&body);
    assert!(mono(&held), "held later in source: {held:?}");
}

// HOSTHELD2 A: a method of a built-in object whose prototype no
// `LockHolder` covers (`Buffer.prototype`, `%TypedArray%.prototype`,
// `ArrayBuffer.prototype`, `DataView.prototype`, `Error.prototype`,
// `URL.prototype`, `TextEncoder.prototype`): unknown code that holds the
// realm holds that prototype and may have put its own function under the
// key (ECMA-262 10.1.9 [[Set]] on an ordinary extensible object).
const BUF: &str = "const b = Buffer.from(\"x\");\n";
#[test]
fn buffer_write_held() {
    check(&format!("{BUF}b.write(o as any)"))
}
#[test]
fn buffer_includes_held() {
    check(&format!("{BUF}b.includes(o as any)"))
}
#[test]
fn buffer_equals_held() {
    check(&format!("{BUF}b.equals(o as any)"))
}
#[test]
fn typed_array_set_held() {
    check("new Uint8Array(4).set(o as any)")
}
#[test]
fn typed_array_index_of_held() {
    check("new Uint8Array(4).indexOf(o as any)")
}
#[test]
fn array_buffer_slice_held() {
    check("new ArrayBuffer(4).slice(o as any)")
}
#[test]
fn data_view_get_held() {
    check("new DataView(new ArrayBuffer(4)).getInt8(o as any)")
}
// A receiver perry knows is a URL (`new URL(..)`, a URL-typed local):
// perry-hir url_date_instance.rs lowers `.toJSON()` / `.toString()` to the
// href read (`UrlInstanceToJSON`, codegen `js_url_get_href`): no [[Get]] on
// `URL.prototype`, the arguments are not passed. Nothing unknown code puts
// there runs: exact in both arms.
#[test]
fn url_to_json_static_exact() {
    locked("new URL(\"http://a\").toJSON(o as any)")
}
// The same call on a receiver perry does not type: the method is the
// [[Get]] of `toJSON` on `URL.prototype`, which no `LockHolder` covers.
#[test]
fn url_to_json_held() {
    check("const u: any = new URL(\"http://a\");\nu.toJSON(o)")
}
#[test]
fn url_search_params_held() {
    check("const p: any = new URLSearchParams(\"a=1\");\np.has(o)")
}
#[test]
fn shared_array_buffer_slice_held() {
    check("new SharedArrayBuffer(4).slice(o as any)")
}
#[test]
fn timer_refresh_held() {
    check("const t: any = setTimeout(() => 0, 0);\nt.refresh(o)")
}
#[test]
fn text_encoder_encode_held() {
    check("new TextEncoder().encode(o as any)")
}

/// A locked prototype's image member (DEC 250: a Map's `set`) or a binding
/// no other code reaches: exact in both arms, the claim stays.
fn locked(call: &str) {
    let body = format!("{OBJ}{call};\nconst r = o.m();\n");
    let free = m_calls(&body);
    assert!(mono(&free), "free: {call}: {free:?}");
    let held = m_calls(&format!("{HELD}{body}"));
    assert!(mono(&held), "held: {call} is not replaceable: {held:?}");
}
/// `new Map()` reads the live global binding `Map` (perry-hir
/// lower/expr_new.rs: global_property_new_dynamic), which unknown code that
/// holds the realm does not replace (owner decision 2026-11-18): exact.
#[test]
fn new_map_set_exact() {
    exact("new Map().set(1, o)")
}
#[test]
fn array_index_of_locked() {
    locked("[1].indexOf(o as any)")
}

// HOSTHELD2 B: a program-owned property of the global object (ECMA-262
// 9.1.1.4, the object record of the global environment): unknown code that
// holds the realm holds `globalThis` but replaces no key of it (owner
// decision 2026-11-18, closed world 11-14): a call of it is the program's
// function, exact. A module's own `var`, `function`, `let`,
// `const` and `class` live in the module environment record (16.2.1.6.4
// InitializeEnvironment), which no other code reaches.
const GF: &str = "(globalThis as any).gf = (x: any) => 0;\n";
#[test]
fn global_this_member_exact() {
    exact(&format!("{GF}(globalThis as any).gf(o)"))
}
#[test]
fn global_this_bare_exact() {
    exact(&format!("{GF}(gf as any)(o)"))
}
#[test]
fn global_this_read_value_exact() {
    exact(&format!("{GF}const g = (globalThis as any).gf; g(o)"))
}
#[test]
fn module_var_exact() {
    locked("var gv = (x: any) => 0;\ngv(o)")
}
#[test]
fn module_function_exact() {
    locked("function gd(x: any) { return 0; }\ngd(o)")
}
#[test]
fn module_let_exact() {
    locked("let gl = (x: any) => 0;\ngl(o)")
}

// ESCDIFF2: a generator object is its step closure (gen_call.rs
// `js_iterator_delegate_step`). Its `next` is read along its chain
// (ECMA-262 10.1.8.1 OrdinaryGet): the generator function's own `prototype`
// object first (27.3.3.1 / 27.5.3), which is program-owned and reachable from
// the class: unknown code that holds the realm may have stored any function
// under `next` there. `g.next(o)` may then hand `o` to unknown code, and the
// step closure itself reaches unknown code as that call's receiver. The
// free twin already hands `o` on (the `next` of an `any` generator is not
// modeled), so the fixture holds the held arm only (`held_only`).
const GEN: &str = "class P { *[Symbol.iterator]() { yield 1; } }\n(globalThis as any).keep = P;\n";

#[test]
fn generator_next_through_held_prototype() {
    held_only(&format!(
        "{GEN}const g: any = new P()[Symbol.iterator]();\ng.next(o)"
    ));
}

// SKINEFF1: skin c2820, `Array.prototype.toLocaleString`s element call
// (collections/calls.rs recv_call) runs `ArrayBuffer.prototype.resize` with
// `this` a value that is no ArrayBuffer (`Object.prototype.valueOf`, a
// program object). resize starts with RequireInternalSlot(this,
// [[ArrayBufferMaxByteLength]]) (ECMA-262 25.1.6.6 step 2), before ToIndex
// of its argument: it throws a TypeError and touches nothing. Today the call
// is one of an unknown callee (call_and_construct.rs, the `Top | BuiltinFn`
// arm): its receiver escapes and an intrinsic receiver holds the realm.
// `no_this_value`'s [[ArrayBufferData]] brand: it only throws.
#[test]
fn skineff1_resize_program_receiver() {
    let body = format!(
        "{OBJ}const h: any = {{ r: ArrayBuffer.prototype.resize, o }};\ntry {{ h.r(1); }} catch (e) {{}}\nconst r = o.m();\n"
    );
    let v = m_calls(&body);
    assert!(
        mono(&v),
        "resize on a non-ArrayBuffer receiver only throws: o does not escape: {v:?}"
    );
}

/// The other [[ArrayBufferData]] methods on a receiver that is no buffer
/// (ECMA-262 25.1.6.7 steps 2-4, 25.1.6.8-9, 25.2.5.3, 25.2.5.6): each only
/// throws before its arguments are coerced; o does not escape.
#[test]
fn skineff2_buffer_methods_program_receiver() {
    for f in [
        "ArrayBuffer.prototype.slice",
        "ArrayBuffer.prototype.transfer",
        "ArrayBuffer.prototype.transferToFixedLength",
        "SharedArrayBuffer.prototype.slice",
        "SharedArrayBuffer.prototype.grow",
    ] {
        let body = format!(
            "{OBJ}const h: any = {{ r: {f}, o }};\ntry {{ h.r(o, o); }} catch (e) {{}}\nconst r = o.m();\n"
        );
        let v = m_calls(&body);
        assert!(mono(&v), "{f} on a non-buffer receiver only throws: {v:?}");
    }
}

/// Soundness: a receiver that may be an instance of a class extending
/// ArrayBuffer (its `super()` allocates [[ArrayBufferData]]) or a program
/// literal. The literal only throws; the instance keeps the method's path
/// (resize reaches unknown-callee flow today): o, a field of both, is not
/// claimed.
#[test]
fn skineff2_maybe_buffer_receiver_keeps_the_buffer_path() {
    let body = format!(
        "{OBJ}class B extends ArrayBuffer {{ k: any = o; }}\nconst h: any = Math.random() > 0.5 ? new B(8) : {{ resize: ArrayBuffer.prototype.resize, k: o }};\ntry {{ h.resize(1); }} catch (e) {{}}\nconst r = o.m();\n"
    );
    let v = m_calls(&body);
    assert!(
        !mono(&v),
        "an ArrayBuffer subclass instance may carry the slot: {v:?}"
    );
}
