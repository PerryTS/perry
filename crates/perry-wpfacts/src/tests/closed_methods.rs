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
    assert!(class_targets(
        "class A { m() { return 1; } } class F { m: () => number = () => 2; }
         function call(x: any) { return x.m(); }
         console.log(call(new A()), call(new F()));"
    )
    .is_empty());
}

#[test]
fn class_targets_absent_for_an_accessor() {
    assert!(class_targets(
        "class A { m() { return 1; } } class G { get m() { return () => 2; } }
         function call(x: any) { return x.m(); }
         console.log(call(new A()), call(new G()));"
    )
    .is_empty());
}

#[test]
fn class_targets_absent_with_a_literal_receiver() {
    assert!(class_targets(
        "class A { m() { return 1; } }
         function call(x: any) { return x.m(); }
         console.log(call(new A()), call({ m() { return 2; } }));"
    )
    .is_empty());
}
