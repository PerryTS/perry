//! Rule R-REST-LEN (`Model::rest_len_born`): a rest array is as long as the
//! arguments its calls leave behind the formal parameters (ECMA-262 10.2.11,
//! 8.6.3 BindingRestElement), and rule R-INT-EQ (`Gen::int_eq_value`):
//! `x === k` against an integer literal is decided by the interval of `x`.
//! Each program returns `new A()` from the arm of `p.length === 1` and
//! `new B()` from the other; the receivers of the read of `r.a` say which
//! arms the solve opened.

use super::*;

const CLASSES: &str = "class A { a = 1; } class B { a = 2; }";
const F: &str = "function f(...p: any[]): any { if (p.length === 1) { return new A(); } else { return new B(); } }";

/// Which arms reach the reads of `a`: (the `=== 1` arm, the other).
fn arms_with(body: &str, cfg: FactsConfig) -> (bool, bool) {
    let pf = facts_with(&format!("{CLASSES}\n{body}"), cfg);
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "a").collect();
    assert!(!sites.is_empty(), "site a\n{}", pf.dump_text());
    let has = |c: &str| {
        sites
            .iter()
            .any(|s| s.top || s.receivers.iter().any(|r| r == &format!("t.ts:{c}")))
    };
    (has("A"), has("B"))
}

fn arms(body: &str) -> (bool, bool) {
    arms_with(body, FactsConfig::default())
}

#[test]
fn one_caller_decides_the_arm() {
    assert_eq!(
        arms(&format!("{F} const r = f(0); console.log(r.a);")),
        (true, false)
    );
    assert_eq!(
        arms(&format!("{F} const r = f(0, 1); console.log(r.a);")),
        (false, true)
    );
    assert_eq!(
        arms(&format!("{F} const r = f(); console.log(r.a);")),
        (false, true)
    );
    // The three.js shape: an arrow, the argument an array literal.
    assert_eq!(
        arms(
            "const g = (...p: any[]): any => { if (p.length !== 1) { return new B(); } return new A(); };
             const r = g([1, 2, 3]); console.log(r.a);"
        ),
        (true, false)
    );
}

#[test]
fn callers_of_one_run_open_both_arms() {
    let m = "class C { m(...p: any[]): any { if (p.length === 1) { return new A(); } else { return new B(); } } }
             const c = new C();";
    assert_eq!(
        arms(&format!(
            "{m} const r = c.m(0); c.m(0, 1); console.log(r.a);"
        )),
        (true, true)
    );
    // A caller found while solving: through a callback.
    assert_eq!(
        arms(&format!(
            "{m} const r = c.m(0); const g = (o: any) => o.m(1, 2); [c].forEach((o) => g(o)); console.log(r.a);"
        )),
        (true, true)
    );
    assert_eq!(
        arms(&format!("{m} const r = c.m(0); console.log(r.a);")),
        (true, false)
    );
}

#[test]
fn formal_parameters_come_first() {
    let g = "function g(x: any, y: any, ...p: any[]): any { if (p.length === 1) { return new A(); } else { return new B(); } }";
    assert_eq!(
        arms(&format!("{g} const r = g(0, 1, 2); console.log(r.a);")),
        (true, false)
    );
    assert_eq!(
        arms(&format!("{g} const r = g(0); console.log(r.a);")),
        (false, true)
    );
    assert_eq!(
        arms(&format!("{g} const r = g(0, 1, 2, 3); console.log(r.a);")),
        (false, true)
    );
    // A default value takes no argument away.
    let h = "function h(x: any = 7, ...p: any[]): any { if (p.length === 1) { return new A(); } else { return new B(); } }";
    assert_eq!(
        arms(&format!("{h} const r = h(undefined, 0); console.log(r.a);")),
        (true, false)
    );
    assert_eq!(
        arms(&format!("{h} const r = h(); console.log(r.a);")),
        (false, true)
    );
}

