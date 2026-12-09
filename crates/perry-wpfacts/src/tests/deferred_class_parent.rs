//! A class whose heritage is evaluated at its definition
//! (`RegisterClassParentDynamic`) inside a body that does not run in the
//! compile's activation (an unloaded CommonJS factory: nodemailer
//! lib/base64 `class Encoder extends Transform` with
//! `const Transform = require('stream').Transform`, skelpo) is defined
//! only when that body runs. Its parent value is what that definition
//! evaluates, fed when the body activates; a body that never runs defines
//! no class, so the parent is no unknown value.
use super::*;

fn tops_given_activation(src: &str) -> (Vec<String>, ProgramFacts) {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let list = [("t.ts".to_string(), &hir)];
    let act = crate::activation(&list, &cfg);
    crate::topstop::capture_on();
    let pf = crate::compute_with(&list, &cfg, Some(act));
    (crate::topstop::take_captured(), pf)
}

const FACTORY: &str = "class Base { b = 1; }\n\
     const holder: any = { Base };\n\
     function factory() {\n\
         const Parent = holder.Base;\n\
         class Encoder extends Parent { run() { return this.b; } }\n\
         return { Encoder };\n\
     }\n";

#[test]
fn a_class_defined_in_a_body_that_never_runs_has_no_unknown_parent() {
    let (tops, pf) = tops_given_activation(&format!("{FACTORY}console.log(typeof factory);\n"));
    assert!(tops.is_empty(), "{}\n{}", tops.join("\n"), pf.dump_text());
}

#[test]
fn a_class_defined_in_a_running_body_takes_the_evaluated_parent() {
    let (tops, pf) = tops_given_activation(&format!(
        "{FACTORY}const e: any = new (factory().Encoder)();\nconsole.log(e.run());\n"
    ));
    assert!(tops.is_empty(), "{}\n{}", tops.join("\n"), pf.dump_text());
    let b = pf.sites.iter().filter(|s| s.key == "b").collect::<Vec<_>>();
    assert!(!b.is_empty(), "{}", pf.dump_text());
    assert!(
        b.iter().all(|s| s.verdict == Verdict::T0Mono),
        "{:?}\n{}",
        b.iter().map(|s| s.verdict.clone()).collect::<Vec<_>>(),
        pf.dump_text()
    );
}
