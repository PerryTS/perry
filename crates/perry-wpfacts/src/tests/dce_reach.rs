use super::*;

const SRC: &str = "function dead() { return 1; }\n\
function live() { return 2; }\n\
function alsoDead() { return dead(); }\n\
console.log(live());\n";

fn id_of(src: &str, name: &str) -> u32 {
    let m = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&m, "t", "t.ts").expect("lowers");
    hir.functions
        .iter()
        .find(|f| f.name == name)
        .expect(name)
        .id
}

fn ident(id: u32) -> crate::BodyIdentity {
    ("t.ts".to_string(), id, String::new())
}

#[test]
fn inactive_is_the_complement_of_reach_for_classified_bodies() {
    let pf = facts(SRC);
    let (dead, live) = (id_of(SRC, "dead"), id_of(SRC, "live"));
    assert!(pf.body_reach.complete);
    assert!(pf.body_reach.inactive(&ident(dead)), "dead can never run");
    assert!(!pf.body_reach.inactive(&ident(live)), "live runs");
    // A new or unknown identity is active, never inactive.
    assert!(!pf.body_reach.inactive(&ident(9_999)));
    assert!(
        !pf.body_reach
            .inactive(&("other.ts".to_string(), dead, String::new()))
    );
}

#[test]
fn an_incomplete_reach_marks_nothing_inactive() {
    // A zero wall-clock budget interrupts this graph before it can classify bodies.
    // (The points-to bound switches to the finite fallback instead.)
    let big = format!(
        "{SRC}function f(x: any) {{ return x.k; }} {}",
        "console.log(f({k: 1}));".repeat(256)
    );
    let pf = facts_with(
        &big,
        FactsConfig {
            budget_secs: Some(0),
            ..Default::default()
        },
    );
    assert!(
        pf.stats.aborted && !pf.body_reach.complete,
        "the control must be interrupted"
    );
    let dead = id_of(&big, "dead");
    assert!(!pf.body_reach.inactive(&ident(dead)));
    // The same set, completed, calls it inactive: the flag is what stops it.
    let mut done = facts(&big).body_reach;
    assert!(done.inactive(&ident(dead)));
    done.complete = false;
    assert!(!done.inactive(&ident(dead)));
}

#[test]
fn the_exported_classification_is_the_reach_predicate() {
    let pf = facts_with(
        SRC,
        FactsConfig {
            dce_bodies: true,
            ..Default::default()
        },
    );
    let map = pf.verification_bodies.as_ref().expect("exported");
    assert!(!map.is_empty());
    for (k, active) in map {
        assert_eq!(*active, !pf.body_reach.inactive(k), "{k:?}");
    }
    assert_eq!(map.get(&ident(id_of(SRC, "dead"))), Some(&false));
}

#[test]
fn an_async_generator_return_reads_the_promise_constructor() {
    // AsyncGenerator.prototype.return runs PromiseResolve(%Promise%, value),
    // which calls a `constructor` getter on a promise argument; `mark` runs
    // exactly when the getter does.
    let src = "async function* rows() { yield 1; }\n\
function mark() { return 0; }\n\
const value = Promise.resolve(3);\n\
Object.defineProperty(value, \"constructor\", { get() { mark(); return Promise; } });\n\
rows().return(value).then((r) => console.log(r.done));\n";
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    perry_transform::transform_generators(&mut hir);
    let mark = hir
        .functions
        .iter()
        .find(|f| f.name == "mark")
        .expect("mark")
        .id;
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(mark)),
        "the getter runs, so mark does"
    );
}

#[test]
fn a_proxy_call_method_runs_the_apply_trap() {
    // `p.call(...)` on a Proxy is the HIR's fused `ProxyGet(p, "call")` call:
    // the runtime runs the Proxy's [[Call]], so the handler's `apply` trap
    // runs; `mark` runs exactly when the trap does.
    let src = "function mark() { return 0; }\n\
function method(this: any, a: number) { return this.x + a; }\n\
const callable: any = new Proxy(method, { apply(t: any, r: any, args: any[]) { mark(); return t.apply(r, args); } });\n\
console.log(callable.call({ x: 7 }, 2));\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "mark"))),
        "the apply trap runs"
    );
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "method"))),
        "the target runs"
    );
}

