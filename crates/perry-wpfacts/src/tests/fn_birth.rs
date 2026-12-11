//! Rule R-FN-BIRTH: every evaluation of a function expression or declaration
//! makes a new function object with its own properties and its own
//! `.prototype` (ECMA-262 15.2.4 InstantiateOrdinaryFunctionObject, 15.2.5
//! InstantiateOrdinaryFunctionExpression -> 10.2.3 OrdinaryFunctionCreate,
//! 10.2.5 MakeConstructor). So a nested function value is born per run of
//! its enclosing body, with or without captures: `F.prototype = P` or a
//! static written in one run is not seen through another run's `F`. The
//! code stays one: every run's object calls the same body.
//!
//! `PERRY_FACTS_FNBIRTH=0` (`fnbirth_off`) turns the rule off: a nested
//! function without outer terms is one token for every run again, and the
//! precision tests go red.

use super::*;

const CLASSES: &str = "class A { aa = 1; } class B { bb = 1; } class S { ss = 1; }\n";

const UNKNOWN: &str = "const unknown: any = new Function(process.argv[2])();\n";

fn sites<'a>(pf: &'a ProgramFacts, key: &str) -> Vec<&'a crate::SiteFacts> {
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!v.is_empty(), "site {key} in\n{}", pf.dump_text());
    v
}

