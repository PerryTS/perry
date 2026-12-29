//! Rule R-NULL-END: a read of a member the receiver's intrinsic chain
//! defines under a lock (`[].map`, `fn.call`, `map.get`, `re.exec`) is
//! never `undefined` only while the receiver's chain reaches that member. A
//! prototype on the chain that may be null ends the lookup with undefined (ECMA-262 10.1.8.1
//! OrdinaryGet step 2; 10.1.2.1 OrdinarySetPrototypeOf, B.2.2.1.2,
//! 13.2.5.5), whenever in the solve the null arrives.
//! `PERRY_FACTS_SABOTAGE=nullend`: the read keeps its claim.
use super::*;
use crate::model::WlOrder;
use perry_hir::ValueKinds as K;

const ORDERS: [Option<WlOrder>; 4] = [
    None,
    Some(WlOrder::Fifo),
    Some(WlOrder::Lifo),
    Some(WlOrder::Shuffle(7)),
];

/// The kinds claimed at the reads named `key` of `src`.
fn kinds_in(src: &str, key: &str, sabotage: Option<&str>, order: Option<WlOrder>) -> u16 {
    let cfg = FactsConfig {
        verify_facts: true,
        sabotage: sabotage.map(str::to_owned),
        max_work: Some(50_000_000),
        wl_order: order,
        ..Default::default()
    };
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!pf.stats.aborted);
    let at: Vec<u16> = pf
        .bindings
        .iter()
        .flat_map(|b| &b.value_kinds)
        .filter(|(_, k, _)| k == key)
        .map(|(_, _, kinds)| *kinds)
        .collect();
    at.iter().copied().reduce(|a, b| a | b).unwrap_or(K::ALL)
}

/// The rule adds nothing: the reads claim what they claim without it. (A
/// read past a class prototype or a literal holds `undefined` either way,
/// from that link's own field.)
fn rule_adds_nothing(src: &str, key: &str) {
    let k = kinds(src, key);
    for o in ORDERS {
        let off = kinds_in(src, key, Some("nullend"), o);
        assert_eq!(k, off, "{src}: {k:#x}, without the rule {off:#x}");
    }
}

/// In every worklist order.
fn kinds(src: &str, key: &str) -> u16 {
    let all: Vec<u16> = ORDERS
        .iter()
        .map(|&o| kinds_in(src, key, None, o))
        .collect();
    assert!(all.iter().all(|&k| k == all[0]), "{src}: {all:x?}");
    all[0]
}

#[test]
fn control_a_locked_member_is_never_undefined() {
    let src = "const c: any = [1, 2];\nconst m = c.map;\nconsole.log(m);\n";
    assert_eq!(kinds(src, "map"), K::FUNCTION);
}

#[test]
fn a_null_prototype_before_the_read() {
    for cut in [
        "Object.setPrototypeOf(c, null);",
        "Reflect.setPrototypeOf(c, null);",
        "c.__proto__ = null;",
        "if (Date.now() > 0) Object.setPrototypeOf(c, null);",
    ] {
        let src = format!("const c: any = [1, 2];\n{cut}\nconst m = c.map;\nconsole.log(m);\n");
        let k = kinds(&src, "map");
        assert_ne!(k & K::UNDEFINED, 0, "{cut}: {k:#x}");
    }
}

/// The null arrives after the read, in a later statement and in a function
/// the solve reaches late: the read holds `undefined` in every order.
#[test]
fn a_null_prototype_after_the_read() {
    for src in [
        "const c: any = [1, 2];\nconst m = c.map;\nconsole.log(m);\nObject.setPrototypeOf(c, null);\n",
        "function id(x: any): any { return x; }\n\
         function cut(x: any) { Object.setPrototypeOf(id(id(id(x))), id(id(null))); }\n\
         const c: any = [1, 2];\nconst m = c.map;\nconsole.log(m);\ncut(c);\n",
        "const c: any = [1, 2];\nfunction read(x: any) { const m = x.map; return m; }\n\
         console.log(read(c));\nconst cuts = [(x: any) => { x.__proto__ = null; }];\n\
         for (const f of cuts) f(c);\n",
    ] {
        let k = kinds(src, "map");
        assert_ne!(k & K::UNDEFINED, 0, "{src}: {k:#x}");
        assert_ne!(k & K::FUNCTION, 0, "{src}: {k:#x}");
    }
}

#[test]
fn a_prototype_set_to_null_and_back() {
    let src = "const c: any = [1, 2];\nObject.setPrototypeOf(c, null);\n\
               Object.setPrototypeOf(c, Array.prototype);\nconst m = c.map;\nconsole.log(m);\n";
    let k = kinds(src, "map");
    assert_ne!(k & K::FUNCTION, 0, "{k:#x}");
    assert_ne!(k & K::UNDEFINED, 0, "{k:#x}");
}

#[test]
fn every_kind_of_receiver() {
    for (birth, key) in [
        ("function () { return 7; }", "call"),
        ("new Map()", "get"),
        ("/a/", "exec"),
        ("class {}", "call"),
        ("function () {}.bind(null)", "call"),
    ] {
        let read = format!("const c: any = {birth};\nconst m = c.{key};\nconsole.log(m);\n");
        let cut = format!(
            "const c: any = {birth};\nObject.setPrototypeOf(c, null);\nconst m = c.{key};\nconsole.log(m);\n"
        );
        assert_eq!(kinds(&read, key) & K::UNDEFINED, 0, "{birth}");
        assert_ne!(kinds(&cut, key) & K::UNDEFINED, 0, "{birth}");
    }
}

