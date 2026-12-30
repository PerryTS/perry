//! Rule R-ADDON-EXPORTS: what `createRequire(..)(path)` returns from a
//! `.node` addon is a value foreign code made, so a call of it writes what it
//! is handed: the arguments, `this` and everything reachable from them
//! (Node-API `napi_set_property`, `napi_define_properties`,
//! `napi_delete_property`, `napi_call_function`, ...). Objects the addon is
//! not handed and the intrinsics keep their facts.

use super::*;
use crate::model::WlOrder;

const LOAD: &str = "import { createRequire } from \"node:module\";\n\
    const rq: any = createRequire(import.meta.url);\n";
const EXPORTS: &str = "const w: any = rq(\"./native/w.node\");\n";
const ORDERS: [(&str, WlOrder); 3] = [
    ("fifo", WlOrder::Fifo),
    ("lifo", WlOrder::Lifo),
    ("shuffle:1", WlOrder::Shuffle(1)),
];

fn facts_of(src: &str, node_addons: bool, order: WlOrder) -> ProgramFacts {
    let module = perry_parser::parse_typescript(src, "main.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "main", "main.ts").expect("lowers");
    let cfg = FactsConfig {
        node_addons,
        wl_order: Some(order),
        ..Default::default()
    };
    crate::compute(&[("main.ts".to_string(), &hir)], &cfg)
}

/// Whether each `zq` read or call of the program is proven, in source order.
fn proven(pf: &ProgramFacts) -> Vec<bool> {
    let mut v: Vec<_> = pf.sites.iter().filter(|s| s.key == "zq").collect();
    v.sort_by_key(|s| s.byte_offset);
    v.iter()
        .map(|s| !s.top && !matches!(s.verdict, Verdict::No(_) | Verdict::Dead))
        .collect()
}

/// `(what, the program's object, the statement that hands it over, the
/// read)`: the read is proven without the statement and not with it.
fn check(cases: &[(&str, &str, &str, &str)]) {
    let mut bad = Vec::new();
    for (what, decl, hand, read) in cases {
        for (name, order) in ORDERS {
            for (hand, want) in [("", true), (*hand, false)] {
                let src = format!("{LOAD}{EXPORTS}{decl}\n{hand}\nconsole.log({read});\n");
                let got = proven(&facts_of(&src, true, order));
                if got != [want] {
                    bad.push(format!("{what} {name} hand={hand:?}: {got:?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

const O: &str = "const o: any = { zq: 1 };";
const P: &str = "class P { fq = 1; zq() { return this.fq; } }\nconst p: any = new P();";

#[test]
fn an_object_handed_to_an_addon_function_is_written() {
    check(&[
        ("argument", O, "w.f(o);", "o.zq"),
        ("second argument", O, "w.f(1, o);", "o.zq"),
        ("spread", O, "w.f(...[o]);", "o.zq"),
        ("this", O, "w.f.call(o);", "o.zq"),
        ("apply", O, "Reflect.apply(w.f, null, [o]);", "o.zq"),
        ("new", O, "new w.C(o);", "o.zq"),
        ("the exports called", O, "w(o);", "o.zq"),
        ("kept, then a later call", O, "w.keep(o); w.poke();", "o.zq"),
        ("stored in the exports", O, "w.box = o; w.f();", "o.zq"),
        (
            "nested",
            "const o: any = { a: { b: { zq: 1 } } };",
            "w.f(o);",
            "o.a.b.zq",
        ),
        (
            "array element",
            "const a: any = [{ zq: 1 }];",
            "w.f(a);",
            "a[0].zq",
        ),
        ("a method on the instance", P, "w.f(p);", "p.zq()"),
        (
            "a method on the prototype",
            P,
            "w.f(P.prototype);",
            "p.zq()",
        ),
        ("the class", P, "w.f(P);", "p.zq()"),
    ]);
}

#[test]
fn an_object_an_addon_reaches_through_a_function_is_written() {
    check(&[
        ("returned by a callback", O, "w.f(() => o);", "o.zq"),
        ("forEach", O, "[o].forEach(w.f);", "o.zq"),
        (
            "promise reaction",
            O,
            "Promise.resolve(o).then(w.f);",
            "o.zq",
        ),
        ("timer argument", O, "setTimeout(w.f, 0, o);", "o.zq"),
    ]);
}

/// A callback the addon holds is called with whatever the addon holds.
#[test]
fn a_callback_handed_to_an_addon_gets_unknown_values() {
    for (name, order) in ORDERS {
        let src = format!(
            "{LOAD}{EXPORTS}function cb(q: any) {{ return q.zq; }}\n\
             cb({{ zq: 1 }});\nw.f(cb);\n"
        );
        assert_eq!(proven(&facts_of(&src, true, order)), [false], "{name}");
    }
}

/// Every way the program holds the exports is the one value.
#[test]
fn the_exports_are_unknown_however_the_program_holds_them() {
    for (what, get) in [
        ("computed path", "const f: any = rq(process.argv[2]).f;"),
        (
            "destructured",
            "const { f }: any = rq(\"./native/w.node\");",
        ),
        (
            "a field",
            "const h: any = { w: rq(\"./native/w.node\") }; const f = (x: any) => h.w.f(x);",
        ),
        (
            "the cached record",
            "rq(\"./native/w.node\"); const f: any = rq.cache[process.argv[2]].exports.f;",
        ),
    ] {
        for (name, order) in ORDERS {
            for (hand, want) in [("", true), ("f(o);", false)] {
                let src = format!("{LOAD}{get}\n{O}\n{hand}\nconsole.log(o.zq);\n");
                let got = proven(&facts_of(&src, true, order));
                assert_eq!(got, [want], "{what} {name} hand={hand:?}");
            }
        }
    }
}

/// The call is in the program before and after the require is.
#[test]
fn a_call_before_the_require_writes_its_arguments_too() {
    for (name, order) in ORDERS {
        let src = format!(
            "{LOAD}{O}\nlet w: any = {{ f(x: any) {{ return x; }} }};\n\
             function use() {{ return w.f(o); }}\nuse();\n\
             w = rq(\"./native/w.node\");\nuse();\nconsole.log(o.zq);\n"
        );
        assert_eq!(proven(&facts_of(&src, true, order)), [false], "{name}");
    }
}

/// Controls: an object the addon is not handed and the intrinsics keep their
/// facts.
#[test]
fn what_an_addon_is_not_handed_stays_proven() {
    for (name, order) in ORDERS {
        let src = format!(
            "{LOAD}{EXPORTS}{O}\nw.f({{ zq: 2 }});\nconsole.log(o.zq);\n\
             const M: any = Math;\n\
             function next(l: any) {{ return l.map((x: number) => x + 1); }}\n\
             console.log(M.max(1, 2), next([1, 2]));\n"
        );
        let pf = facts_of(&src, true, order);
        assert_eq!(proven(&pf), [true], "{name}");
        for key in ["max", "map"] {
            let s = pf.sites.iter().find(|s| s.key == key).expect(key);
            assert!(matches!(s.verdict, Verdict::NativeMember), "{name}: {s:?}");
        }
    }
}

/// Control: in a program without an approved addon no `.node` file loads, so
/// the result holds no unknown value.
#[test]
fn without_an_approved_addon_the_result_is_known() {
    for (node_addons, want) in [(true, true), (false, false)] {
        let src = format!("{LOAD}{EXPORTS}console.log(w.zq);\n");
        let pf = facts_of(&src, node_addons, WlOrder::Fifo);
        let s = pf.sites.iter().find(|s| s.key == "zq").expect("zq");
        assert_eq!(s.top, want, "node_addons={node_addons}: {s:?}");
    }
}