/// Every read of `key` sees one program object (the `undefined` of a
/// maybe-absent static aside) and no ⊤.
fn exact(pf: &ProgramFacts, key: &str) {
    for s in sites(pf, key) {
        let objs = s
            .receivers
            .iter()
            .filter(|r| r.starts_with("t.ts:"))
            .count();
        assert!(
            !s.top && objs == 1,
            "{key}: {:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// Every read of `key` sees `class` among its receivers (or ⊤).
fn sees(pf: &ProgramFacts, key: &str, class: &str) {
    for s in sites(pf, key) {
        let hit = s
            .receivers
            .iter()
            .any(|r| r.ends_with(&format!(":{class}")));
        assert!(
            s.top || hit,
            "{key}: {:?} lacks {class}\n{}",
            s.receivers,
            pf.dump_text()
        );
    }
}

/// Whether the template holding field `key` escapes.
fn escapes(pf: &ProgramFacts, key: &str) -> bool {
    pf.templates
        .iter()
        .find(|t| t.fields.iter().any(|f| f.key == key))
        .unwrap_or_else(|| panic!("no template with field {key}\n{}", pf.dump_text()))
        .escape
        .is_some()
}

/// The solved model of `src` (an ES module), with the switch the build reads.
fn solved(src: &str) -> crate::model::Model {
    let src = &format!("export {{}};\n{src}");
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 5_000_000;
    g.m.fnbirth_off = std::env::var("PERRY_FACTS_FNBIRTH").is_ok_and(|v| v == "0");
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// The function objects of code `name`: its `Func(g, ctx)` tokens other
/// than the template token.
fn fn_objects(m: &crate::model::Model, name: &str) -> Vec<u32> {
    use crate::model::TokKind;
    let names: Vec<&String> = m.funcs.iter().map(|f| &f.name).collect();
    let g = m
        .funcs
        .iter()
        .position(|fi| fi.name.contains(&format!(":{name}#")))
        .unwrap_or_else(|| panic!("no function {name}: {names:?}"));
    let tmpl = m.funcs[g].token;
    (0..m.toks.len() as u32)
        .filter(|&t| {
            t != tmpl && matches!(m.toks[t as usize], TokKind::Func(h, _) if h as usize == g)
        })
        .collect()
}

/// Effect 4.0.2 internal/core.js `makePrimitive` / `makeExit` (core.js:267-320):
/// the constructor captures nothing and gets its run's `Proto`; withFiber's
/// `evaluate` is not a Success exit's.
const CORE: &str = r#"
const evaluate = "~e/evaluate"; const args = "~e/args";
function dflt(_f: any): any { return 0; }
const makePrimitiveProto = (options: any) => ({ [evaluate]: options[evaluate] ?? dflt });
const makePrimitive = (options: any) => {
  const Proto = makePrimitiveProto(options);
  const PrimitiveImpl: any = function (this: any, value: any) { this[args] = value; };
  PrimitiveImpl.prototype = Proto;
  return function (value: any) { return new PrimitiveImpl(value); };
};
const makeExit = (options: any) => {
  const Proto = { _tag: options.op, ...makePrimitiveProto(options) };
  const ExitPrimitive: any = function (this: any, value: any) { this[args] = value; };
  ExitPrimitive.prototype = Proto;
  return function (value: any) { return new ExitPrimitive(value); };
};
"#;

/// b08 as Effect writes it (computed string keys): the `Proto` literal with
/// a computed member is not born per run (a separate rule), so withFiber's
/// `evaluate` still reaches it; sound: the Success exit's own value is seen.
#[test]
fn a_success_exit_evaluates_with_its_own_proto() {
    let pf = facts(&format!(
        "{CLASSES}{CORE}
const withFiber = makeExit({{ op: \"WithFiber\", [evaluate](this: any, fiber: any) {{ this[args](fiber); return new B(); }} }});
const exitSucceed = makeExit({{ op: \"Success\", [evaluate](this: any, _fiber: any) {{ return this[args]; }} }});
const a: any = exitSucceed(new A());
const b: any = withFiber((f: any) => exitSucceed(f));
const r: any = a[evaluate](1);
console.log(r.aa, b[evaluate](2).bb);"
    ));
    sees(&pf, "aa", "A");
}

/// b08 itself: withFiber by makePrimitive, Success by makeExit.
#[test]
fn makeprimitive_and_makeexit_keep_their_protos() {
    let pf = facts(&format!(
        "{CLASSES}{CORE}
const withFiber = makePrimitive({{ op: \"WithFiber\", [evaluate](this: any, fiber: any) {{ this[args](fiber); return new B(); }} }});
const sync = makePrimitive({{ op: \"Sync\", [evaluate](this: any, _fiber: any) {{ return new S(); }} }});
const exitSucceed = makeExit({{ op: \"Success\", [evaluate](this: any, _fiber: any) {{ return this[args]; }} }});
const exitFail = makeExit({{ op: \"Failure\", [evaluate](this: any, _fiber: any) {{ return new S(); }} }});
const a: any = exitSucceed(new A());
const b: any = withFiber((f: any) => exitSucceed(f));
const r: any = a[evaluate](1);
console.log(r.aa, b[evaluate](2).bb, sync(0), exitFail(0));"
    ));
    sees(&pf, "aa", "A");
}

/// Effect Context.js `Service` (b07, with named parameters: reading the
/// call's values through `arguments` is rule R-ARGS-SITE's, see below): a
/// `KeyClass` per run, its statics set by the run's `init`; two References
/// keep their own `defaultValue`.
#[test]
fn two_references_keep_their_default_values() {
    let pf = facts(&format!(
        "{CLASSES}
const P: any = {{ pipe() {{ return this; }} }};
const Service: any = function (key0?: string, options0?: any) {{
  function KeyClass() {{}}
  const self: any = KeyClass;
  Object.setPrototypeOf(self, P);
  const init = (key: string, options?: any) => {{
    self.key = key;
    if (options?.defaultValue) self.defaultValue = options.defaultValue;
    return self;
  }};
  return key0 !== undefined ? init(key0, options0) : init;
}};
const RefA = Service(\"a\", {{ defaultValue: () => new A() }});
const RefB = Service(\"b\", {{ defaultValue: () => new B() }});
console.log(RefA.defaultValue().aa, RefB.defaultValue().bb);"
    ));
    exact(&pf, "aa");
    exact(&pf, "bb");
}

/// b07a: b07 without `Object.setPrototypeOf`.
#[test]
fn two_references_keep_their_default_values_without_set_prototype_of() {
    let pf = facts(&format!(
        "{CLASSES}
const Service: any = function (key0?: string, options0?: any) {{
  function KeyClass() {{}}
  const self: any = KeyClass;
  const init = (key: string, options?: any) => {{
    self.key = key;
    if (options?.defaultValue) self.defaultValue = options.defaultValue;
    return self;
  }};
  return key0 !== undefined ? init(key0, options0) : init;
}};
const RefA = Service(\"a\", {{ defaultValue: () => new A() }});
const RefB = Service(\"b\", {{ defaultValue: () => new B() }});
console.log(RefA.defaultValue().aa, RefB.defaultValue().bb);"
    ));
    exact(&pf, "aa");
    exact(&pf, "bb");
}

/// `F.prototype = p` in one run: `new F()` of that run gets that run's `p`.
#[test]
fn new_of_a_run_gets_that_runs_prototype() {
    let pf = facts(&format!(
        "{CLASSES}
const mk = (p: any) => {{ const F: any = function (this: any) {{}}; F.prototype = p; return new F(); }};
const x: any = mk({{ m() {{ return new A(); }} }});
const y: any = mk({{ m() {{ return new B(); }} }});
console.log(x.m().aa, y.m().bb);"
    ));
    exact(&pf, "aa");
    exact(&pf, "bb");
    sees(&pf, "aa", "A");
    sees(&pf, "bb", "B");
}

/// A static written on one run's function is not read through another's.
#[test]
fn a_static_of_one_run_is_its_own() {
    let pf = facts(&format!(
        "{CLASSES}
const mk = (v: any) => {{ const F: any = function () {{}}; F.v = v; return F; }};
const f1: any = mk(new A()); const f2: any = mk(new B());
console.log(f1.v.aa, f2.v.bb);"
    ));
    exact(&pf, "aa");
    exact(&pf, "bb");
}

/// Two runs make two function objects (`f1 !== f2`), of one code: with
/// captures (as before) and without.
#[test]
fn two_runs_make_two_function_objects_of_one_code() {
    let m = solved(
        "class A { aa = 1; } class B { bb = 1; }
         const mk = (x: any) => { const F = function () { return x; }; return F; };
         const mk2 = (x: any) => { const G = function () { return 1; }; return G; };
         const f1 = mk(new A()); const f2 = mk(new B());
         const g1 = mk2(new A()); const g2 = mk2(new B());
         console.log(f1 === f2, f1(), f2(), g1 === g2, g1(), g2());",
    );
    let f = fn_objects(&m, "F");
    assert!(f.len() >= 2, "captures: a function object per run: {f:?}");
    let g = fn_objects(&m, "G");
    assert!(
        g.len() >= 2,
        "no captures: a function object per run: {g:?}"
    );
}

/// A function that escapes from one run carries that run's statics out;
/// soundness: what was stored on it escapes.
#[test]
fn a_function_escaping_from_one_run_escapes_its_statics() {
    let pf = facts(&format!(
        "{UNKNOWN}{CLASSES}
const mk = (v: any) => {{ const F: any = function () {{}}; F.v = v; return F; }};
const f1: any = mk(new A()); const f2: any = mk(new S());
unknown(f2);
console.log(f1.v.aa);"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// An instance of one run's function that escapes carries that run's
/// function out (`inst.constructor`, 10.2.5): its statics escape.
#[test]
fn an_escaping_instance_escapes_its_runs_function() {
    let pf = facts(&format!(
        "{UNKNOWN}{CLASSES}
const mk = (v: any) => {{ const F: any = function (this: any) {{}}; F.s = v; return new F(); }};
const x: any = mk(new A()); const y: any = mk(new S());
unknown(y);
console.log(x);"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// The callee of a call through per-run function objects is still one
/// direct call target (one code, many objects).
#[test]
fn a_call_of_per_run_functions_has_one_target() {
    let pf = facts(&format!(
        "{CLASSES}
const mk = (v: any) => {{ const F: any = function (): any {{ return new A(); }}; F.v = v; return F; }};
const o: any = {{ m: mk(1) }};
o.m = mk(2);
console.log(o.m().aa);"
    ));
    let site = pf
        .sites
        .iter()
        .find(|s| s.key == "m" && s.is_call)
        .unwrap_or_else(|| panic!("call site\n{}", pf.dump_text()));
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
    exact(&pf, "aa");
}

/// Not this rule: Effect's own `Service` reads its call's values through
/// `arguments` without named parameters; the module-level calls share one
/// `arguments` object (R-ARGS-RUN's run token), so the two References
/// still merge their options there (rule R-ARGS-SITE, a separate lane).
/// Sound: each read sees its own class.
#[test]
fn service_through_arguments_stays_sound() {
    let pf = facts(&format!(
        "{CLASSES}
const Service: any = function () {{
  function KeyClass() {{}}
  const self: any = KeyClass;
  const init = (key: string, options?: any) => {{
    self.key = key;
    if (options?.defaultValue) self.defaultValue = options.defaultValue;
    return self;
  }};
  return arguments.length > 0 ? init(arguments[0], arguments[1]) : init;
}};
const RefA = Service(\"a\", {{ defaultValue: () => new A() }});
const RefB = Service(\"b\", {{ defaultValue: () => new B() }});
console.log(RefA.defaultValue().aa, RefB.defaultValue().bb);"
    ));
    sees(&pf, "aa", "A");
    sees(&pf, "bb", "B");
}

/// b07c: `Service` a function DECLARATION called at module level.
#[test]
fn a_declared_maker_called_at_module_level() {
    let pf = facts(&format!(
        "{CLASSES}
function Service(key: string, options?: any) {{
  function KeyClass() {{}}
  const self: any = KeyClass;
  self.key = key;
  if (options?.defaultValue) self.defaultValue = options.defaultValue;
  return self;
}}
const RefA = Service(\"a\", {{ defaultValue: () => new A() }});
const RefB = Service(\"b\", {{ defaultValue: () => new B() }});
console.log(RefA.defaultValue().aa, RefB.defaultValue().bb);"
    ));
    exact(&pf, "aa");
    exact(&pf, "bb");
}

/// b07o: the same `Service` as a function expression.
#[test]
fn an_expression_maker_called_at_module_level() {
    let pf = facts(&format!(
        "{CLASSES}
const Service = function (key: string, options?: any) {{
  function KeyClass() {{}}
  const self: any = KeyClass;
  self.key = key;
  if (options?.defaultValue) self.defaultValue = options.defaultValue;
  return self;
}};
const RefA = Service(\"a\", {{ defaultValue: () => new A() }});
const RefB = Service(\"b\", {{ defaultValue: () => new B() }});
console.log(RefA.defaultValue().aa, RefB.defaultValue().bb);"
    ));
    exact(&pf, "aa");
    exact(&pf, "bb");
}

/// b08 without the nested `makePrimitiveProto` call: `Proto` is the run's
/// own literal.
#[test]
fn a_success_exit_with_a_literal_proto() {
    let pf = facts(&format!(
        "{CLASSES}
const evaluate = \"~e/evaluate\"; const args = \"~e/args\";
const makeExit = (options: any) => {{
  const Proto = {{ _tag: options.op, [evaluate]: options[evaluate] }};
  const ExitPrimitive: any = function (this: any, value: any) {{ this[args] = value; }};
  ExitPrimitive.prototype = Proto;
  return function (value: any) {{ return new ExitPrimitive(value); }};
}};
const withFiber = makeExit({{ op: \"WithFiber\", [evaluate](this: any, fiber: any) {{ this[args](fiber); return new B(); }} }});
const exitSucceed = makeExit({{ op: \"Success\", [evaluate](this: any, _fiber: any) {{ return this[args]; }} }});
const a: any = exitSucceed(new A());
const b: any = withFiber((f: any) => exitSucceed(f));
const r: any = a[evaluate](1);
console.log(r.aa, b[evaluate](2).bb);"
    ));
    sees(&pf, "aa", "A");
}

/// b08 with named keys: the Success exit's `ev` is its own. Red with the
/// switch off (makeExit's runs share one `ExitPrimitive` and its
/// `prototype`).
#[test]
fn a_success_exit_with_a_named_proto_key() {
    let pf = facts(&format!(
        "{CLASSES}
const makeExit = (options: any) => {{
  const Proto = {{ _tag: options.op, ev: options.ev }};
  const ExitPrimitive: any = function (this: any, value: any) {{ this.v = value; }};
  ExitPrimitive.prototype = Proto;
  return function (value: any) {{ return new ExitPrimitive(value); }};
}};
const withFiber = makeExit({{ op: \"WithFiber\", ev(this: any) {{ return new B(); }} }});
const exitSucceed = makeExit({{ op: \"Success\", ev(this: any) {{ return this.v; }} }});
const a: any = exitSucceed(new A());
const b: any = withFiber(0);
const r: any = a.ev();
console.log(r.aa, b.ev().bb);"
    ));
    exact(&pf, "aa");
}

/// c22 three.js `WebGLTextures`: `verifyColorSpace` captures nothing of its
/// maker's frame, so under R-FN-BIRTH it is a value of the maker's run and
/// its siblings read it as an outer term. Their calls of it are still plain
/// calls at two program sites: each runs its own run of `verify`
/// (NESTED-SITE-RUN), not one run every caller shares (FNLOST1: the shared
/// run gave `setTextureCube`'s images the 2D uploads' images and lost 9
/// proven reads in three.module.js).
#[test]
fn sibling_calls_of_a_capture_free_function_keep_their_own_runs() {
    let m = solved(
        "class A { aa = 1; } class B { bb = 1; }
function warn(...m: any[]) { console.log(...m); }
function Textures(this: any) {
  const big = { n: 0 };
  function verify(texture: any, image: any) {
    if (texture.isCompressed === true) return image;
    if (texture.colorSpace !== 1) warn(\"color\");
    return image;
  }
  function upload(t: any) { big.n++; return verify(t, t.image).aa; }
  function uploadCube(t: any) { big.n++; return verify(t, t.image[0]).bb; }
  this.upload = upload;
  this.uploadCube = uploadCube;
}
const tx: any = new (Textures as any)();
console.log(tx.upload({ image: new A(), colorSpace: 1 }), tx.uploadCube({ image: [new B()], colorSpace: 2 }));",
    );
    let g = m
        .funcs
        .iter()
        .position(|fi| fi.name.contains(":verify#"))
        .expect("verify");
    let runs = m.sum.insts.iter().filter(|it| it.f as usize == g).count();
    assert!(runs >= 2, "verify runs {runs}: one per call site");
}