/// The null is further up: OrdinaryGet follows the chain to its end.
#[test]
fn a_null_prototype_further_up_the_chain() {
    for (cut, key) in [
        ("Object.setPrototypeOf(c, Object.create(null));", "toString"),
        ("Object.setPrototypeOf(c, { __proto__: null });", "toString"),
        (
            "const a: any = { p: 1 }; const b: any = { q: 2 };\nObject.setPrototypeOf(a, b); \
          Object.setPrototypeOf(c, a);\nObject.setPrototypeOf(b, null);",
            "toString",
        ),
        (
            "Object.setPrototypeOf(c, new Proxy(Object.create(null), {}));",
            "toString",
        ),
        ("Object.setPrototypeOf(c, new Proxy({}, {}));", "map"),
        ("Object.setPrototypeOf(c, {});", "map"),
        (
            "Object.setPrototypeOf(c, /(?<g>a)/.exec(\"a\")!.groups!);",
            "toString",
        ),
    ] {
        for src in [
            format!("const c: any = [1, 2];\n{cut}\nconst m = c.{key};\nconsole.log(m);\n"),
            format!(
                "const c: any = [1, 2];\nfunction read(x: any) {{ const m = x.{key}; return m; }}\n\
                 console.log(read(c));\n{cut}\nconsole.log(read(c));\n"
            ),
        ] {
            let k = kinds(&src, key);
            assert_ne!(k & K::UNDEFINED, 0, "{src}: {k:#x}");
        }
    }
}

/// Two paths, one that ends in null: the member or `undefined`.
#[test]
fn a_chain_set_on_two_paths() {
    let src = "const c: any = [1, 2];\n\
               if (Date.now() > 0) Object.setPrototypeOf(c, Object.create(null));\n\
               else Object.setPrototypeOf(c, {});\n\
               const m = c.toString;\nconsole.log(m);\n";
    let k = kinds(src, "toString");
    assert_ne!(k & K::UNDEFINED, 0, "{k:#x}");
    assert_ne!(k & K::FUNCTION, 0, "{k:#x}");
}

/// A class instance's prototype, and its parent's, lose their own.
#[test]
fn a_class_prototype_whose_prototype_is_null() {
    let read = "const c: any = new C();\nconst m = c.toString;\nconsole.log(m);\n";
    let class = "class C { x = 1; }\n";
    rule_adds_nothing(&format!("{class}{read}"), "toString");
    for cut in [
        "Object.setPrototypeOf(C.prototype, null);\n",
        "Object.setPrototypeOf(C.prototype, Object.create(null));\n",
    ] {
        for src in [format!("{class}{cut}{read}"), format!("{class}{read}{cut}")] {
            let k = kinds(&src, "toString");
            assert_ne!(k & K::UNDEFINED, 0, "{src}: {k:#x}");
        }
    }
}

/// Chains that reach the member all the same, and one an own key ends.
#[test]
fn control_a_chain_that_holds_the_member() {
    for cut in [
        "Object.setPrototypeOf(c, {});",
        "Object.setPrototypeOf(c, [3]);",
        "Object.setPrototypeOf(c, Object.create([3]));",
        "Object.setPrototypeOf(c, new Proxy([3], {}));",
        "Object.setPrototypeOf(c, Object.create({}));",
        "class C { x = 1; }\nObject.setPrototypeOf(c, new C());",
        "Object.setPrototypeOf(c, { __proto__: null, toString() { return \"t\"; } });",
        "Object.setPrototypeOf(c, new Proxy({}, {}));",
    ] {
        let src =
            format!("const c: any = [1, 2];\n{cut}\nconst m = c.toString;\nconsole.log(m);\n");
        rule_adds_nothing(&src, "toString");
    }
}

#[test]
fn another_objects_null_prototype_changes_nothing() {
    let src = "const c: any = [1, 2];\nconst d: any = [3];\nObject.setPrototypeOf(d, null);\n\
               const m = c.map;\nconsole.log(m, d);\n";
    assert_eq!(kinds(src, "map"), K::FUNCTION);
}

/// The control: without the rule the read keeps its claim in every order.
#[test]
fn sabotage_claims_no_undefined() {
    for src in [
        "const c: any = [1, 2];\nObject.setPrototypeOf(c, null);\nconst m = c.map;\nconsole.log(m);\n",
        "const c: any = [1, 2];\nconst m = c.map;\nconsole.log(m);\nObject.setPrototypeOf(c, null);\n",
    ] {
        for o in ORDERS {
            assert_eq!(
                kinds_in(src, "map", Some("nullend"), o) & K::UNDEFINED,
                0,
                "{o:?}"
            );
        }
    }
    // The null one link further up.
    let src = "const c: any = [1, 2];\nObject.setPrototypeOf(c, Object.create(null));\n\
               const m = c.toString;\nconsole.log(m);\n";
    for o in ORDERS {
        let k = kinds_in(src, "toString", Some("nullend"), o);
        assert_eq!(k & K::UNDEFINED, 0, "{o:?}: {k:#x}");
    }
}