#[test]
fn a_second_define_under_one_computed_key_installs_its_accessor() {
    // Two defines under one local Symbol key: the data define, then the
    // accessor define that replaces it. The getter runs on the read; `mark`
    // runs exactly when it does.
    let src = "function mark() { return 0; }\n\
const o: any = {};\n\
const key = Symbol(\"k\");\n\
Object.defineProperty(o, key, { value: 11, writable: true, configurable: true });\n\
Object.defineProperty(o, key, { get: function () { mark(); return 22; } });\n\
console.log(o[key]);\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "mark"))),
        "the getter runs"
    );
}

#[test]
fn numeric_and_named_redefinitions_keep_the_getter_reachable() {
    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!(
                "../../../../tests/parity/language/object/facts_dce_keyed_getter/",
                $name
            ))
        };
    }
    for (name, src, value) in [
        ("x1", fixture!("x1.ts"), 42),
        ("named", fixture!("named.ts"), 42),
        ("string-number", fixture!("string-number.ts"), 43),
        ("literal-redefined", fixture!("literal-redefined.ts"), 44),
        ("define-redefined", fixture!("define-redefined.ts"), 45),
        ("for-in", fixture!("for-in.ts"), 46),
        ("reflect-get", fixture!("reflect-get.ts"), 47),
        ("arguments-original", fixture!("arguments-original.cjs"), 42),
    ] {
        // mark is reachable exactly when the final getter's body is.
        let body = format!("return {value};");
        assert!(src.contains(&body), "{name}: getter marker exists");
        let src = format!(
            "function mark() {{ return 0; }}\n{}",
            src.replace(&body, &format!("mark(); {body}"))
        );
        let pf = facts(&src);
        assert!(pf.body_reach.complete, "{name}: solve completes");
        assert!(
            !pf.body_reach.inactive(&ident(id_of(&src, "mark"))),
            "{name}: the read runs the getter"
        );
    }
}

#[test]
fn an_unobserved_getter_stays_inactive_beside_a_redefined_index() {
    let src = format!(
        "function cold() {{ return 0; }}\nconst unrelated = {{ get unread() {{ cold(); return 1; }} }};\n{}",
        include_str!("../../../../tests/parity/language/object/facts_dce_keyed_getter/x1.ts")
    );
    let pf = facts(&src);
    assert!(pf.body_reach.complete);
    assert!(
        pf.body_reach.inactive(&ident(id_of(&src, "cold"))),
        "an index read does not activate every getter"
    );
}

#[test]
fn a_derived_class_field_reaches_a_base_constructor_proxy_define_property_trap() {
    // ECMA-262 13.3.7.1 SuperCall / 7.3.33 InitializeInstanceElements: a
    // derived class's instance fields are defined on the object returned by
    // `super()`, so a Proxy returned by the base constructor runs its
    // `defineProperty` trap.
    for (name, derived_body) in [
        ("implicit-ctor", "x = 8;"),
        ("explicit-super", "x = 8; constructor() { super(); }"),
        (
            "forwarded-super",
            "x = 8; constructor(...a: any[]) { super(...a); }",
        ),
    ] {
        let src = format!(
            "function mark() {{ return 0; }}\n\
class Base {{\n\
  constructor() {{\n\
    return new Proxy({{}}, {{\n\
      defineProperty(t: any, k: any, d: any) {{\n\
        mark();\n\
        return Reflect.defineProperty(t, k, d);\n\
      }}\n\
    }});\n\
  }}\n\
}}\n\
class Derived extends Base {{ {derived_body} }}\n\
const v: any = new Derived();\n\
console.log(v.x);\n"
        );
        let pf = facts(&src);
        assert!(pf.body_reach.complete, "{name}: solve completes");
        assert!(
            !pf.body_reach.inactive(&ident(id_of(&src, "mark"))),
            "{name}: the Proxy defineProperty trap runs"
        );
    }
}

#[test]
fn iterator_prototype_helper_call_on_plain_iterator_reaches_next_and_callback() {
    let src = "function markNext() { return 0; }\n\
function markCb() { return 0; }\n\
function plain(n: number): any {\n\
  let i = 0;\n\
  return {\n\
    next() {\n\
      markNext();\n\
      return i < n ? { value: i++, done: false } : { value: undefined, done: true };\n\
    }\n\
  };\n\
}\n\
const P: any = Iterator.prototype;\n\
console.log(JSON.stringify(P.toArray.call(plain(2))));\n\
console.log(JSON.stringify(P.map.call(plain(2), (v: number) => { markCb(); return v + 1; }).toArray()));\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markNext"))),
        "next runs\n{}",
        pf.dump_text()
    );
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markCb"))),
        "callback runs\n{}",
        pf.dump_text()
    );
}

