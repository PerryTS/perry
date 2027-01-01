//! Rule PROTO-EQ (`Cons::PlainProto`, `solve/plain_proto.rs`): the true side
//! of `Object.getPrototypeOf(x) === Object.prototype` holds no value whose
//! [[Prototype]] is surely another object, or null (ECMA-262 20.1.2.12,
//! 10.1.1, 7.2.15). A plain-object walk (`if (Object.getPrototypeOf(v) ===
//! Object.prototype) for (const k in v) ..`) took every class instance,
//! array and function its operand may hold.
//! `PERRY_FACTS_PROTO_EQ=0` fails every test that expects a drop; the
//! sabotages turn a kept value into a false proof.
use super::*;

const TEST: &str = "Object.getPrototypeOf(v) === Object.prototype";

/// `x` (made by `make`) and `o` (a literal) both carry `k`: `x.k` is
/// `Object` (`Object("abc")` is a String wrapper, no `witness`), `o.k` makes
/// a `Cell`. `pick` returns `v` where `test` holds of it, else `o`. Is
/// `witness` proven, so did the test keep `x` out?
fn dropped(setup: &str, make: &str, test: &str, sabotage: Option<&str>) -> bool {
    let src = format!(
        r#"
        class Cell {{ witness = 1; }}
        class C {{ a = 1; }}
        class L extends Error {{}}
        class A extends Array {{}}
        class O extends Object {{}}
        function F(this: any) {{ this.a = 1; }}
        {setup}
        const x: any = {make};
        x.k = Object;
        const o: any = {{ k: (s: any) => new Cell() }};
        function pick(v: any): any {{
            if ({test}) return v;
            return o;
        }}
        const r: any = pick(process.argv.length > 5 ? x : o);
        console.log(r.k("abc").witness);
    "#
    );
    let pf = facts_with(
        &src,
        FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    );
    assert!(!pf.stats.aborted, "{src}");
    !matches!(site(&pf, "witness").verdict, Verdict::No(_))
}