/// Calls that state no argument list keep the arm the program takes.
#[test]
fn a_call_without_a_stated_list_keeps_its_arm() {
    for (call, one) in [
        ("f.call(null, 0)", true),
        ("f.call(null, 0, 1)", false),
        ("f.apply(null, [0])", true),
        ("f.apply(null, [0, 1])", false),
        ("f.bind(null)(0)", true),
        ("f.bind(null, 0)(1)", false),
        ("f.bind(null, 0)()", true),
        ("Reflect.apply(f, null, [0])", true),
        ("Reflect.apply(f, null, [0, 1])", false),
        ("[5].map(f)[0]", false),
        ("f`x`", true),
        ("f`x${1}`", false),
        ("f(...[0])", true),
        ("f(...[0, 1])", false),
        ("f(0, ...[1])", false),
        ("f(...JSON.parse('[1]'))", true),
        ("f(...JSON.parse('[1, 2]'))", false),
        ("new Promise<any>(f) && f(0, 1)", false),
    ] {
        let (a, b) = arms(&format!("{F} const r: any = {call}; console.log(r.a);"));
        assert!(if one { a } else { b }, "{call}: arms ({a}, {b})");
    }
    // [[Construct]] and Reflect.construct.
    let g = "function G(this: any, ...p: any[]) { this.v = p.length === 1 ? new A() : new B(); }";
    for (call, one) in [
        ("new (G as any)(0)", true),
        ("new (G as any)(0, 1)", false),
        ("Reflect.construct(G, [0])", true),
        ("Reflect.construct(G, [0, 1])", false),
    ] {
        let (a, b) = arms(&format!("{g} const r: any = {call}; console.log(r.v.a);"));
        assert!(if one { a } else { b }, "{call}: arms ({a}, {b})");
    }
}

/// Every event that moves the length before the test: the call passes one
/// argument, the program takes the other arm.
#[test]
fn a_resized_rest_array_keeps_the_other_arm() {
    for m in [
        "p.push(1);",
        "p.pop();",
        "p.shift();",
        "p.unshift(1);",
        "p.splice(0, 1);",
        "p.length = 0;",
        "p.length++;",
        "p[1] = 0;",
        "p[String(1)] = 0;",
        "for (let i = 0; i < 3; i++) { p[i] = 0; }",
        "const q = p; q.push(1);",
        "grow(p);",
        "Array.prototype.push.call(p, 1);",
        "Object.assign(p, [1, 2]);",
        "Reflect.set(p, 'length', 0);",
        "Object.defineProperty(p, 'length', { value: 0 });",
        "sink.push(p); sink[0].push(1);",
        "(globalThis as any).held = p; late();",
        "p = [1, 2];",
    ] {
        let (a, b) = arms(&format!(
            "const sink: any[] = []; function grow(x: any[]) {{ x.push(1); }}
             function late() {{ (globalThis as any).held.push(1); }}
             function f(...p: any[]): any {{ {m} if (p.length === 1) {{ return new A(); }} else {{ return new B(); }} }}
             const r = f(0); console.log(r.a);"
        ));
        assert!(b, "{m}: arms ({a}, {b})");
    }
    // Writes that keep the length keep the proof.
    for m in ["p[0] = 5;", "p.reverse();", "p.indexOf(0);"] {
        let (a, b) = arms(&format!(
            "function f(...p: any[]): any {{ {m} if (p.length === 1) {{ return new A(); }} else {{ return new B(); }} }}
             const r = f(0); console.log(r.a);"
        ));
        assert!(a, "{m}: arms ({a}, {b})");
    }
}

#[test]
fn a_recursive_call_is_a_caller() {
    let (a, b) = arms(
        "function f(...p: any[]): any { if (p.length === 1) { return new A(); } return f(0); }
         const r = f(0, 1); console.log(r.a);",
    );
    assert!(a, "arms ({a}, {b})");
}

/// R-INT-EQ on its own: only an integer Number in the interval is equal.
#[test]
fn an_integer_literal_compare_keeps_every_true_arm() {
    for (x, one) in [
        ("1", true),
        ("2", false),
        ("'1'", false),
        ("true", false),
        ("1n", false),
        ("NaN", false),
        ("1.5", false),
        ("null", false),
        ("undefined", false),
        ("[1].length", true),
        ("[1, 2].length", false),
        ("'a'.length", true),
        ("Number('1')", true),
        ("Math.floor(1.5)", true),
        ("3 - 2", true),
        ("{ valueOf() { return 1; } }", false),
    ] {
        let (a, b) = arms(&format!(
            "const x: any = {x}; const r = x === 1 ? new A() : new B(); console.log(r.a);"
        ));
        assert!(if one { a } else { b }, "{x}: arms ({a}, {b})");
    }
    // `-0 === 0` (6.1.6.1.13 Number::equal).
    let (a, b) =
        arms("const z: any = -0; const r = z === 0 ? new A() : new B(); console.log(r.a);");
    assert!(a, "-0: arms ({a}, {b})");
    let (a, b) =
        arms("const z: any = 0 * -1; const r = 0 !== z ? new B() : new A(); console.log(r.a);");
    assert!(a, "0 * -1: arms ({a}, {b})");
}