#[test]
fn iterator_helper_on_program_iterator_reaches_next() {
    for (name, src) in [
        (
            "extends-Iterator",
            "function markNext() { return 0; }\n\
function markCb() { return 0; }\n\
class MyIt extends Iterator<any> {\n\
  n = 0;\n\
  next() { markNext(); this.n++; return { done: this.n > 2, value: this.n }; }\n\
}\n\
console.log([...new MyIt().map((x: any) => { markCb(); return x * 2; })].join());\n",
        ),
        (
            "object-create-iter-proto",
            "function markNext() { return 0; }\n\
function markCb() { return 0; }\n\
const iterProto = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));\n\
const it: any = Object.create(iterProto);\n\
let n = 0;\n\
it.next = function () { markNext(); n++; return { done: n > 2, value: n }; };\n\
console.log([...it.map((x: any) => { markCb(); return x * 2; })].join());\n",
        ),
    ] {
        let pf = facts(src);
        assert!(pf.body_reach.complete, "{name}: solve completes");
        assert!(
            !pf.body_reach.inactive(&ident(id_of(src, "markNext"))),
            "{name}: next runs\n{}",
            pf.dump_text()
        );
        assert!(
            !pf.body_reach.inactive(&ident(id_of(src, "markCb"))),
            "{name}: callback runs\n{}",
            pf.dump_text()
        );
    }
}

#[test]
fn promise_static_call_with_program_constructor_reaches_constructor_and_callbacks() {
    let src = "function markCtor() { return 0; }\n\
function markRes() { return 0; }\n\
function markZ() { return 0; }\n\
class C {\n\
  constructor(ex: any) {\n\
    markCtor();\n\
    ex(() => { markRes(); }, () => {});\n\
  }\n\
}\n\
function Z() { markZ(); }\n\
Promise.resolve.call(C, 1);\n\
Promise.all.call(Z, []);\n\
console.log(\"ok\");\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markCtor"))),
        "C constructor runs"
    );
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markRes"))),
        "resolve callback runs"
    );
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markZ"))),
        "Z constructor runs"
    );
}

/// ECMA-262 27.2.1.5 NewPromiseCapability(C) runs `new C(executor)`, and a
/// derived class's implicit constructor runs InitializeInstanceElements
/// (7.3.33) after `super(...)` returns: a Promise subclass with instance
/// fields runs its field initializers for every Promise static called with it
/// as `this`, its own fields or a user parent's. node: each run prints `g`.
#[test]
fn promise_static_with_a_fielded_subclass_this_runs_its_field_initializers() {
    let classes = [
        ("own field", "class P extends Promise<any> { f = g(); }"),
        (
            "inherited field",
            "class B extends Promise<any> { f = g(); }\nclass P extends B {}",
        ),
    ];
    let calls = [
        "Promise.resolve.call(P, 1);",
        "Promise.reject.call(P, 1);",
        "Promise.withResolvers.call(P);",
        "Promise.try.call(P, () => 1);",
        "Promise.all.call(P, []);",
        "Promise.allSettled.call(P, []);",
        "Promise.race.call(P, []);",
        "Promise.any.call(P, [1]);",
    ];
    for (what, decl) in classes {
        for call in calls {
            let src = format!(
                "function g() {{ console.log(\"g\"); return 0; }}\n\
{decl}\n\
{call}\n\
console.log(\"ok\");\n"
            );
            let pf = facts(&src);
            assert!(pf.body_reach.complete, "{what} / {call}: solve completes");
            assert!(
                !pf.body_reach.inactive(&ident(id_of(&src, "g"))),
                "{what} / {call}: the field initializer runs"
            );
        }
    }
}

/// The cheap path stays for a subclass with no instance field: nothing of
/// the program runs in its construction, so a function only a field could
/// call stays dead.
#[test]
fn promise_static_with_a_fieldless_subclass_this_runs_no_program_code() {
    let src = "function g() { return 0; }\n\
class P extends Promise<any> {}\n\
Promise.resolve.call(P, 1);\n\
console.log(\"ok\");\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        pf.body_reach.inactive(&ident(id_of(src, "g"))),
        "g never runs"
    );
}

