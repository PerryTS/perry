//! `SiteFacts::closed_methods`: the receiver's class names the body only where
//! nothing can put another value under the key.

use super::*;

fn closed(src: &str) -> bool {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let calls: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "m" && s.is_call)
        .collect();
    assert!(!calls.is_empty(), "no call of m");
    calls.iter().all(|s| s.closed_methods)
}

const CLASSES: &str = "class A { m() { return 1; } z() { return 5; } } class B extends A { m() { return 2; } } class C extends A {}
const k: string = process.argv[2] || 'm';
function call(x: A) { return x.m(); }
";

#[test]
fn declared_methods_own_and_inherited() {
    assert!(closed(&format!(
        "{CLASSES} console.log(call(new A()), call(new B()), call(new C()));"
    )));
}

#[test]
fn a_computed_write_elsewhere_keeps_it() {
    assert!(closed(&format!(
        "{CLASSES} const o: any = {{}}; o[k] = () => 3; console.log(call(new A()), call(new B()), o);"
    )));
}

#[test]
fn a_computed_write_to_a_prototype_opens_it() {
    assert!(!closed(&format!(
        "{CLASSES} (A.prototype as any)[k] = () => 3; console.log(call(new A()), call(new B()));"
    )));
}

#[test]
fn a_computed_own_write_opens_it() {
    assert!(!closed(&format!(
        "{CLASSES} const a: any = new A(); a[k] = () => 3; console.log(call(a), call(new B()));"
    )));
}

#[test]
fn another_method_of_the_class_opens_it() {
    assert!(!closed(&format!(
        "{CLASSES} (A.prototype as any)[k] = A.prototype.z; console.log(call(new A()), call(new B()));"
    )));
}

/// POLYCALL2: `SiteFacts::class_targets` of the calls of `m`: per receiver
/// class name, the holder class name (every record must agree).
fn class_targets(src: &str) -> Vec<(String, String)> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let name = |cid: u32| {
        hir.classes
            .iter()
            .find(|c| c.id == cid)
            .map(|c| c.name.clone())
            .expect("a class of the module")
    };
    let mut seen: Option<Vec<(String, String)>> = None;
    for s in pf.sites.iter().filter(|s| s.key == "m" && s.is_call) {
        let t: Vec<(String, String)> = s
            .class_targets
            .iter()
            .map(|t| {
                let holder = hir
                    .classes
                    .iter()
                    .find(|c| c.id == t.holder)
                    .expect("holder");
                let body = holder
                    .methods
                    .iter()
                    .rev()
                    .find(|f| f.name == "m")
                    .expect("m");
                assert_eq!(body.id, t.function, "the holder declares the body");
                (name(t.class), name(t.holder))
            })
            .collect();
        if let Some(prev) = &seen {
            assert_eq!(prev, &t, "records of one call disagree");
        }
        seen = Some(t);
    }
    let mut t = seen.expect("no call of m");
    t.sort();
    t
}

fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut v: Vec<_> = p
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    v.sort();
    v
}

#[test]
fn class_targets_name_each_receiver_classes_body() {
    assert_eq!(
        class_targets(&format!(
            "{CLASSES} console.log(call(new A()), call(new B()), call(new C()));"
        )),
        pairs(&[("A", "A"), ("B", "B"), ("C", "A")])
    );
}

#[test]
fn class_targets_of_classes_in_a_wrapper_body() {
    assert_eq!(
        class_targets(
            "var mod = (function () { class P { m() { return 1; } } class Q { m() { return 2; } }
             return { P, Q }; })();
             function call(x: any) { return x.m(); }
             console.log(call(new mod.P()), call(new mod.Q()));"
        ),
        pairs(&[("P", "P"), ("Q", "Q")])
    );
}

#[test]
fn class_targets_absent_when_a_prototype_is_written() {
    assert!(class_targets(&format!(
        "{CLASSES} (B.prototype as any)[k] = () => 3; console.log(call(new A()), call(new B()));"
    ))
    .is_empty());
}

#[test]
fn class_targets_absent_for_a_field_holding_a_function() {
    assert!(
        class_targets(
            "class A { m() { return 1; } } class F { m: () => number = () => 2; }
         function call(x: any) { return x.m(); }
         console.log(call(new A()), call(new F()));"
        )
        .is_empty()
    );
}