/// Negative control `restlen`: a rest array one shorter than its arguments
/// closes the arm the program takes.
#[test]
fn the_negative_control_is_one_short() {
    let cfg = FactsConfig {
        sabotage: Some("restlen".into()),
        ..Default::default()
    };
    let (a, _) = arms_with(&format!("{F} const r = f(0); console.log(r.a);"), cfg);
    assert!(!a);
}

/// The three.js shape: an arrow with only a rest parameter, called by its
/// name from other functions, from a method, through an object and through
/// a closure that passes its one argument on.
#[test]
fn an_arrow_called_by_name_from_other_functions_is_exact() {
    let array = "const array = (...params: any[]): any => { if (params.length === 1) { return new A(); } else { return new B(); } };";
    for call in [
        "const mk = (v: any) => array(v); const r = mk([1, 2]);",
        "function mk(v: any) { return array(v); } const r = [mk([1]), mk([2])][0];",
        "const proxy = (fn: any) => (v: any) => fn(v); const r = proxy(array)([1]);",
        "class T { make(v: any) { return array(v); } } const r = new T().make([1]);",
        "const tbl: any = { array }; const r = tbl.array([1]);",
        "const mk = (v: any) => array(v); const r = mk([1]); array([2]); array([3]);",
    ] {
        assert_eq!(
            arms(&format!("{array} {call} console.log(r.a);")),
            (true, false),
            "{call}"
        );
    }
    // Two callers with one and two arguments: each call its own arm.
    assert_eq!(
        arms(&format!(
            "{array} const r = array([1]); array('vec3', 2); console.log(r.a);"
        )),
        (true, false)
    );
    assert_eq!(
        arms(&format!(
            "{array} const r = array('vec3', 2); array([1]); console.log(r.a);"
        )),
        (false, true)
    );
}

/// R-INT-EQ against every source of a Number: `(setup, x, k, x === k)`,
/// the last column from node. Neither form may close the arm the program
/// takes: `t(x)` with the compare in the callee, and `!==` in place.
#[test]
fn an_integer_compare_never_closes_the_arm_the_program_takes() {
    let mut inexact = 0;
    for (setup, x, k, eq) in ATTACKS {
        let called = format!(
            "{setup}\nfunction t(x: any): any {{ if (x === {k}) {{ return new A(); }} else {{ return new B(); }} }}\nconst r = t({x}); console.log(r.a);"
        );
        let in_place = format!(
            "{setup}\nconst x: any = {x}; let r: any; if (x !== {k}) {{ r = new B(); }} else {{ r = new A(); }}\nconsole.log(r.a);"
        );
        for (form, src) in [("called", called), ("in place", in_place)] {
            let (a, b) = arms(&src);
            assert!(
                if *eq { a } else { b },
                "{form}: {setup} {x} === {k}: arms ({a}, {b})"
            );
            if a && b {
                inexact += 1;
                eprintln!("R-INT-EQ both arms ({form}): {setup} {x} === {k}");
            }
        }
    }
    eprintln!("R-INT-EQ both arms: {inexact} of {}", 2 * ATTACKS.len());
}

/// A value from outside the program opens both arms.
#[test]
fn an_unknown_operand_opens_both_arms() {
    for x in [
        "ext()",
        "ext().length",
        "Math.random() < 0.5 ? 1 : 2",
        "Math.floor(Math.random() * 3)",
        "Date.now() % 2",
    ] {
        let got = arms(&format!(
            "declare function ext(): any;\nconst x: any = {x}; let r: any; if (x === 1) {{ r = new A(); }} else {{ r = new B(); }}\nconsole.log(r.a);"
        ));
        assert_eq!(got, (true, true), "{x}");
    }
}

