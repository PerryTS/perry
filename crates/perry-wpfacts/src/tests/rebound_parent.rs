//! A class whose heritage binding the program rebound before the class was
//! defined: `class P {}; P = class P2 {}; class K extends P {}`. HIR links
//! `K` to `P` by name, and the evaluated `extends` value (what the binding
//! holds at K's definition, here `P2`) is checked against that link after
//! the solve. ClassDefinitionEvaluation (ECMA-262 15.7.14) makes the
//! evaluated value the class object's [[Prototype]], so `super()` runs the
//! constructor of every class the binding can hold. Rule REBOUND
//! (`Gen::feed_parent`) gives the evaluated value to the class's prototype
//! nodes during the solve; without it `P2`'s constructor was declared
//! inactive while node ran it (VERIFY_FACTS exit 86, fixture
//! tests/parity/class_rebound_parent_ctor.js).

use super::*;

const HEAD: &str = "function hit(): any { return 1; }\n\
     var once = (cb: any, mod?: any) => () =>\n\
         (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);\n";

fn hit_runs(src: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    assert!(pf.body_reach.complete, "activated");
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

#[test]
fn super_reaches_the_class_a_rebound_heritage_binding_holds() {
    for (what, body) in [
        (
            "implicit constructor",
            "class P { }\n\
             (P as any) = class P2 { constructor() { hit(); } };\n\
             class K extends P { }\n\
             exports.k = new K();\n",
        ),
        (
            "explicit super()",
            "class P { }\n\
             (P as any) = class P2 { constructor() { hit(); } };\n\
             class K extends P { constructor() { super(); } }\n\
             exports.k = new K();\n",
        ),
        (
            "an inherited method",
            "class P { m() { return 0; } }\n\
             (P as any) = class P2 { m() { return hit(); } };\n\
             class K extends P { }\n\
             exports.k = (new K() as any).m();\n",
        ),
    ] {
        let src = format!(
            "{HEAD}var req = once((exports: any) => {{\n{body}}});\nconsole.log(req().k);\n"
        );
        assert!(hit_runs(&src), "{what}: P2 inactive\n{src}");
    }
}

#[test]
fn an_unchanged_heritage_binding_reaches_only_its_class() {
    let src = format!(
        "{HEAD}var req = once((exports: any) => {{\n\
         class P {{ }}\n\
         class Q {{ constructor() {{ hit(); }} }}\n\
         class K extends P {{ }}\n\
         exports.k = new K();\n\
         }});\nconsole.log(req().k, typeof Q);\n"
    );
    assert!(!hit_runs(&src), "Q is never constructed\n{src}");
}
