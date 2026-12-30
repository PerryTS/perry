//! A top-level store on a class's prototype object or on the class makes its
//! key only when nothing above takes or refuses it (ECMA-262 10.1.9.2 step
//! 2.a, 3-7: `derive::lookup::store_creates`).
//! `PERRY_FACTS_SABOTAGE=setcreates` takes every store.
use super::*;

fn verdicts(src: &str, sabotage: &str, key: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "a.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "a", "a.ts").expect("lowers");
    let vars = [("PERRY_FACTS_SABOTAGE", sabotage)];
    crate::provenance::with_env(&vars, || {
        let cfg = FactsConfig::default();
        let pf = crate::compute(&[("a.ts".to_string(), &hir)], &cfg);
        let v: Vec<String> = (pf.sites.iter())
            .filter(|s| s.key == key && !s.access.is_store())
            .map(|s| format!("{:?}", s.verdict))
            .collect();
        assert!(!v.is_empty(), "no site of .{key} in\n{src}");
        v
    })
}

fn decided(src: &str, sabotage: &str, key: &str) -> bool {
    verdicts(src, sabotage, key)
        .iter()
        .all(|v| v.starts_with("T0"))
}

#[track_caller]
fn refused(src: &str, key: &str) {
    assert!(!decided(src, "", key), ".{key} is decided in\n{src}");
    assert!(
        decided(src, "setcreates", key),
        "the control: .{key}: {:?} in\n{src}",
        verdicts(src, "setcreates", key)
    );
}

#[test]
fn a_frozen_object_prototype_refuses_the_names_it_owns() {
    let src = "Object.freeze(Object.prototype);
         class P {}
         P.prototype.toString = function () { return 'own'; };
         P.prototype.go = function () { return 'go'; };
         console.log(new P().toString(), new P().go());";
    refused(src, "toString");
    assert!(decided(src, "", "go"));
}

#[test]
fn a_frozen_object_prototype_refuses_a_key_the_program_gave_it() {
    refused(
        "(Object.prototype as any).go = function () { return 'inherited'; };
         Object.freeze(Object.prototype);
         class P {}
         P.prototype.go = function () { return 'own'; };
         console.log(new P().go());",
        "go",
    );
}

#[test]
fn a_read_only_property_of_object_prototype_refuses_its_key() {
    assert!(!decided(
        "Object.defineProperty(Object.prototype, 'go', { value: 1, writable: false });
         class P {}
         P.prototype.go = function () { return 'own'; };
         console.log(new P().go());",
        "",
        "go"
    ));
}

#[test]
fn a_parent_prototype_refuses_or_takes_its_keys() {
    for change in [
        "Object.freeze(A.prototype);",
        "Object.defineProperty(A.prototype, 'go', { value: 1, writable: false });",
        "Object.defineProperty(A.prototype, 'go', { set: function (f) {} });",
    ] {
        let src = format!(
            "class A {{ up() {{ return 1; }} }}
             {change}
             class B extends A {{}}
             B.prototype.go = function () {{ return 'own'; }};
             console.log(new B().go());"
        );
        assert!(!decided(&src, "", "go"), "decided in\n{src}");
    }
    assert!(decided(
        "class A { up() { return 1; } }
         class B extends A {}
         B.prototype.go = function () { return 'own'; };
         console.log(new B().go());",
        "",
        "go"
    ));
}

#[test]
fn a_static_store_of_a_name_the_function_chain_owns() {
    refused(
        "Object.freeze(Object.prototype);
         class P {}
         (P as any).toString = function () { return 'own'; };
         console.log((P as any).toString());",
        "toString",
    );
}