const ATTACKS: &[(&str, &str, i32, bool)] = &[
    ("", "3 / 2", 1, false),
    ("", "0.5 + 0.5", 1, true),
    ("", "0 / 0", 1, false),
    ("", "0 / 0", 0, false),
    ("", "0 * -1", 0, true),
    ("", "2 ** 53 + 1 - 2 ** 53", 1, false),
    ("", "9007199254740992 + 1 - 9007199254740992", 1, false),
    ("", "1e21 + 1 - 1e21", 1, false),
    ("", "0.1 * 3 * 10", 3, false),
    ("", "4.35 * 100", 435, false),
    ("", "1 / 3 * 3", 1, true),
    ("", "1.5 + 1.5", 3, true),
    ("", "1.9 | 0", 1, true),
    ("", "~~1.7", 1, true),
    ("", "5 % 2", 1, true),
    ("", "5.5 % 2", 1, false),
    ("", "2 ** -1", 0, false),
    ("", "7 / 2 | 0", 3, true),
    ("", "(2147483647 + 1) | 0", 0, false),
    ("", "2 ** 32 | 0", 0, true),
    ("", "2 ** 32 + 1 | 0", 1, true),
    ("", "(-1 >>> 0) + 2", 1, false),
    ("", "Math.round(0.6)", 1, true),
    ("", "Math.round(-0.4)", 0, true),
    ("", "Math.max()", 0, false),
    ("", "Math.min(1, NaN)", 1, false),
    ("", "Math.trunc(1.9)", 1, true),
    ("", "Math.ceil(0.2)", 1, true),
    ("", "Math.sqrt(4)", 2, true),
    ("", "Math.pow(2, 0.5) * Math.pow(2, 0.5)", 2, false),
    ("", "parseInt('1x')", 1, true),
    ("", "parseFloat('1.5')", 1, false),
    ("", "+'1'", 1, true),
    ("", "+[]", 0, true),
    ("", "Number(null)", 0, true),
    ("", "Number(undefined)", 0, false),
    ("", "Number(true)", 1, true),
    ("", "('1' as any) - 0", 1, true),
    ("", "'a'.charCodeAt(0)", 97, true),
    ("", "'a'.charCodeAt(5)", 0, false),
    ("", "'abc'.indexOf('c')", 2, true),
    ("", "[5, 6].indexOf(6)", 1, true),
    ("", "[1, 2, 3].length - 2", 1, true),
    ("", "Infinity - Infinity", 0, false),
    ("", "0 * Infinity", 0, false),
    ("", "undefined", 1, false),
    ("", "null", 0, false),
    ("", "false", 0, false),
    ("", "'0'", 0, false),
    ("", "''", 0, false),
    ("", "[]", 0, false),
    ("", "[1]", 1, false),
    ("const e: any[] = [];", "e[0]", 0, false),
    ("const e: any[] = [1];", "e[0]", 1, true),
    ("const e: any[] = [1]; e.length = 0;", "e[0]", 1, false),
    ("const o: any = { valueOf() { return 1; } };", "o", 1, false),
    ("const o: any = {};", "o.x ?? 1", 1, true),
    ("const o: any = {};", "o.x?.y", 0, false),
    (
        "let v: any = 1; const bump = () => { v = 2; }; [0].forEach(bump);",
        "v",
        1,
        false,
    ),
    (
        "let v: any = 2; const bump = () => { v = 1; }; [0].forEach(bump);",
        "v",
        1,
        true,
    ),
    (
        "let v: any = 0; Promise.resolve().then(() => { v = 1; });",
        "v",
        0,
        true,
    ),
    (
        "let n = 0; for (let i = 0; i < 3; i++) { for (let j = 0; j < 2; j++) { n++; } }",
        "n",
        6,
        true,
    ),
    (
        "let n = 0; for (let i = 0; i < 3; i++) { for (let j = 0; j < 2; j++) { n++; } }",
        "n",
        1,
        false,
    ),
    ("let i = 0; for (; i < 1; i++) {}", "i", 1, true),
    ("let i = 0; for (; i < 1; i++) {}", "i", 0, false),
    (
        "let i = 0; while (true) { if (i >= 3) break; i += 2; }",
        "i",
        4,
        true,
    ),
    ("let i = 5; while (i-- > 0) {}", "i", -1, true),
    ("let c = 0; c++;", "c", 1, true),
    (
        "let c = 0; const inc = () => { c++; }; inc(); inc();",
        "c",
        2,
        true,
    ),
    (
        "let c = 0; for (const q of [1, 2, 3]) { c += q; }",
        "c",
        6,
        true,
    ),
    (
        "let c = 0; [1, 2].forEach((q) => { c += 1; });",
        "c",
        2,
        true,
    ),
    ("let c = 10; do { c -= 3; } while (c > 0);", "c", -2, true),
    (
        "let c = 1; for (let i = 0; i < 40; i++) { c *= 2; }",
        "c",
        0,
        false,
    ),
    (
        "let c = 1; for (let i = 0; i < 40; i++) { c *= 2; }",
        "c | 0",
        0,
        true,
    ),
    (
        "let c = 0; try { c = 1; throw 0; } catch { c += 1; }",
        "c",
        2,
        true,
    ),
    (
        "let c = 1; for (let i = 0; i < 60; i++) { c = c * 2 + 1; }",
        "c - (c - 1)",
        1,
        false,
    ),
    (
        "let c = 0.5; for (let i = 0; i < 1; i++) { c += 0.5; }",
        "c",
        1,
        true,
    ),
    (
        "let c = 0; for (let i = 0; i < 3; i++) { c += 0.5; }",
        "c",
        1,
        false,
    ),
    (
        "function* g() { yield 1; yield 2; } let c = 0; for (const q of g()) { c = q; }",
        "c",
        2,
        true,
    ),
    ("const [c = 1] = [undefined as any];", "c", 1, true),
    (
        "const fib = (n: number): number => n < 2 ? n : fib(n - 1) + fib(n - 2);",
        "fib(10)",
        55,
        true,
    ),
    ("", "JSON.parse('1')", 1, true),
    ("", "JSON.parse('2')", 1, false),
    ("", "JSON.parse('[1.5]')[0]", 1, false),
    ("", "JSON.parse('{\"length\":1}').length", 1, true),
    ("", "JSON.parse('[1,2]').length", 1, false),
    ("", "JSON.parse('\"a\"').length", 1, true),
    ("const u = new Uint8Array([1, 300]);", "u[0]", 1, true),
    ("const u = new Uint8Array([1, 300]);", "u[1]", 44, true),
    ("const u = new Uint8Array([1, 300]);", "u[5]", 1, false),
    ("const u = new Uint8Array([1, 300]);", "u.length", 2, true),
    ("const u = new Int8Array([255]);", "u[0]", -1, true),
    ("const u = new Float64Array([1.5, NaN]);", "u[0]", 1, false),
    ("const u = new Float64Array([1.5, NaN]);", "u[1]", 0, false),
    (
        "const u = new Float32Array([16777217]);",
        "u[0] - 16777216",
        1,
        false,
    ),
    (
        "const u = new Uint32Array([4294967295]);",
        "u[0] + 2 | 0",
        1,
        true,
    ),
    (
        "const dv = new DataView(new ArrayBuffer(8)); dv.setFloat64(0, 1.5);",
        "dv.getFloat64(0)",
        1,
        false,
    ),
    (
        "const dv = new DataView(new ArrayBuffer(8)); dv.setInt16(0, -1);",
        "dv.getUint16(0)",
        -1,
        false,
    ),
    (
        "const o = { get length() { return 2; } };",
        "o.length",
        1,
        false,
    ),
    (
        "const o = { get length() { return 2; } };",
        "o.length",
        2,
        true,
    ),
    ("const o: any = { length: 1.5 };", "o.length", 1, false),
    (
        "const o: any = { length: 1 }; o.length = 'x';",
        "o.length",
        1,
        false,
    ),
    (
        "const a: any[] = [1, 2]; a.length = 1;",
        "a.length",
        1,
        true,
    ),
    (
        "const a: any[] = [1]; const add = (q: any[]) => { q.push(2); }; add(a);",
        "a.length",
        1,
        false,
    ),
    ("const a: any[] = [1]; a[5] = 0;", "a.length", 1, false),
    ("const a: any[] = [1, 2]; delete a[1];", "a.length", 2, true),
    ("function h(p: any, q: any) {}", "h.length", 2, true),
    ("function h(p: any, q: any) {}", "h.length", 1, false),
    (
        "const s: any = [1, 2].length < 5 ? 'ab' : 'c';",
        "s.length",
        2,
        true,
    ),
    (
        "let s = ''; for (let i = 0; i < 3; i++) { s += 'ab'; }",
        "s.length",
        6,
        true,
    ),
    (
        "const m = new Map([[1, 2]]); m.set(3, 4);",
        "m.size",
        2,
        true,
    ),
    ("const m = new Set([1, 1, 2]);", "m.size", 3, false),
    ("", "new Date(0).getTime()", 0, true),
    ("", "new Date(NaN).getTime()", 0, false),
    ("", "new Array(3).length", 3, true),
    ("", "new Array(2, 3).length", 2, true),
    ("", "Array.from({ length: 2 }).length", 2, true),
    ("", "[...'ab'].length", 2, true),
    ("", "'a,b'.split(',').length", 2, true),
    ("", "Object.keys({ a: 1, b: 2 }).length", 2, true),
    ("", "[1, 2, 3].filter((q) => q > 1).length", 2, true),
    ("", "[[1], [2, 3]].flat().length", 3, true),
    ("", "[1, 2].concat([3]).length", 2, false),
    ("const rl = (...q: any[]) => q.length;", "rl(1, 2)", 2, true),
    (
        "const rl = (...q: any[]) => q.length;",
        "rl(...[1, 2, 3])",
        3,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "rl.apply(null, [1, 2])",
        2,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "rl.call(null, 1)",
        1,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "rl.bind(null, 1)(2)",
        2,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "Reflect.apply(rl, null, [1])",
        1,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "[7, 8].map(rl)[0]",
        3,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "[7, 8].map(rl)[0]",
        1,
        false,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "[7].reduce(rl as any, 0)",
        4,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "rl`a${1}b`",
        2,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "rl() + rl(1)",
        1,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length; const via = (f: any, w: any) => f(w, w);",
        "via(rl, 0)",
        1,
        false,
    ),
    (
        "const rl = (...q: any[]) => q.length; const o: any = { rl };",
        "o.rl(1)",
        1,
        true,
    ),
    (
        "const rl = (...q: any[]) => q.length; const o: any = { rl };",
        "o['r' + 'l'](1, 2)",
        1,
        false,
    ),
    (
        "const rl = (...q: any[]) => q.length;",
        "setTimeout(rl, 0, 1) && rl(1, 2)",
        1,
        false,
    ),
    (
        "const rm = (...q: any[]) => { q.pop(); return q.length; };",
        "rm(1, 2)",
        1,
        true,
    ),
    (
        "const rp = (...q: any[]) => { q.length = 0; return q.length; };",
        "rp(1)",
        1,
        false,
    ),
    (
        "const rr = (a: any, ...q: any[]) => q.length;",
        "rr()",
        0,
        true,
    ),
    (
        "const rr = (a: any, ...q: any[]) => q.length;",
        "rr(1, 2, 3)",
        2,
        true,
    ),
    (
        "const rr = (a: any, ...q: any[]) => q.length;",
        "rr(1, 2, 3)",
        3,
        false,
    ),
    (
        "class K { n: any; constructor(...q: any[]) { this.n = q.length; } } class L extends K {}",
        "new L(1, 2).n",
        2,
        true,
    ),
    (
        "class K { n: any; constructor(...q: any[]) { this.n = q.length; } } class L extends K { constructor() { super(1, 2, 3); } }",
        "new L().n",
        1,
        false,
    ),
    (
        "class K { static m(...q: any[]) { return q.length; } }",
        "K.m(1)",
        1,
        true,
    ),
    (
        "class K { m(...q: any[]) { return q.length; } }",
        "new K().m(1, 2)",
        1,
        false,
    ),
    (
        "const o: any = { set v(x: any) { this.n = x; }, m(...q: any[]) { this.v = q.length; } }; o.m(1);",
        "o.n",
        1,
        true,
    ),
    (
        "function na(this: any) { return arguments.length; }",
        "na(1, 2)",
        2,
        true,
    ),
    (
        "function na(this: any) { return arguments.length; }",
        "na(1, 2)",
        1,
        false,
    ),
];
