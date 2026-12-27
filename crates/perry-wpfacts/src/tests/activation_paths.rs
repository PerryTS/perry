//! DECISIONS 225: each activation path is the only reason some body runs.
//! A program whose marker function `hit` runs only through the body under
//! test: `hit` is active, and with the paths that carry that body left out
//! (`PERRY_FACTS_SABOTAGE=activation:<path>[+<path>..]`) it is not, so a
//! claim that dropped those paths would exclude a body Node runs. Two paths
//! carry one transfer where the solver activates twice: a plain call into a
//! summarized callee (`call` and its `this` binding), a getter under a
//! constant computed key (`computed` at registration, `accessor` at the
//! read, and `call` and `this` where the read is the getter's ordinary call
//! on its receiver, rule R-ACC-RECV). Leaving out either alone keeps the
//! body active (a control).
//! A private method called from the constructor of a class a mixin extends
//! is the first kind: its call selects the declaring member (CXCHK0 found
//!  excluded while Node ran it, before private calls were followed).
//! An iterator's `return` runs through the consumer's IteratorClose, a
//! protocol call on the value GetIterator produced: what
//! `v[Symbol.iterator]()` returned, not only `v` (CXCHK0 gap witnesses
//! language/destructuring/untyped-array-destructuring and the iterator-close
//! family).
//! A `new` of a generic class without a constructor of its own names its
//! specialization (`S$num`), while the program constructs the class as
//! written when its heritage is live (codegen `super_constructor::new`), so
//! the written class's default constructor and field initializers run
//! (CXCHK0 witnesses language/class/class-extends-array, the Map/Promise
//! subclass family, language/class/sp-live-super-defaults).
//! A static accessor is found on the class object (and through it on a
//! subclass), where the program reads it (CXCHK0 gap witnesses
//! language/class/class-name-length-own, language/class/class-accessor-shape-facts and
//! the static-accessor family).
//! `instance`, `composed` and `for-in` fire only inside a transfer that
//! `call`, `accessor`, `this` or `for-in`'s caller already activates (an
//! instance is made by a call binding; a composed callee's calls are
//! re-solved as calls of the instance), so no program reaches a body
//! through them alone.

use super::*;

/// Whether `hit` can run in `src` with the activation paths `sab` left out.
fn hit_runs(src: &str, sab: Option<&str>) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        sabotage: sab.map(|s| format!("activation:{s}")),
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    let on = &pf.body_reach.bodies;
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    on.iter().any(|(_, i, _)| *i == id)
}

