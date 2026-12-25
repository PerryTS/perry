// Rule R-RECV-CHAIN: a step of a constructor that the construction walk
// takes as running no code (a store that creates a key, a read of a method
// name) is one only while the constructed object's OWN prototype chain
// agrees. [[Set]] (ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor) and
// [[Get]] (10.1.8.1 OrdinaryGet) walk from the object's prototype, a
// subclass's first, and call an accessor they find with the object: the
// subclass's keys do not exist yet (13.3.7.1 SuperCall: the parent is
// constructed, then `this` is bound, then the fields are defined, then the
// rest of the derived constructor runs). A read there yields `undefined`,
// so none of those keys is definite.
// Negative controls: `recvchain-gen` (the accessors class bodies declare)
// and `recvchain-solved` (the accessors the solved prototypes hold).
use super::*;
use perry_hir::Module;

fn facts_with(src: &str, sabotage: Option<&str>) -> crate::ProgramFacts {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    let h = vec![(path, hir)];
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        unit_io: true,
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

fn definite(pf: &crate::ProgramFacts, class: &str, key: &str) -> bool {
    let t = pf
        .templates
        .iter()
        .find(|t| {
            t.display == class
                || [".", ":", " ", "/"]
                    .iter()
                    .any(|p| t.display.ends_with(&format!("{p}{class}")))
        })
        .unwrap_or_else(|| panic!("no template {class}"));
    let f = t
        .fields
        .iter()
        .find(|f| f.key == key)
        .unwrap_or_else(|| panic!("no field {class}.{key}"));
    eprintln!(
        "RECVCHAIN {class}.{key} definite={} slot={:?} chain={:?}",
        f.definite, f.slot, t.chain
    );
    f.definite
}

const SHOW: &str = "const seen: any[] = [];\n";
const BASE: &str = "class Base { constructor(v: any) { this.value = v; } }\n";

// Door 1: the base constructor's store meets the subclass's setter.
const SETTER: &str = "class Tex extends Base { constructor(v: any) { super(v); this.n = 5; this.o = null; }
  set value(v: any) { seen.push(this.n, this.o); this._v = v; } get value(): any { return this._v; } }
const a: any = new Tex(1); console.log(a.value, a.n, a.o, seen.length);\n";

#[test]
fn a_subclass_setter_under_a_key_the_base_stores_keeps_the_later_keys_open() {
    let src = format!("{SHOW}{BASE}{SETTER}");
    let pf = facts_with(&src, None);
    assert!(!definite(&pf, "Tex", "n"));
    assert!(!definite(&pf, "Tex", "o"));
}

#[test]
fn the_gen_control_claims_the_keys_again() {
    let src = format!("{SHOW}{BASE}{SETTER}");
    let pf = facts_with(&src, Some("recvchain-gen"));
    assert!(
        definite(&pf, "Tex", "n"),
        "the negative control must show the false claim"
    );
}

#[test]
fn a_field_definition_of_the_subclass_is_no_birth_key_either() {
    let src = format!(
        "{SHOW}{BASE}class D extends Base {{ n = 5; set value(v: any) {{ seen.push(this.n); this._v = v; }} get value(): any {{ return this._v; }} }}
const a: any = new D(1); console.log(a.value, a.n, seen.length);\n"
    );
    let pf = facts_with(&src, None);
    assert!(!definite(&pf, "D", "n"));
}

// Door 1 inside a method the base constructor's call is followed into.
#[test]
fn a_store_in_a_followed_method_meets_the_subclass_setter() {
    let src = format!(
        "{SHOW}class Base {{ constructor(v: any) {{ this.init(v); }} init(v: any) {{ this.value = v; }} }}
{SETTER}"
    );
    let pf = facts_with(&src, None);
    assert!(!definite(&pf, "Tex", "n"));
}

// Door 2: the base reads its own method's name; the subclass has a getter.
#[test]
fn a_method_name_read_meets_the_subclass_getter() {
    let src = format!(
        "{SHOW}class Base {{ constructor() {{ const f = this.m; this.f = f; }} m() {{ return 1; }} }}
class D extends Base {{ constructor() {{ super(); this.n = 5; }} get m(): any {{ seen.push(this.n); return () => 2; }} }}
const a: any = new D(); console.log(a.f(), a.n, seen.length);\n"
    );
    let pf = facts_with(&src, None);
    assert!(!definite(&pf, "D", "n"));
}

