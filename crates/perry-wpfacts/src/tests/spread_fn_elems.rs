//! Rule SPREAD-FN-ELEMS: the elements an argument list takes from a
//! function value. `...f` reads `f[@@iterator]` (GetIterator, ECMA-262
//! 7.4.3), `f.apply(t, f)` and a bound call routed through a spread read
//! `length` and the index keys (CreateListFromArrayLike, 7.3.18). An index
//! key is a canonical numeric String (7.1.19): it names no member of
//! `%Function.prototype%` or `%Object.prototype%` (20.2.3, 20.1.3), so the
//! element read of a function value is its number-named own fields and
//! what the program wrote under a number key on its chain, never every
//! named member (`builtin:ObjectProtoMethod`, whose `__lookupGetter__`
//! under an unknown key reaches the realm's accessors).
//! (workbench.js:10908:17 `listener.value(value)`: Emitter's
//! `callback.bind(thisArgs)` on a bound-spread element.)
//! Controls: a number key the program writes on `Function.prototype` or on
//! the function itself is read; a real array of functions keeps them; an
//! unknown key on a function value still reads its named members.

use super::*;

const SETUP: &str = r#"
class Box { witness = 1; }
const box = new Box();
class UC { value: any; constructor(v: any) { this.value = v; } }
function ev(callback: any, thisArgs: any) { callback = callback.bind(thisArgs); return new UC(callback); }
function f(a: any) { const c = ev(a, box); c.value(1); console.log(box.witness); }
const L: any = (x: any) => x;
"#;

fn run(body: &str) -> (bool, String) {
    let src = format!("{SETUP}{body}");
    let pf = facts(&src);
    let d = pf.dump_text();
    let w: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert!(!w.is_empty(), "{src}\n{d}");
    let ok = w
        .iter()
        .all(|s| !s.top && matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set))
        && !pf.sites.iter().any(|s| s.key == "value" && s.top);
    (ok, format!("{src}\n{d}"))
}

fn later_witness(body: &str) -> (Vec<Verdict>, Vec<bool>, String) {
    let src = format!("{SETUP}{body}");
    let pf = facts(&src);
    let d = pf.dump_text();
    let w: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "witness" && s.byte_offset as usize > SETUP.len())
        .collect();
    assert!(!w.is_empty(), "{src}\n{d}");
    (
        w.iter().map(|s| s.verdict.clone()).collect(),
        w.iter().map(|s| s.top).collect(),
        format!("{src}\n{d}"),
    )
}

/// F1: a function value spread into a call, a bound call, `apply` and
/// `Reflect.apply`, and a bound function whose target is itself bound (the
/// inner merged call's list holds the outer bound value: Emitter's
/// `callback = callback.bind(thisArgs)` on a bound listener), give the
/// parameter no `Object.prototype` method.
#[test]
fn a_spread_function_value_gives_no_named_member() {
    for body in [
        "f(...L);",
        "const B: any = f.bind(null); B(...L);",
        "const B: any = f.bind(null, ...L); B();",
        "f.apply(null, L);",
        "Reflect.apply(f, null, L);",
        "const B1: any = f.bind(null); const B2: any = B1.bind(null); B2(L);",
        "const B1: any = f.bind(null, L); const B2: any = B1.bind(null); const B3: any = B2.bind(null); B3();",
    ] {
        let (ok, d) = run(body);
        assert!(ok, "{body}\n{d}");
        assert!(!d.contains("ObjectProtoMethod"), "{body}\n{d}");
    }
}

/// C1a: a number key the program writes on the function itself is an
/// element CreateListFromArrayLike reads.
#[test]
fn a_written_own_number_key_of_a_function_is_read() {
    let (v, _, d) = later_witness(
        "L[0] = box;\nfunction g(a: any) { console.log(a.witness); }\ng.apply(null, L);\nReflect.apply(g, null, L);",
    );
    assert!(v.iter().all(|v| *v != Verdict::Throws), "{d}");
}

/// C1b: a number key the program writes on a prototype it gave the function
/// (a builtin prototype keeps its own store model, as for an ordinary object).
#[test]
fn a_written_proto_number_key_of_a_function_is_read() {
    let (v, _, d) = later_witness(
        "const P: any = {};\nP[0] = box;\nObject.setPrototypeOf(L, P);\nfunction g(a: any) { console.log(a.witness); }\nReflect.apply(g, null, L);",
    );
    assert!(v.iter().all(|v| *v != Verdict::Throws), "{d}");
}

/// C3: spreading a real array of functions passes the functions, also
/// through a bound function and `Reflect.apply`.
#[test]
fn a_spread_array_of_functions_keeps_them() {
    let (v, t, d) = later_witness(
        "function g(a: any) { const h: any = a(); console.log(h.witness); }\nconst arr = [() => box];\ng(...arr);\nconst G: any = g.bind(null); G(...arr);\nconst G2: any = G.bind(null); G2(...arr);\nReflect.apply(g, null, arr);",
    );
    assert!(
        t.iter().all(|t| !t) && v.iter().all(|v| *v != Verdict::Throws),
        "{d}"
    );
}

/// C4: an unknown key on a function value still reads its named members
/// (`builtin:ObjectProtoMethod` among them).
#[test]
fn an_unknown_key_on_a_function_still_reads_named_members() {
    let src = format!(
        "{SETUP}const k: string = process.argv[2];\nconst m: any = L[k];\nconst o: any = {{ m }};\nconsole.log(o.m);"
    );
    let d = facts(&src).dump_text();
    let m = d
        .lines()
        .find(|l| l.starts_with("FACT F2 kind") && l.contains(".m = "))
        .unwrap_or("");
    assert!(m.contains("builtin"), "{src}\n{d}");
}