/// Every value with another [[Prototype]] from birth: a class instance, `new
/// f()`, an Array, a function, a built-in object, `Object.create(p)`.
#[test]
fn values_with_another_prototype_are_dropped() {
    let makes = [
        "new C()",
        "new L()",
        "new (F as any)()",
        "[1, 2]",
        "() => 1",
        "function () {}",
        "class {}",
        "new Map()",
        "new Date(0)",
        "/a/",
        "new Error('e')",
        "Promise.resolve(1)",
        "Object.create({ p: 1 })",
        "Object.create(null)",
        "Object.create(C.prototype)",
        "Object.create(O.prototype)",
        "Object.create(Object.getPrototypeOf(new C()))",
        "__perry_declared_keys('k')",
    ];
    let bad: Vec<_> = makes
        .iter()
        .filter(|m| !dropped("", m, TEST, None))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// Kept: the realm does not declare this prototype as an entry of its own, so
/// the rule does not decide.
#[test]
fn values_with_an_undeclared_prototype_are_kept() {
    let makes = [
        "new Uint8Array(2)",
        "Object.create(Object.getPrototypeOf(new Map()))",
    ];
    let bad: Vec<_> = makes
        .iter()
        .filter(|m| dropped("", m, TEST, None))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// The same comparison written in its other forms.
#[test]
fn the_forms_of_the_test_narrow() {
    let tests = [
        "Object.prototype === Object.getPrototypeOf(v)",
        "Object.getPrototypeOf(v) == Object.prototype",
        "!(Object.getPrototypeOf(v) !== Object.prototype)",
        "!(Object.getPrototypeOf(v) != Object.prototype)",
        "v && typeof v === 'object' && Object.getPrototypeOf(v) === Object.prototype",
        "Reflect.getPrototypeOf(v) === Object.prototype",
    ];
    let bad: Vec<_> = tests
        .iter()
        .filter(|t| !dropped("", "new C()", t, None))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// Controls: another prototype on the right, and the false side.
#[test]
fn other_tests_drop_nothing() {
    for t in [
        "Object.getPrototypeOf(v) === Array.prototype",
        "Object.getPrototypeOf(v) !== Object.prototype",
        "Object.getPrototypeOf(o) === Object.prototype",
        "Object.getPrototypeOf(v) < Object.prototype",
        "Object.getPrototypeOf(v) >= Object.prototype",
        "!(Object.getPrototypeOf(v) > Object.prototype)",
    ] {
        assert!(!dropped("", "new C()", t, None), "{t}");
    }
}

/// The false side keeps the literal too: it removes nothing.
#[test]
fn the_false_side_keeps_a_literal() {
    let t = "Object.getPrototypeOf(v) !== Object.prototype";
    assert!(!dropped("", "{ q: 1 }", t, None));
}

/// Values whose [[Prototype]] is, or may be, `%Object.prototype%`.
#[test]
fn values_that_may_be_plain_are_kept() {
    let cases = [
        ("", "{ q: 1 }"),
        ("", "new Object()"),
        ("", "JSON.parse('{\"q\":1}')"),
        ("", "structuredClone(new C())"),
        ("", "Object.create(Object.prototype)"),
        ("", "Object.fromEntries([['q', 1]])"),
        ("", "Object.getOwnPropertyDescriptor({ q: 1 }, 'q')"),
        ("", "(function (..._: any[]) { return arguments; })(1)"),
        ("", "Reflect.construct(C, [], Object)"),
        ("", "Reflect.construct(C, [], F.bind(null) as any)"),
        ("", "new Proxy(new C(), {})"),
        ("", "{ __proto__: Object.prototype }"),
        ("F.prototype = Object.prototype;", "new (F as any)()"),
        ("(F as any).prototype = 5;", "new (F as any)()"),
        (
            "(F as any).prototype = 5;",
            "Reflect.construct(C, [], F as any)",
        ),
    ];
    let bad: Vec<_> = cases
        .iter()
        .filter(|(s, m)| dropped(s, m, TEST, None))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// Values whose prototype token only stands in for an object: the layout of
/// a CommonJS module's `exports` (keys declared, `%Object.prototype%`), and
/// `Object.prototype` read as the parent of a class over `Object`.
const STAND_IN: &[&str] = &[
    "__perry_declared_keys_object('q', 'k')",
    "Object.create(Object.getPrototypeOf(O.prototype))",
];

/// A prototype that is not known to be another object keeps the value
/// (`stand-in` takes each such token for an object of its own).
#[test]
fn a_value_whose_prototype_is_a_stand_in_is_kept() {
    for make in STAND_IN {
        assert!(!dropped("", make, TEST, None), "{make}");
        assert!(dropped("", make, TEST, Some("protoeq:stand-in")), "{make}");
    }
}

/// The prototype values are what keeps them (`kept` leaves that test out).
#[test]
fn without_the_prototype_values_a_plain_object_is_lost() {
    for (s, m) in [
        ("", "Object.create(Object.prototype)"),
        ("", "Object.fromEntries([['q', 1]])"),
        ("F.prototype = Object.prototype;", "new (F as any)()"),
        ("(F as any).prototype = 5;", "new (F as any)()"),
    ] {
        assert!(dropped(s, m, TEST, Some("protoeq:kept")), "{s} {m}");
    }
}

const RELINK: &[&str] = &[
    "Object.setPrototypeOf(a, Object.prototype)",
    "Reflect.setPrototypeOf(a, Object.prototype)",
    "a.__proto__ = Object.prototype",
];

/// A [[Prototype]] write brings the value back.
#[test]
fn a_relinked_value_is_kept() {
    for make in ["new C()", "[1]", "() => 1", "new Map()", "new (F as any)()"] {
        for w in RELINK {
            let m = format!("(() => {{ const a: any = {make}; {w}; return a; }})()");
            assert!(!dropped("", &m, TEST, None), "{m}");
        }
    }
}

/// What the write gives is unknown, or the object is one whose keys the
/// program defines by a computed name: the prototype values alone do not
/// tell, the write itself keeps the value (`relink` leaves that out).
#[test]
fn the_write_itself_keeps_a_value() {
    for make in [
        "(() => { const a: any = [1]; Object.setPrototypeOf(a, JSON.parse('{}')); return a; })()",
        "(() => { const a: any = new C(); \
         Object.defineProperty(a, process.argv[7] || 'q', { value: 1 }); return a; })()",
    ] {
        assert!(!dropped("", make, TEST, None), "{make}");
        assert!(dropped("", make, TEST, Some("protoeq:relink")), "{make}");
    }
}

/// `y` passes the test only once the worklist is empty (nothing is known of
/// its prototype), and what it then runs relinks `x`: in every worklist
/// order the write is found after `x` was dropped.
#[test]
fn a_write_found_after_the_drop_brings_the_value_back() {
    let of = |sabotage: Option<&str>| {
        let src = r#"
        class Cell { witness = 1; }
        class C { a = 1; k: any = Object; }
        const x: any = new C();
        const o: any = { k: (s: any) => new Cell(), link: () => 1 };
        function pick(v: any): any {
            if (Object.getPrototypeOf(v) === Object.prototype) return v;
            return o;
        }
        const y: any = Object.create(((): any => { throw 1; })());
        y.link = () => { Object.setPrototypeOf(x, Object.prototype); };
        pick(process.argv.length > 6 ? y : o).link();
        const q: any = pick(process.argv.length > 5 ? x : o);
        console.log(q.k("abc").witness);
        "#;
        let pf = facts_with(
            src,
            FactsConfig {
                sabotage: sabotage.map(str::to_string),
                ..FactsConfig::default()
            },
        );
        !matches!(site(&pf, "witness").verdict, Verdict::No(_))
    };
    assert!(!of(None));
    assert!(of(Some("protoeq:late")));
}

/// Nothing is known of the prototype at the end of the solve: no proof that
/// it is another object. The value is held while the solve runs and passed
/// at its end.
#[test]
fn a_value_with_no_known_prototype_is_kept() {
    for make in [
        "Object.create((() => { throw 1; })())",
        "Reflect.construct(C, [], new Proxy(F as any, { get(): any { throw 1; } }))",
    ] {
        assert!(!dropped("", make, TEST, None), "{make}");
        assert!(dropped("", make, TEST, Some("protoeq:late")), "{make}");
    }
}

/// Conservative: the constructor of a built-in container hands the instance
/// out and gives an unknown value beside it, which every test passes.
#[test]
fn an_instance_of_a_container_subclass_is_kept() {
    assert!(!dropped("", "new A()", TEST, None));
}

/// The `getPrototypeOf` trap of a Proxy runs inside the test and may store
/// another value in the tested binding: past the test it holds that value.
#[test]
fn a_binding_the_trap_writes_is_kept() {
    let src = r#"
        class Cell { witness = 1; }
        const o: any = { k: (s: any) => new Cell() };
        const x: any = new Date(0);
        x.k = Object;
        let v: any = o;
        const p: any = new Proxy({}, { getPrototypeOf() { v = x; return Object.prototype; } });
        v = p;
        let r: any = o;
        if (Object.getPrototypeOf(v) === Object.prototype) r = v;
        console.log(r.k("abc").witness);
    "#;
    let pf = facts_with(src, FactsConfig::default());
    assert!(!pf.stats.aborted);
    assert!(matches!(site(&pf, "witness").verdict, Verdict::No(_)));
}

/// Code outside the program that holds the value may give it back as an
/// unknown one, and a [[Prototype]] write on that names no object.
#[test]
fn an_escaped_value_is_kept() {
    for setup in [
        "const e: any = new C(); const box: any = structuredClone({}); box.go = e;",
        "const e: any = new C(); const box: any = structuredClone({}); box.go = e;
         Object.setPrototypeOf(box.go, Object.prototype);",
    ] {
        assert!(!dropped(setup, "e", TEST, None), "{setup}");
    }
    let setup = "const e: any = new C(); const box: any = structuredClone({}); box.go = e;";
    assert!(dropped(setup, "e", TEST, Some("protoeq:escape")));
}

/// A module the solve does not see may replace `Object.getPrototypeOf`.
#[test]
fn beside_an_unseen_module_nothing_is_dropped() {
    let setup = "import { take } from 'some-package';\nconst e: any = new C(); take(1);";
    assert!(!dropped(setup, "e", TEST, None));
    assert!(dropped(setup, "e", TEST, Some("protoeq:member")));
}

/// A replaced `Object`: its `getPrototypeOf` and its `prototype` are
/// anything. The member test and the guard on the global both see it
/// (`member` leaves out both).
#[test]
fn a_replaced_global_object_drops_nothing() {
    let setup = "(globalThis as any).Object = { getPrototypeOf: () => 1, prototype: 1 };";
    assert!(!dropped(setup, "new C()", TEST, None));
    assert!(dropped(setup, "new C()", TEST, Some("protoeq:member")));
}

/// A replaced `getPrototypeOf`: the member call answers anything. `Reflect`'s
/// does not decide for `Object`'s, nor the other way round.
#[test]
fn a_replaced_get_prototype_of_drops_nothing() {
    let patch = |ns: &str| {
        format!(
            "Object.defineProperty({ns}, 'getPrototypeOf', {{ value: () => Object.prototype }});"
        )
    };
    let reflect = "Reflect.getPrototypeOf(v) === Object.prototype";
    for (ns, test) in [("Object", TEST), ("Reflect", reflect)] {
        assert!(!dropped(&patch(ns), "new C()", test, None), "{ns}");
        assert!(
            dropped(&patch(ns), "new C()", test, Some("protoeq:member")),
            "{ns}"
        );
    }
    assert!(dropped(&patch("Reflect"), "new C()", TEST, None));
    assert!(dropped(&patch("Object"), "new C()", reflect, None));
}
