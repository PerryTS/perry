//! Rule R-IMPLICIT-SUPER: a class without a constructor runs, at `new`, the
//! value its [[Prototype]] holds then (ECMA-262 15.7.14 step 14.a), also when
//! `extends` names a built-in constructor.
use super::*;

/// The receivers of the read in the constructor of the class that `link`
/// puts above `Bus`.
fn run(parent: &str, link: &str, sabotage: Option<&str>) -> Vec<String> {
    let src = format!(
        "import {{ EventEmitter }} from 'node:events';
         class A {{ p = 1; }}
         const a = new A();
         class Other {{ args: any; constructor() {{ this.args = a.p; }} }}
         class Bus extends {parent} {{}}
         class Logged extends Bus {{}}
         {link}
         console.log((new Logged() as any).args);"
    );
    let cfg = FactsConfig {
        sabotage: sabotage.map(String::from),
        ..FactsConfig::default()
    };
    facts_with(&src, cfg)
        .sites
        .iter()
        .filter(|s| s.key == "p" && !s.is_call)
        .flat_map(|s| s.receivers.iter())
        .map(|r| r.rsplit(':').next().unwrap_or(r).to_string())
        .collect()
}

#[test]
fn a_default_constructor_runs_the_parent_it_has_now() {
    for parent in ["EventEmitter", "Error"] {
        for link in [
            "Object.setPrototypeOf(Bus, Other);",
            "(Bus as any).__proto__ = Other;",
            "Reflect.setPrototypeOf(Bus, Other);",
        ] {
            assert_eq!(run(parent, link, None), ["A"], "{parent}: {link}");
        }
    }
}

#[test]
fn an_unchanged_class_runs_its_built_in_parent_only() {
    for parent in ["EventEmitter", "Error"] {
        assert!(run(parent, "", None).is_empty(), "{parent}");
    }
}

#[test]
fn the_sabotage_runs_the_named_parent_only() {
    let link = "Object.setPrototypeOf(Bus, Other);";
    assert!(run("EventEmitter", link, Some("implicitsuper")).is_empty());
}
