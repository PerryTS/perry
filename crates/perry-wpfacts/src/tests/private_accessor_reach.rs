//! A private accessor (`get #x()`, `set #x(v)`, `static get #x()`) is read
//! and written through `Expr::PrivateGuard` under its dispatch key
//! (`perry_hir::private_names::private_member_key`), not under its source
//! spelling: the class holds it under that key. SOUND3:
//! language/class/private-accessor-probe, language/class/class-advanced,
//! language/class/private-member-target-eval-order, language/class/private-brand-freshness,
//! language/class/private-error-texts, language/class/static-private-fields-stack.
use super::*;

/// Is accessor `key` (`setter` or getter) of class `class` active?
fn runs(src: &str, class: &str, key: &str, setter: bool) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_hir::monomorphize_module(&mut hir);
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    assert!(pf.body_reach.complete, "activated");
    let c = hir.classes.iter().find(|c| c.name == class).expect("class");
    let list = if setter { &c.setters } else { &c.getters };
    let id = list.iter().find(|(k, _)| k == key).expect("accessor").1.id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

#[test]
fn a_private_accessor_runs_where_its_guarded_access_reads_it() {
    let get = r##"class C {
  #n = 5;
  get #twice() { return this.#n * 2; }
  read() { return this.#twice; }
}
console.log(new C().read());"##;
    assert!(runs(get, "C", "#twice", false), "private getter inactive");
    let set = r##"class C {
  #n = 5;
  set #twice(v: number) { this.#n = v; }
  write(v: number) { this.#twice = v; return this.#n; }
}
console.log(new C().write(3));"##;
    assert!(runs(set, "C", "#twice", true), "private setter inactive");
    let stat = r##"class C {
  static get #sg() { return 2; }
  static both() { return C.#sg; }
}
console.log(C.both());"##;
    assert!(
        runs(stat, "C", "#sg", false),
        "static private getter inactive"
    );
}

/// Controls: an unread private getter stays inactive, and a public read of
/// the same spelling (`o["#twice"]`) is another property: it runs no private
/// getter.
#[test]
fn a_private_accessor_is_not_its_public_spelling() {
    let src = r##"class C {
  #n = 5;
  get #twice() { return this.#n * 2; }
  get #other() { return 1; }
  read() { return this.#twice; }
}
const c: any = new C();
console.log(c.read(), c["#other"]);"##;
    assert!(
        runs(src, "C", "#twice", false),
        "read private getter inactive"
    );
    assert!(
        !runs(src, "C", "#other", false),
        "public spelling ran the private getter"
    );
}

#[test]
fn a_private_getter_on_a_constructor_returned_function_is_reachable() {
    let src = r##"class Base { constructor(o) { return o; } }
class D extends Base {
    #f = 21;
    get #a() { return this.#f * 2; }
    static read(o) { return o.#a; }
}
function fn() {}
new D(fn);
console.log(D.read(fn));"##;
    assert!(runs(src, "D", "#a", false));
}

/// Does a read of `key` in `src` see the object literal as a receiver?
fn literal_read(src: &str, key: &str) -> bool {
    let pf = facts(src);
    pf.sites
        .iter()
        .filter(|s| s.key == key)
        .flat_map(|s| s.receivers.iter())
        .any(|r| r.contains("__AnonShape_"))
}

const RETURNED: &str = r##"class Base { constructor(o: any) { if (o) return o; } }
class D extends Base {
  got = 1; put = 2;
  set #v(x: any) { console.log(x, this.put); }
  get #q() { return this.got; }
  set #q(x: any) { console.log(x, this.put); }
  static run(o: any) { WRITE; }
}
D.run(new D(null));
const plain: any = { p: 1 };
new D(plain);
D.run(plain);"##;

/// A constructor that returns another object puts the brand on it, and its
/// prototype chain does not hold the setter: the setter still runs on it.
#[test]
fn a_private_setter_runs_on_a_constructor_returned_object() {
    for write in [
        "o.#v = 1",
        "o.#q = 1",
        "o.#q += 1",
        "o.#q++",
        "[o.#v] = [1]",
    ] {
        let src = RETURNED.replace("WRITE", write);
        assert!(literal_read(&src, "put"), "{write}");
    }
}

/// An update reads through the declared getter as a plain read does.
#[test]
fn a_private_update_runs_the_getter_on_a_constructor_returned_object() {
    for write in ["o.#q += 1", "o.#q++", "--o.#q"] {
        let src = RETURNED.replace("WRITE", write);
        assert!(literal_read(&src, "got"), "{write}");
    }
}

/// `o.#g()` runs the declared getter on `o`, and calls its value with `o` as
/// `this`, in every form of a call.
#[test]
fn a_called_private_getter_runs_on_a_constructor_returned_object() {
    for call in [
        "o.#g()",
        "o?.#g()",
        "o.#g?.()",
        "(o.#g)()",
        "o.#g(...[1])",
        "o.#g``",
    ] {
        let src = CALLED.replace("CALL", call);
        assert!(literal_read(&src, "got"), "getter: {call}");
        assert!(literal_read(&src, "own"), "value: {call}");
    }
}

const CALLED: &str = r##"class Base { constructor(o: any) { if (o) return o; } }
class D extends Base {
  got = 1; own = 2;
  get #g(): any { console.log(this.got); return function (this: any) { return this.own; }; }
  static run(o: any) { return CALL; }
}
console.log(D.run(new D(null)));
const plain: any = { p: 1 };
new D(plain);
console.log(D.run(plain));"##;

/// The copy of the setter in a class specialized from a generic one is a
/// callee beside the origin's, which the runtime applies.
#[test]
fn a_private_setter_of_each_specialized_class_runs() {
    let src = r##"class Box<T> {
  v: T;
  constructor(v: T) { this.v = v; }
  set #s(v: T) { this.v = v; }
  write(v: T) { this.#s = v; return this.v; }
}
console.log(new Box<number>(1).write(2), new Box<string>("a").write("b"));"##;
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_hir::monomorphize_module(&mut hir);
    let copies: Vec<_> = hir
        .classes
        .iter()
        .filter(|c| c.specialized_from.is_some())
        .collect();
    assert_eq!(copies.len(), 2);
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    for c in copies {
        let id = c.setters[0].1.id;
        assert!(
            pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id),
            "{}",
            c.name
        );
    }
}