// The setter of the class's own chain that the walk cannot follow (it
// returns early) runs at the constructor's store all the same.
#[test]
fn an_own_setter_that_is_not_followed_observes_the_instance() {
    let src = format!(
        "{SHOW}class A {{ constructor(v: any) {{ this.value = v; this.n = 5; }}
  set value(v: any) {{ if (v === 0) return; seen.push(this.n); this._v = v; }} get value(): any {{ return this._v; }} }}
const a: any = new A(1); console.log(a.value, a.n, seen.length);\n"
    );
    let pf = facts_with(&src, None);
    assert!(!definite(&pf, "A", "n"));
}

// No loss: a subclass with no accessor under a key the base stores, one
// whose accessor is under another key, and one with a METHOD under the key
// (a writable data property on the chain: the store creates the own key,
// 10.1.9.2 steps 2-3) keep their keys.
#[test]
fn classes_without_an_accessor_under_a_stored_key_lose_nothing() {
    let src = format!(
        "{SHOW}{BASE}class D extends Base {{ constructor(v: any) {{ super(v); this.n = 5; this.o = null; }} get() {{ return this.n; }} }}
class E extends Base {{ constructor(v: any) {{ super(v); this.k = 5; }} set other(v: any) {{ seen.push(this.k); this._v = v; }} }}
class M extends Base {{ constructor(v: any) {{ super(v); this.q = 6; }} value2() {{ return this.q; }} }}
const a: any = new D(1); const e: any = new E(2); e.other = 1; const m: any = new M(3);
console.log(a.get(), a.o, e.k, m.value2(), a.value, seen.length);\n"
    );
    let pf = facts_with(&src, None);
    assert!(definite(&pf, "D", "n") && definite(&pf, "D", "o"));
    assert!(definite(&pf, "E", "k"));
    assert!(definite(&pf, "M", "q"));
    assert!(definite(&pf, "Base", "value"));
}

// Door 3: the accessor is installed at run time; only the solved
// prototypes know it.
const DEFPROP: &str = "class D extends Base { constructor(v: any) { super(v); this.n = 5; } }
Object.defineProperty(D.prototype, \"value\", { set(this: any, v: any) { seen.push(this.n); this._v = v; }, get(this: any) { return this._v; } });
const a: any = new D(1); console.log(a.value, a.n, seen.length);\n";

#[test]
fn an_accessor_defined_on_the_subclass_prototype_keeps_the_keys_open() {
    let src = format!("{SHOW}{BASE}{DEFPROP}");
    let pf = facts_with(&src, None);
    assert!(!definite(&pf, "D", "n"));
}

#[test]
fn the_solved_control_claims_the_keys_again() {
    let src = format!("{SHOW}{BASE}{DEFPROP}");
    let pf = facts_with(&src, Some("recvchain-solved"));
    assert!(
        definite(&pf, "D", "n"),
        "the negative control must show the false claim"
    );
}

#[test]
fn an_accessor_defined_on_the_class_s_own_prototype_keeps_its_keys_open() {
    let src = format!(
        "{SHOW}class A {{ constructor(v: any) {{ this.value = v; this.n = 5; }} }}
Object.defineProperty(A.prototype, \"value\", {{ set(this: any, v: any) {{ seen.push(this.n); this._v = v; }}, get(this: any) {{ return this._v; }} }});
const a: any = new A(1); console.log(a.value, a.n, seen.length);\n"
    );
    let pf = facts_with(&src, None);
    assert!(!definite(&pf, "A", "n"));
}

// An accessor defined on an unrelated class's prototype, under the same
// key, is on no chain of D: D keeps its keys.
#[test]
fn an_accessor_on_another_class_s_prototype_costs_nothing() {
    let src = format!(
        "{SHOW}{BASE}class D extends Base {{ constructor(v: any) {{ super(v); this.n = 5; }} get() {{ return this.n; }} }}
class Other {{ constructor() {{ this.z = 1; }} }}
Object.defineProperty(Other.prototype, \"value\", {{ set(this: any, v: any) {{ seen.push(this.z); }}, get(this: any) {{ return 0; }} }});
const a: any = new D(1); const o: any = new Other(); o.value = 3; console.log(a.get(), a.value, o.z, seen.length);\n"
    );
    let pf = facts_with(&src, None);
    assert!(definite(&pf, "D", "n"));
}
