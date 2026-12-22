// FNPROTO1 (2026-11-29): a read or call on a program function value (or a
// bound function whose root target is one) of a key its own keys lack.
// Such a function is born with %Function.prototype% as its [[Prototype]]
// (10.2.3 OrdinaryFunctionCreate) and owns `length`, `name` and, for a
// constructor, `prototype`; a bound function owns `length` and `name` and
// takes its target's [[Prototype]] (10.4.1.3). `f.bind( this )`,
// `f.call( x )`, `f.apply( x, a )` read the realm's Function.prototype
// method; a key neither the function nor its chain holds reads `undefined`.
// A program store of the key onto the function or onto Function.prototype,
// or a prototype change, keeps the site unproven.
use super::*;
use perry_hir::Module;

fn facts(src: &str) -> crate::ProgramFacts {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    let list: Vec<(String, &Module)> = vec![(path, &hir)];
    let cfg = FactsConfig {
        unit_io: true,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

fn sites(pf: &crate::ProgramFacts, key: &str) -> Vec<String> {
    let mi = pf
        .module_paths
        .iter()
        .position(|p| p == "a.ts")
        .expect("a.ts") as u32;
    pf.sites
        .iter()
        .filter(|s| s.module == mi && s.key == key && !s.access.is_store())
        .map(|s| format!("{:?} {:?}", s.verdict, s.receivers))
        .collect()
}

fn proven(v: &[String]) -> bool {
    !v.is_empty() && v.iter().all(|x| !x.starts_with("No("))
}

const F: &str = "function f(x: number) { return x + 1; }\n";

/// Node prints `3 4 2 true`.
#[test]
fn function_prototype_methods_on_a_program_function_are_proven() {
    let pf = facts(&format!(
        "{F}const g = f.bind(null, 1);\nconsole.log(f.call(null, 2), f.apply(null, [3]), g(), f.toString().length > 0);\n"
    ));
    for key in ["bind", "call", "apply", "toString"] {
        let v = sites(&pf, key);
        assert!(proven(&v), "{key}: {v:?}");
    }
}

/// The OrbitControls shape: a method bound in the constructor. Node prints `1`.
#[test]
fn bind_of_a_method_in_the_constructor_is_proven() {
    let pf = facts(
        "class C {\n  n = 1;\n  constructor() { this.onX = this.onX.bind(this); }\n  onX(): number { return this.n; }\n}\nconst c = new C();\nconst h = c.onX;\nconsole.log(h());\n",
    );
    let v = sites(&pf, "bind");
    assert!(proven(&v), "{v:?}");
}

/// A bound function's chain is its target's: `call` is Function.prototype's,
/// `handleEvent` is absent (`undefined`). Node prints `3 undefined`.
#[test]
fn a_bound_program_function_reads_its_targets_chain() {
    let pf = facts(&format!(
        "{F}const b: any = f.bind(null);\nconsole.log(b.call(null, 2), b.handleEvent);\n"
    ));
    for key in ["call", "handleEvent"] {
        let v = sites(&pf, key);
        assert!(proven(&v), "{key}: {v:?}");
    }
}

/// KEEP: a program store of `call` onto the function itself.
#[test]
fn an_own_call_stored_on_the_function_stays_unproven() {
    let pf = facts(&format!(
        "{F}(f as any).call = function () {{ return 0; }};\nconsole.log(f.call(null, 2));\n"
    ));
    assert!(!proven(&sites(&pf, "call")));
}

/// KEEP: a stored `undefined` is an own `call` too: the read ends at it
/// (10.1.8.1 step 2) and is not Function.prototype's. Node throws a TypeError
/// for each of these calls.
#[test]
fn an_own_call_that_is_undefined_is_not_the_intrinsic() {
    let define = "Object.defineProperty(f, \"call\", { get() { return undefined; } });";
    for own in ["(f as any).call = undefined;", define] {
        let pf = facts(&format!("{F}{own}\nconsole.log(f.call(null, 2));\n"));
        let v = sites(&pf, "call");
        assert!(
            !v.is_empty() && v.iter().all(|x| !x.starts_with("NativeMember")),
            "{own} {v:?}"
        );
    }
    let pf = facts(
        "const h: any = Object.prototype.hasOwnProperty;\nh.call = undefined;\nconsole.log(h.call({ a: 1 }, \"a\"));\n",
    );
    assert!(crate::has_own_calls_of(&pf, 0).is_empty());
}

/// KEEP: a program store of `call` onto Function.prototype.
#[test]
fn a_store_onto_function_prototype_stays_unproven() {
    let pf = facts(&format!(
        "{F}(Function.prototype as any).call = function () {{ return 0; }};\nconsole.log(f.call(null, 2));\n"
    ));
    assert!(!proven(&sites(&pf, "call")));
}

/// KEEP: the function's prototype replaced.
#[test]
fn a_replaced_prototype_stays_unproven() {
    let pf = facts(&format!(
        "{F}Object.setPrototypeOf(f, {{ call() {{ return 0; }} }});\nconsole.log(f.call(null, 2));\n"
    ));
    assert!(!proven(&sites(&pf, "call")));
}

/// KEEP: an async function is born with %AsyncFunction.prototype%, not
/// Function.prototype; this rule does not decide it.
#[test]
fn an_async_function_is_not_decided_here() {
    let pf = facts("async function af() { return 1; }\nconsole.log((af as any).handleEvent);\n");
    assert!(!proven(&sites(&pf, "handleEvent")));
}
