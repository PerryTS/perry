//! Rule R-VALUE-PARENT-KEYS (`gen/heritage.rs`): a class whose heritage
//! reads a local is linked, before the solve, to the class every write of
//! that local stores (or `undefined`, with which the class definition
//! throws, ECMA-262 15.7.14). Any other write leaves the parent a value.

use super::*;

const P: &str = "class _P { p: any; constructor() { this.p = 1; } who() { return 'p'; } }";
const Q: &str = "class _Q { constructor() { (this as any).q = 2; } who() { return 'q'; } }";

fn solved(binding: &str, sabotage: Option<&str>) -> ProgramFacts {
    let src = format!(
        "{binding}\n\
         class Nd extends (Ev as any) {{ isNode: any; \
         constructor() {{ super(); this.isNode = true; }} }}\n\
         const n: any = new Nd(); console.log(n.isNode, n.who());\n"
    );
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    pf
}

/// The field stored after `super()` is never absent: the parent's keys are
/// known at the birth of the child.
fn never_absent(pf: &ProgramFacts) -> bool {
    field(tmpl(pf, "Nd"), "isNode").kind.desc() == "true"
}

#[test]
fn a_local_that_holds_one_class_is_the_parent() {
    for binding in [
        format!("var Ev = {P};"),
        format!("const Ev = {P};"),
        format!("let Ev: any; Ev = {P};"),
        format!("var Ev: any = undefined; Ev = {P};"),
        format!("const A = {P}; const Ev = A;"),
        format!("let A: any, Ev: any; A = Ev = {P};"),
    ] {
        let pf = solved(&binding, None);
        assert!(never_absent(&pf), "{binding}\n{}", pf.dump_text());
        let hard = tmpl(&pf, "Nd").hard.as_deref().unwrap_or("");
        assert!(
            !hard.contains("is not its linked parent"),
            "{binding}: {hard}"
        );
    }
}

#[test]
fn a_local_with_any_other_write_is_no_known_parent() {
    let one = "process.argv.length > 1";
    for binding in [
        format!("let Ev: any = {P}; Ev = {Q};"),
        format!("let Ev: any = {P}; if ({one}) Ev = {Q};"),
        format!("let Ev: any = {one} ? {P} : {Q};"),
        format!("let Ev: any = {P}; const set = (v: any) => {{ Ev = v; }}; set({Q});"),
        format!("let Ev: any = {P}; [Ev] = [{Q}];"),
        format!("let Ev: any = {P}; for (Ev of [{Q}]) {{}}"),
        format!("let Ev: any = {P}; const B = {Q}; let C: any = B; Ev = C;"),
    ] {
        let pf = solved(&binding, None);
        assert!(!never_absent(&pf), "{binding}\n{}", pf.dump_text());
    }
}

#[test]
fn a_parameter_is_no_known_parent() {
    let src = format!(
        "function mix(Ev: any) {{ return class Nd extends Ev {{ isNode: any; \
         constructor() {{ super(); this.isNode = true; }} }}; }}\n\
         const n: any = new (mix({P}) as any)(); const m: any = new (mix({Q}) as any)();\n\
         console.log(n.isNode, m.isNode);\n"
    );
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    let nd = pf
        .templates
        .iter()
        .find(|t| t.fields.iter().any(|f| f.key == "isNode"))
        .expect("the mixin's class");
    assert!(nd.ancestors.is_empty(), "{}", pf.dump_text());
}

#[test]
fn a_local_that_holds_two_classes_sabotage() {
    // The control: the first class counts as the only one.
    let binding = format!("let Ev: any = {P}; Ev = {Q};");
    let pf = solved(&binding, Some("valueparenttwo"));
    assert!(never_absent(&pf), "{}", pf.dump_text());
}