/// Each fixture, the path set that alone excludes it, and the single paths
/// (controls) that leave it active.
const FIXTURES: &[(&str, &str, &str, &[&str])] = &[
    (
        "summarized-callee",
        r#"
function hit() { return 1; }
function m(x: any): any { if (x > 100) return m(x - 1); hit(); return x; }
function outer(y: any) { return m(y); }
console.log(outer(1), outer("s"));
"#,
        "call+this",
        &["call", "this", "instance", "composed"],
    ),
    (
        "computed-getter",
        r#"
function hit() { return 1; }
const k = "dyn";
class C { get [k]() { return hit() + 6; } }
console.log((new C() as any).dyn);
"#,
        // Rule R-ACC-RECV: the read is the getter's ordinary call on its
        // receiver, so the call binding (`call` and its `this`) carries the
        // getter's body, and it also carries `hit()` inside that body. Of
        // all 64 subsets of {computed, accessor, call, this, escape, for-in},
        // exactly those holding both `call` and `this` exclude `hit`: no set
        // without `call` does. The set names every path that carries the
        // getter: registration (`computed`), the group (`accessor`) and the
        // read's call binding (`call`, `this`).
        "computed+accessor+call+this",
        &["computed", "accessor", "this", "call"],
    ),
    (
        "private-method-of-a-mixin-base",
        r#"
function hit() { return 1; }
class Client {
  opts: any;
  constructor(o: any) { this.opts = this.#init(o); }
  #init(o: any) { return { ...o, ok: hit() > 0 }; }
}
function attach(Base: any) { return class extends Base {}; }
const Sub = attach(Client);
console.log(new Sub({ a: 1 }).opts.ok);
console.log(new Client({}).opts.ok);
"#,
        "call+this",
        &["call", "this", "escape", "accessor"],
    ),
    (
        "iterator-close-of-a-returned-iterator-destructuring",
        r#"
function hit() { return 1; }
const src: any = { [Symbol.iterator]() { return { next() { return { done: false, value: 1 }; }, return() { hit(); return { done: true }; } }; } };
const [a] = src;
console.log(a);
"#,
        "call+this",
        &["escape", "accessor", "computed"],
    ),
    (
        "iterator-close-of-a-returned-iterator-for-of-break",
        r#"
function hit() { return 1; }
function mk(): any { return { next() { return { done: false, value: 1 }; }, return() { hit(); return { done: true }; } }; }
const src: any = { [Symbol.iterator]() { return mk(); } };
for (const v of src) { console.log(v); break; }
"#,
        "call+this",
        &["escape", "accessor", "computed"],
    ),
    (
        "static-getter-of-a-class",
        r#"
function hit() { return 1; }
class G { static get x() { return hit(); } }
console.log(G.x);
"#,
        // Rule R-ACC-RECV: the access is the accessor's ordinary call on
        // the class object, so the call binding (`call` and its `this`)
        // carries the accessor's body and `hit()` inside it. Of all 64
        // subsets of {computed, accessor, call, this, escape, for-in},
        // exactly those holding both `call` and `this` exclude `hit`.
        "accessor+call+this",
        &["call", "this", "escape", "computed"],
    ),
    (
        "inherited-static-setter",
        r#"
function hit() { return 1; }
class S { static set c(v: any) { hit(); } }
class T extends S {}
T.c = 1;
console.log("set");
"#,
        // Rule R-ACC-RECV: the access is the accessor's ordinary call on
        // the class object, so the call binding (`call` and its `this`)
        // carries the accessor's body and `hit()` inside it. Of all 64
        // subsets of {computed, accessor, call, this, escape, for-in},
        // exactly those holding both `call` and `this` exclude `hit`.
        "accessor+call+this",
        &["call", "this", "escape", "computed"],
    ),
];

/// A static accessor is an own property of the class object, not of its
/// prototype: an instance read under its name does not run it (Node prints
/// `undefined`).
#[test]
fn an_instance_read_does_not_run_a_static_getter() {
    let src = r#"
function hit() { return 1; }
class G { static get x() { return hit(); } }
console.log((new G() as any).x);
"#;
    assert!(!hit_runs(src, None), "hit active through an instance read");
}

/// ACT2 (owner 11-24, PROF C1): the active set comes from the precise
/// solve. `id` is summarized, so each call gets its own result: `b` holds
/// only `other`, and `hit`, which only the first call's result holds, is
/// never called. A context-insensitive pass joins both results and calls
/// `hit` through `b()`.
#[test]
fn a_call_the_precise_solve_rules_out_does_not_activate() {
    let src = r#"
function hit() { return 1; }
function other() { return 2; }
function id(f: () => number) { return f; }
const a = id(hit);
const b = id(other);
console.log(b(), typeof a);
"#;
    assert!(!hit_runs(src, None), "hit active through a merged context");
}

/// ACT2: a body reached only through a bound function's `this`/method pair
/// stays active.
#[test]
fn a_bound_method_pair_stays_active() {
    let src = r#"
function hit() { return 1; }
class C { m() { return hit(); } }
const c = new C();
const f = c.m.bind(c);
console.log(f());
"#;
    assert!(hit_runs(src, None), "hit inactive through a bound method");
}

/// ACT2: a dead closure that calls its live parent's captured function
/// does not activate it (the call is a rule on the parent's node).
#[test]
fn a_dead_closure_calling_a_captured_function_does_not_activate_it() {
    let src = r#"
function hit() { return 1; }
function live() {
  let g: () => number = () => 0;
  if (Math.random() > 2) g = hit;
  const dead = () => g();
  return typeof dead;
}
console.log(live());
"#;
    assert!(!hit_runs(src, None), "hit active through a dead closure");
}

#[test]
fn apply_reads_and_converts_length_before_passing_elements() {
    for target in ["function f(x: any) {}", "function f(...xs: any[]) {}"] {
        let src = format!(
            r#"
function hit() {{ return 1; }}
function unrelated() {{ return 2; }}
{target}
const list = {{
  get length() {{ return {{ valueOf() {{ return hit(); }} }}; }},
  get extra() {{ return unrelated(); }},
  0: 42
}};
f.apply(null, list as any);
"#
        );
        assert!(hit_runs(&src, None), "{src}");
        let control = src
            .replace("return hit();", "return 1;")
            .replace("return unrelated();", "return hit();");
        assert!(!hit_runs(&control, None), "{control}");
    }
}

#[test]
fn each_fixture_runs_its_body() {
    for (name, src, _, _) in FIXTURES {
        assert!(hit_runs(src, None), "{name}: hit inactive without sabotage");
    }
}

#[test]
fn leaving_out_the_carrying_paths_excludes_the_body() {
    for (name, src, set, _) in FIXTURES {
        // D2 (owner 11-24, PROF C1): the final solve is summarized, so a
        // transfer the fixture's paths carry is also carried by a summary's
        // instance and its composed calls: leaving out every carrying path
        // leaves those out too.
        let set = format!("{set}+instance+composed");
        assert!(
            !hit_runs(src, Some(&set)),
            "{name}: hit active with {set} left out"
        );
    }
}

#[test]
fn leaving_out_one_carrier_keeps_the_body() {
    for (name, src, _, controls) in FIXTURES {
        for p in *controls {
            assert!(
                hit_runs(src, Some(p)),
                "{name}: hit inactive with only {p} left out"
            );
        }
    }
}

/// The active bodies of `src` after the compiler's specialization pass, with
/// the activation paths `sab` left out.
fn active_bodies(src: &str, sab: Option<&str>) -> Vec<String> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_hir::monomorphize_module(&mut hir);
    let cfg = FactsConfig {
        sabotage: sab.map(|s| format!("activation:{s}")),
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    pf.body_reach
        .bodies
        .iter()
        .map(|(_, _, n)| n.clone())
        .collect()
}

fn runs(bodies: &[String], name: &str) -> bool {
    bodies
        .iter()
        .any(|b| b == name || b.ends_with(&format!(":{name}")))
}

/// Generic subclasses without a constructor of their own: the program
/// constructs the class as written (a native parent, and a user parent
/// whose constructor link a store replaced), so its field initializers run.
const WRITTEN_CLASS_NEW: &[(&str, &str)] = &[
    (
        "generic-array-subclass",
        r#"
class S<T> extends Array<T> { tag = 1; }
const s = new S<number>();
s.push(1);
console.log(s.length, (s as any).tag);
"#,
    ),
    (
        "generic-map-subclass",
        r#"
class S<K, V> extends Map<K, V> { hits = 0; }
const s = new S<string, number>();
s.set("a", 1);
console.log(s.size, s.hits);
"#,
    ),
    (
        "generic-subclass-of-a-replaced-parent",
        r#"
class Fixed { x: any; constructor(x: any) { this.x = x; } }
class Rest { n: any; constructor(...a: any[]) { this.n = a.length; } }
class S<T> extends Fixed { marker = 9; }
Object.setPrototypeOf(S, Rest);
const s: any = new S<number>(1, 2, 3);
console.log(s.marker, s.n);
"#,
    ),
];

#[test]
fn a_generic_subclass_runs_the_written_class_fields() {
    for (name, src) in WRITTEN_CLASS_NEW {
        let on = active_bodies(src, None);
        assert!(
            runs(&on, "S::<fields>"),
            "{name}: S::<fields> inactive: {on:?}"
        );
    }
}

/// The same class constructed without type arguments (no specialization):
/// the facts were right before and stay so.
#[test]
fn a_non_generic_new_runs_the_class_fields() {
    let src = r#"
class S<T> extends Array<T> { tag = 1; }
const s = new S();
console.log(s.length, (s as any).tag);
"#;
    assert!(runs(&active_bodies(src, None), "S::<fields>"));
}

/// Control: with a constructor of its own the specialization is constructed
/// as itself (codegen inlines `new S$num`), so the written class's field
/// initializers stay inactive.
#[test]
fn a_generic_class_with_its_own_constructor_runs_only_the_specialization() {
    let src = r#"
class B { b = 1; }
class S<T> extends B { tag = 1; constructor() { super(); } }
const s = new S<number>();
console.log(s.tag, s.b);
"#;
    let on = active_bodies(src, None);
    assert!(!runs(&on, "S::<fields>"), "S::<fields> active: {on:?}");
    assert!(
        on.iter()
            .any(|b| b.contains("S$") && b.ends_with("::<fields>")),
        "{on:?}"
    );
}

/// The written class's field initializers are carried by the construction
/// (`call` and its `this` binding): leaving those out excludes them.
#[test]
fn leaving_out_the_construction_excludes_the_written_class_fields() {
    for (name, src) in WRITTEN_CLASS_NEW {
        let on = active_bodies(src, Some("call+this"));
        assert!(
            !runs(&on, "S::<fields>"),
            "{name}: S::<fields> active with call+this left out"
        );
    }
}

#[test]
fn owned_async_module_body_is_active_only_when_its_module_runs() {
    let module = perry_parser::parse_typescript(
        "async function body() { await import('./target.ts'); }",
        "t.ts",
    )
    .expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let id = hir.functions[0].id;
    // Collection normally resolves the literal before activation. This unit
    // fixture starts at lowered HIR, so supply that existing execution edge.
    let perry_hir::Stmt::Expr(perry_hir::Expr::Await(value, _)) = &mut hir.functions[0].body[0]
    else {
        panic!("await expression");
    };
    let perry_hir::Expr::DynamicImport { paths, .. } = value.as_mut() else {
        panic!("dynamic import");
    };
    paths.push("./target.ts".into());
    let cfg = FactsConfig {
        roots: vec!["t.ts".into()],
        ..FactsConfig::default()
    };
    let inactive = crate::activation(&[("t.ts".into(), &hir)], &cfg);
    assert!(
        inactive
            .live_dynamic_imports()
            .expect("complete")
            .is_empty()
    );
    hir.async_init_function = Some(id);
    let active = crate::activation(&[("t.ts".into(), &hir)], &cfg);
    assert!(
        active
            .live_dynamic_imports()
            .expect("complete")
            .contains(&("t.ts".into(), "./target.ts".into()))
    );
}

/// ACT3 (D2): a class whose static block runs feeds its methods' `this`
/// at generation; methods nobody calls stay inert (their summaries' shared
/// `this` instance waits for their activation), so `hit` stays inactive.
#[test]
fn a_static_block_does_not_activate_uncalled_methods() {
    let src = r#"
function hit() { return 1; }
class C {
  static x = 1;
  static { C.x = 2; }
  static m() { return hit(); }
  n() { return hit(); }
}
const o = { k: 1, m() { return hit(); } };
console.log(C.x, o.k);
"#;
    assert!(
        !hit_runs(src, None),
        "hit active through an uncalled method"
    );
}

/// ACT3 (D2), the control: the static block calls the static method.
#[test]
fn a_static_block_calling_a_method_activates_it() {
    let src = r#"
function hit() { return 1; }
class C {
  static x = 1;
  static { C.x = this.m(); }
  static m() { return hit(); }
}
console.log(C.x);
"#;
    assert!(
        hit_runs(src, None),
        "hit inactive through a static block call"
    );
}

/// ACT3 (D2): an inert closure's edge out of its live parent's local
/// (a foreign holder) delivers nothing until the closure runs: the closure
/// stores the parent's function into a global only when called.
#[test]
fn a_dead_closure_storing_a_captured_function_does_not_activate_it() {
    let src = r#"
function hit() { return 1; }
const box: { f: () => number } = { f: () => 0 };
function live() {
  const g = hit;
  const dead = () => { box.f = g; };
  return typeof dead;
}
console.log(live(), box.f());
"#;
    assert!(
        !hit_runs(src, None),
        "hit active through a dead closure's store"
    );
}

/// ACT3 (D2), the control: the same closure called.
#[test]
fn a_live_closure_storing_a_captured_function_activates_it() {
    let src = r#"
function hit() { return 1; }
const box: { f: () => number } = { f: () => 0 };
function live() {
  const g = hit;
  const run = () => { box.f = g; };
  run();
  return 0;
}
console.log(live(), box.f());
"#;
    assert!(
        hit_runs(src, None),
        "hit inactive through a live closure's store"
    );
}

#[test]
fn a_specialized_creator_feeds_the_shared_executor_without_running_the_generic() {
    let src = r#"
function hit() { console.log("called"); }
function wrap<T>(p: Promise<T>): Promise<T> {
  return new Promise<T>(resolve => {
    p.then(value => { hit(); resolve(value); });
  });
}
wrap<boolean>(Promise.resolve(true));
"#;
    let module = perry_parser::parse_typescript(src, "t.ts").unwrap();
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").unwrap();
    perry_hir::monomorphize_module(&mut hir);
    let pf = crate::compute(&[("t.ts".into(), &hir)], &FactsConfig::default());
    assert!(pf.body_reach.complete);
    let active = |name: &str| {
        let f = hir.functions.iter().find(|f| f.name == name).expect(name);
        pf.body_reach.bodies.iter().any(|(_, id, _)| *id == f.id)
    };
    assert!(active("wrap$bool"));
    assert!(!active("wrap"));
    assert!(active("hit"));
}

/// The primitive kinds of each binding `name` a specialization declares, in
/// function order, and whether one of them is claimed a constant.
fn specialized(src: &str, name: &str, sabotage: Option<&str>) -> (Vec<u16>, bool) {
    let module = perry_parser::parse_typescript(src, "t.ts").unwrap();
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").unwrap();
    perry_hir::monomorphize_module(&mut hir);
    let mut ids = Vec::new();
    for f in hir.functions.iter().filter(|f| f.name.contains('$')) {
        perry_hir::tdz_check::for_each_stmt_deep(&f.body, &mut |s| match s {
            perry_hir::Stmt::Let { id, name: n, .. } if n == name => ids.push(*id),
            _ => {}
        });
    }
    assert!(!ids.is_empty(), "no specialization declares {name}");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".into(), &hir)], &cfg);
    let mb = pf.bindings_for("t.ts").unwrap();
    let kinds = ids.iter().map(|id| {
        let b = mb.locals.iter().find(|(i, _)| i == id).expect("facts");
        assert!(!b.1.top, "{name} is unknown");
        b.1.prims
    });
    let constant = mb.const_numbers.iter().any(|(id, _)| ids.contains(id));
    (kinds.collect(), constant)
}

/// ECMA-262 10.2.3 and 9.1.1.1.5: the closure's store is a store of the
/// binding of the frame that created it.
#[test]
fn a_store_in_a_shared_closure_body_reaches_the_specializations_binding() {
    use crate::model::prim::{NUM, STR};
    let src = r#"
function last<T>(xs: T[]): any { let v: any = 0; xs.forEach((x) => { v = x; }); return v; }
console.log(last<string>(["a"]));
"#;
    assert_eq!(specialized(src, "v", None), (vec![NUM | STR], false));
    let nested = r#"
function last<T>(xs: T[]): any {
  let v: any = 0;
  xs.forEach((x) => { xs.forEach((y) => { v = y; }); });
  return v;
}
console.log(last<string>(["a"]));
"#;
    assert_eq!(specialized(nested, "v", None), (vec![NUM | STR], false));
    let counter = r#"
function count<T>(xs: T[]): number { let n = 0; xs.forEach(() => { n++; }); return n; }
console.log(count<string>(["a", "b"]));
"#;
    assert_eq!(specialized(counter, "n", None), (vec![NUM], false));
    // Negative control: without the edge the initializer is all there is.
    let cut = Some("sharedcapture");
    assert_eq!(specialized(src, "v", cut), (vec![NUM], true));
    assert_eq!(specialized(counter, "n", cut), (vec![NUM], true));
}

/// A capture the body only reads stays one-way: the specializations share
/// the body, not their bindings.
#[test]
fn a_read_only_capture_keeps_each_specializations_values_apart() {
    use crate::model::prim::{NUM, STR};
    let src = r#"
function read<T>(x: T): any { const v: any = x; const get = () => v; get(); return v; }
console.log(read<number>(1), read<string>("a"));
"#;
    let (mut kinds, _) = specialized(src, "v", None);
    kinds.sort_unstable();
    let mut want = vec![NUM, STR];
    want.sort_unstable();
    assert_eq!(kinds, want);
}

/// The bindings the statements of `f` itself declare (closure bodies not
/// entered).
fn frame_declarations(f: &perry_hir::Function) -> Vec<u32> {
    let mut ids = Vec::new();
    perry_hir::tdz_check::for_each_stmt_shallow(&f.body, &mut |s| match s {
        perry_hir::Stmt::Let { id, .. } => ids.push(*id),
        perry_hir::Stmt::PreallocateBoxes(b) | perry_hir::Stmt::PreallocateTdzBoxes(b) => {
            ids.extend(b.iter().copied())
        }
        _ => {}
    });
    ids
}

/// ECMA-262 10.2.3 (OrdinaryFunctionCreate): a step body names the bindings
/// of the frame that created it. The generator lowering declares a local
/// that lives across a step in the frame and initializes it in the step
/// body; each specialization's frame has its own. Under one id the never
/// called template owned the binding of `f`, and the call `f(x)` after the
/// step had no callee.
#[test]
fn a_local_function_of_a_generic_step_function_runs() {
    let forms = [
        (
            "generator",
            "function* run<T>(xs: T[]): Generator<any> { const f = (x: T) => { hit(); }; for (const x of xs) { f(x); yield 1; } }
             console.log([...run<number>([1, 2])].length);",
        ),
        (
            "generator, the function calls itself",
            "function* run<T>(xs: T[]): Generator<any> { const f = (x: T, d: number = 1) => { if (d > 0) { f(x, d - 1); return; } hit(); }; for (const x of xs) { f(x); yield 1; } }
             console.log([...run<number>([1, 2])].length);",
        ),
        (
            "async function",
            "async function run<T>(xs: T[]): Promise<number> { const f = (x: T) => { hit(); }; for (const x of xs) { await null; f(x); } return xs.length; }
             run<number>([1, 2]).then((n) => console.log(n));",
        ),
        (
            "async generator",
            "async function* run<T>(xs: T[]): AsyncGenerator<any> { const f = (x: T) => { hit(); }; for (const x of xs) { await null; f(x); yield 1; } }
             (async () => { for await (const v of run<number>([1, 2])) console.log(v); })();",
        ),
    ];
    for (name, body) in forms {
        let src = format!("function hit() {{ console.log(\"called\"); }}\n{body}");
        let module = perry_parser::parse_typescript(&src, "t.ts").unwrap();
        let mut hir = perry_hir::lower_module(&module, "t", "t.ts").unwrap();
        perry_transform::transform_async_to_generator(&mut hir);
        perry_transform::transform_generators(&mut hir);
        perry_hir::monomorphize_module(&mut hir);
        let frames: Vec<_> = hir
            .functions
            .iter()
            .filter(|f| f.name == "run" || f.name.starts_with("run$"))
            .collect();
        assert_eq!(frames.len(), 2, "{name}: a template and a specialization");
        let (a, b) = (frame_declarations(frames[0]), frame_declarations(frames[1]));
        assert!(a.len() > 1, "{name}: the frame declares its step locals");
        for id in &a {
            assert!(!b.contains(id), "{name}: two frames declare local {id}");
        }
        let pf = crate::compute(&[("t.ts".into(), &hir)], &FactsConfig::default());
        assert!(pf.body_reach.complete, "{name}");
        let hit = hir.functions.iter().find(|f| f.name == "hit").unwrap();
        assert!(
            pf.body_reach.bodies.iter().any(|(_, id, _)| *id == hit.id),
            "{name}: the local function's body is held never to run"
        );
    }
}
