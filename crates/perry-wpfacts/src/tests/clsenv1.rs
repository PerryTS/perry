//! CLSENV1: the evaluation a member of a guarded class-environment class runs
//! in (`Expr::ClassEnvCurrent`, hoisted into `__perry_class_env_evaluation`
//! for a `new <Self>()` inside the class's own member) is the class value of
//! that evaluation, or `undefined` (perry-runtime class_env.rs
//! `js_class_env_current`). No ⊤ (the nextjs first ⊤ after CREQ1:
//! `@opentelemetry/api` `BaseContext::constructor`, whose arrow members build
//! `new BaseContext(...)`).

use super::*;

/// Every STOP block of a facts-only solve of `src`.
fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// The `@opentelemetry/api` shape: a class declared inside a module factory,
/// its constructor's arrow members construct the class again.
const BASE_CONTEXT: &str = "const mods: any = {\n\
  23: (e: any, t: any) => {\n\
    class BaseContext {\n\
      constructor(e?: any) {\n\
        const t: any = this;\n\
        t._currentContext = e ? new Map(e) : new Map();\n\
        t.getValue = (e: any) => t._currentContext.get(e);\n\
        t.setValue = (e: any, r: any) => { const n = new BaseContext(t._currentContext); n._currentContext.set(e, r); return n; };\n\
      }\n\
    }\n\
    t.ROOT_CONTEXT = new BaseContext();\n\
  },\n\
};\n\
const ex: any = {};\n\
mods[23]({}, ex);\n\
const c: any = ex.ROOT_CONTEXT.setValue(Symbol.for(\"k\"), 1);\n\
console.log(c.getValue(Symbol.for(\"k\")));\n";

/// A capturing class evaluated twice, a method constructing its own class.
const TWO_EVALUATIONS: &str = "function make(tag: string): any {\n\
  class Box {\n\
    v: string;\n\
    constructor() { this.v = tag; }\n\
    again(): any { const n = new Box(); return n.v; }\n\
  }\n\
  return Box;\n\
}\n\
const A: any = make(\"a\");\n\
const B: any = make(\"b\");\n\
console.log(new A().again(), new B().again());\n";

#[test]
fn clsenv1_base_context_self_construction_no_top() {
    let b = stop_blocks(BASE_CONTEXT);
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
}

#[test]
fn clsenv1_two_evaluations_self_construction_no_top() {
    let b = stop_blocks(TWO_EVALUATIONS);
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
}

/// The construction's instance is the class's own: its field read is no ⊤
/// read and holds the captured string.
#[test]
fn clsenv1_self_constructed_instance_is_the_class() {
    let pf = facts(TWO_EVALUATIONS);
    for s in pf.sites.iter().filter(|s| s.key == "v") {
        assert!(!s.top, "{s:?}\n{}", pf.dump_text());
    }
}