#[test]
fn collection_constructor_reaches_subclass_adder_override() {
    let src = "function markSet() { return 0; }\n\
function markAdd() { return 0; }\n\
class MyMap extends Map<any, any> {\n\
  set(k: any, v: any) { markSet(); return super.set(k, v); }\n\
}\n\
class MySet extends Set<any> {\n\
  add(v: any) { markAdd(); return super.add(v); }\n\
}\n\
new MyMap([[\"a\", 1]]);\n\
new MySet([1]);\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markSet"))),
        "Map constructor calls MyMap.prototype.set"
    );
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markAdd"))),
        "Set constructor calls MySet.prototype.add"
    );
}

/// A parent set holding `Promise` and a program class still constructs the
/// program class: only a parent set that is `Promise` alone takes the cheap
/// path.
#[test]
fn promise_static_with_a_mixed_promise_parent_runs_the_program_parent() {
    let src = "function mark() { return 0; }\n\
class C {\n\
  constructor(ex: any) { mark(); ex(() => {}, () => {}); }\n\
}\n\
const B: any = Math.random() > 2 ? Promise : C;\n\
class P extends B {}\n\
Promise.resolve.call(P, 1);\n\
console.log(\"ok\");\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "mark"))),
        "C's constructor runs"
    );
}

/// ECMA-262 27.2.4.6 Promise.reject: the reason is passed to the
/// capability's reject function, the second executor callback.
#[test]
fn promise_reject_with_a_program_constructor_passes_the_reason_to_reject() {
    let src = "function mark() { return 0; }\n\
function C(ex: any) { ex(() => {}, (e: any) => e.run()); }\n\
Promise.reject.call(C, { run() { mark(); } });\n\
console.log(\"ok\");\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "mark"))),
        "the reason reaches the reject callback"
    );
}

/// Two collection subclasses built at one `new` site each reach their own
/// adder override.
#[test]
fn collection_subclasses_from_one_site_each_reach_their_adder() {
    let src = "function markA() { return 0; }\n\
function markB() { return 0; }\n\
class A extends Map<any, any> {\n\
  set(k: any, v: any) { markA(); return super.set(k, v); }\n\
}\n\
class B extends Map<any, any> {\n\
  set(k: any, v: any) { markB(); return super.set(k, v); }\n\
}\n\
for (const K of [A, B]) new K([[\"a\", 1]]);\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markA"))),
        "A.set runs"
    );
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "markB"))),
        "B.set runs"
    );
}

/// ECMA-262 27.1.4.12 / 27.1.4.4: `take` and `drop` convert their limit with
/// ToNumber, so a program `valueOf` on it runs.
#[test]
fn iterator_take_and_drop_limits_run_their_value_of() {
    for helper in ["take", "drop"] {
        let src = format!(
            "function mark() {{ return 0; }}\n\
const P: any = Iterator.prototype;\n\
const plain: any = {{ next() {{ return {{ value: 1, done: true }}; }} }};\n\
P.{helper}.call(plain, {{ valueOf() {{ mark(); return 1; }} }});\n"
        );
        let pf = facts(&src);
        assert!(pf.body_reach.complete, "{helper}: solve completes");
        assert!(
            !pf.body_reach.inactive(&ident(id_of(&src, "mark"))),
            "{helper}: the limit's valueOf runs"
        );
    }
}

/// ECMA-262 27.2.4.1.2 / 27.2.4.5.1: an item's rejection rejects the
/// `Promise.all` / `Promise.race` capability, so a program constructor's
/// reject callback receives the item's reason.
#[test]
fn promise_combinator_item_rejection_reaches_the_capability_reject() {
    for name in ["all", "race"] {
        let src = format!(
            "function mark() {{ return 0; }}\n\
class C {{\n\
  constructor(ex: any) {{ ex(() => {{}}, (e: any) => e.run()); }}\n\
  static resolve(v: any) {{ return Promise.resolve(v); }}\n\
}}\n\
Promise.{name}.call(C, [Promise.reject({{ run() {{ mark(); }} }})]);\n\
console.log(\"ok\");\n"
        );
        let pf = facts(&src);
        assert!(pf.body_reach.complete, "{name}: solve completes");
        assert!(
            !pf.body_reach.inactive(&ident(id_of(&src, "mark"))),
            "{name}: the item's reason reaches the reject callback"
        );
    }
}