#[test]
fn class_targets_absent_for_an_accessor() {
    assert!(
        class_targets(
            "class A { m() { return 1; } } class G { get m() { return () => 2; } }
         function call(x: any) { return x.m(); }
         console.log(call(new A()), call(new G()));"
        )
        .is_empty()
    );
}

#[test]
fn class_targets_absent_with_a_literal_receiver() {
    assert!(
        class_targets(
            "class A { m() { return 1; } }
         function call(x: any) { return x.m(); }
         console.log(call(new A()), call({ m() { return 2; } }));"
        )
        .is_empty()
    );
}

/// R-ABSENT-ARM: per record of the calls of `m`, whether the site is closed,
/// its target classes and the classes that lack `m` (every record must agree).
fn absent(src: &str) -> (bool, Vec<String>, Vec<String>) {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let names = |ids: &mut dyn Iterator<Item = u32>| {
        let mut v: Vec<String> = ids
            .map(|cid| {
                let class = hir.classes.iter().find(|c| c.id == cid);
                class.expect("a class of the module").name.clone()
            })
            .collect();
        v.sort();
        v
    };
    let mut seen = None;
    for s in pf.sites.iter().filter(|s| s.key == "m" && s.is_call) {
        let now = (
            s.closed_methods,
            names(&mut s.class_targets.iter().map(|t| t.class)),
            names(&mut s.class_absent.iter().copied()),
        );
        assert!(seen.is_none() || seen.as_ref() == Some(&now));
        seen = Some(now);
    }
    seen.expect("no call of m")
}

const LACKS: &str =
    "class A { m() { return 1; } } class B extends A {} class N { z() { return 3; } }
    class O extends N {} const k: string = process.argv.length > 9 ? 'm' : 'zz';
    function call(x: any) { return x.m(); }";
const CALLS: &str =
    "for (const x of [new A(), new B(), new N(), new O()]) try { call(x); } catch {}";

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn classes_that_lack_the_method_are_named_beside_the_targets() {
    assert_eq!(
        absent(&format!("{LACKS} {CALLS}")),
        (false, strs(&["A", "B"]), strs(&["N", "O"]))
    );
    // `null` and `undefined` may be beside them.
    assert_eq!(
        absent(&format!("{LACKS} {CALLS} try {{ call(null); }} catch {{}}")),
        (false, strs(&["A", "B"]), strs(&["N", "O"]))
    );
}

#[test]
fn no_class_is_absent_when_every_receiver_has_the_method_or_none_has() {
    assert_eq!(
        absent(&format!("{LACKS} call(new A()); call(new B());")),
        (true, strs(&["A", "B"]), vec![])
    );
    let none = absent(&format!("{LACKS} try {{ call(new N()); }} catch {{}}"));
    assert_eq!((none.1, none.2), (vec![], vec![]));
}

/// Each way an instance of `N` or `O` can gain `m`, and receivers that are no
/// class instance: the site names no targets and no absent class.
#[test]
fn a_class_that_may_gain_the_method_is_not_absent() {
    for gain in [
        "const n: any = new N(); n.m = () => 4; call(n);",
        "const n: any = new N(); n[k] = () => 4; call(n);",
        "(N.prototype as any).m = () => 4;",
        "(N.prototype as any)[k] = () => 4;",
        "Object.defineProperty(N.prototype, 'm', { get() { return () => 4; } });",
        "const n = new N(); Object.defineProperty(n, 'm', { value: () => 4 }); call(n);",
        "call(Object.assign(new N(), { m() { return 4; } }));",
        "const n = new N(); Object.setPrototypeOf(n, A.prototype); call(n);",
        "Object.setPrototypeOf(N.prototype, A.prototype);",
        "call({ m() { return 5; } });",
        "call({});",
        "call({ q: 1 });",
        "call('text');",
        "call(new Proxy(new N(), {}));",
    ] {
        let (closed, targets, lacks) = absent(&format!("{LACKS} {gain} {CALLS}"));
        assert!(
            !closed && targets.is_empty() && lacks.is_empty(),
            "{gain}: {targets:?} {lacks:?}"
        );
    }
}

/// The runtime refuses a new member on `Object.prototype` (a locked builtin
/// prototype), so such a store gives no instance the method.
#[test]
fn a_refused_store_on_object_prototype_leaves_the_class_absent() {
    assert_eq!(
        absent(&format!(
            "{LACKS} try {{ (Object.prototype as any).m = () => 4; }} catch {{}} {CALLS}"
        )),
        (false, strs(&["A", "B"]), strs(&["N", "O"]))
    );
}