/// ECMA-262 27.2.4.1 step 4 IfAbruptRejectPromise: what GetIterator throws
/// rejects the capability, so a program constructor's reject callback
/// receives the thrown value.
#[test]
fn promise_combinator_iterator_throw_reaches_the_capability_reject() {
    for name in ["all", "allSettled", "race", "any"] {
        let src = format!(
            "function mark() {{ return 0; }}\n\
class C {{\n\
  constructor(ex: any) {{ ex(() => {{}}, (e: any) => e.run()); }}\n\
  static resolve(v: any) {{ return Promise.resolve(v); }}\n\
}}\n\
const bad: any = {{ [Symbol.iterator]() {{ throw {{ run() {{ mark(); }} }}; }} }};\n\
Promise.{name}.call(C, bad);\n\
console.log(\"ok\");\n"
        );
        let pf = facts(&src);
        assert!(pf.body_reach.complete, "{name}: solve completes");
        assert!(
            !pf.body_reach.inactive(&ident(id_of(&src, "mark"))),
            "{name}: the thrown value reaches the reject callback"
        );
    }
}

/// ECMA-262 27.2.4.7.1 PromiseResolve(C, x): with a constructor `this` other
/// than `%Promise%` the result is the capability's promise, the object
/// `new C(executor)` made, so a method of C called on it runs.
#[test]
fn promise_resolve_with_a_program_constructor_returns_its_instance() {
    let src = "function mark() { return 0; }\n\
class C {\n\
  constructor(ex: any) { ex(() => {}, () => {}); }\n\
  m() { mark(); }\n\
}\n\
const r: any = Promise.resolve.call(C, 1);\n\
r.m();\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "mark"))),
        "C.prototype.m runs on the result"
    );
}

/// ECMA-262 27.2.4.7.1: a Promise subclass whose constructor runs no program
/// code still makes the capability's promise, an instance of the subclass,
/// so a method of the subclass called on the static's result runs.
#[test]
fn promise_static_with_a_fieldless_subclass_returns_its_instance() {
    for call in [
        "Promise.resolve.call(C, 1)",
        "Promise.reject.call(C, 1)",
        "C.resolve(1)",
        "C.all([])",
    ] {
        let src = format!(
            "function mark() {{ return 0; }}\n\
class C extends Promise<any> {{\n\
  m() {{ mark(); }}\n\
}}\n\
const r: any = {call};\n\
r.m();\n"
        );
        let pf = facts(&src);
        assert!(pf.body_reach.complete, "{call}: solve completes");
        assert!(
            !pf.body_reach.inactive(&ident(id_of(&src, "mark"))),
            "{call}: C.prototype.m runs on the result"
        );
    }
}

/// `%IteratorPrototype%[@@dispose]` does GetMethod(O, "return") and calls it,
/// so a program `return` on an `Object.create(%IteratorPrototype%)` runs (#15070).
#[test]
fn iterator_prototype_dispose_reaches_the_receiver_return() {
    let src = "function mark() { return 0; }\n\
const IP = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));\n\
const it: any = Object.create(IP);\n\
it.return = function () { mark(); return { done: true }; };\n\
it[Symbol.dispose]();\n\
console.log(\"ok\");\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "mark"))),
        "return runs\n{}",
        pf.dump_text()
    );
}

/// `Reflect.construct(Foo, [], Base)` makes `new.target` inside `Foo` be
/// `Base`, so `new.target?.()` runs `Base`'s body (#15073).
#[test]
fn reflect_construct_new_target_optional_call_reaches_the_new_target() {
    let src = "function mark() { return 0; }\n\
function Base(this: any) { mark(); }\n\
function Foo(this: any) { new.target?.(); }\n\
Reflect.construct(Foo as any, [], Base as any);\n\
console.log(\"ok\");\n";
    let pf = facts(src);
    assert!(pf.body_reach.complete);
    assert!(
        !pf.body_reach.inactive(&ident(id_of(src, "mark"))),
        "Base runs\n{}",
        pf.dump_text()
    );
}

/// `P.resolve(3)` constructs a `P`. Its class has no instance field, so the
/// construction runs no initializer body and the walk skips it: that is no
/// claim that the body never runs.
#[test]
fn an_empty_field_initializer_is_not_called_inactive() {
    let id = |c: &str| ("t.ts".to_string(), u32::MAX, format!("t.ts:{c}::<fields>"));
    let pf = facts(
        "class P extends Promise<any> { z() { return 1; } } const p: any = (P as any).resolve(3); console.log(p.z());\n\
         class D { x: any = 1; } function dead() { return new D(); }\n",
    );
    assert!(pf.body_reach.complete);
    assert!(!pf.body_reach.inactive(&id("P")));
    assert!(pf.body_reach.inactive(&id("D")), "{:?}", pf.body_reach.seen);
}
