//! Constructor arguments flow across module bindings into the instance layout.

use super::*;
use perry_hir::Module;

fn hirs(mods: &[(&str, &str)]) -> Vec<(String, Module)> {
    mods.iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
            }
            (path, hir)
        })
        .collect()
}

/// The one constructor-function template (`new <module>:<name>…`) of
/// function `name`.
fn fninst<'a>(pf: &'a ProgramFacts, name: &str) -> &'a crate::TemplateFacts {
    let tag = format!(":{name}");
    let mut it = pf.templates.iter().filter(|t| {
        t.kind == "fninst" && t.display.starts_with("new ") && t.display.contains(&tag)
    });
    let t = it
        .next()
        .unwrap_or_else(|| panic!("new ..:{name} in\n{}", pf.dump_text()));
    assert!(
        it.next().is_none(),
        "one template of {name}:\n{}",
        pf.dump_text()
    );
    t
}

fn check_construction(h: &[(String, Module)], name: &str) {
    let pf = run(h);
    let t = fninst(&pf, name);
    let raw = t
        .fields
        .iter()
        .find(|f| f.key == "raw")
        .map(|f| f.kind.clone())
        .unwrap_or_else(|| panic!("{}.raw", t.display));
    assert!(
        !raw.top && raw.prims & crate::model::prim::NUM != 0,
        "whole program proves raw a number:\n{}",
        pf.dump_text()
    );
}

#[test]
fn a_value_written_into_a_module_binding_from_a_function_unit_is_constructed_by_another_unit_with_its_facts()
 {
    let a = r#"
        export var rec: any;
        function make() {
            function Reply(this: any, res: any) { this.raw = res; }
            rec = { exports: Reply };
        }
        make();
        make();
    "#;
    let main = r#"
        import { rec } from "./a";
        const R = rec.exports;
        const r = new R(2);
        console.log(r.raw);
    "#;
    check_construction(&hirs(&[("a", a), ("main", main)]), "Reply");
}

#[test]
fn the_commonjs_record_of_an_unflattened_factory_is_constructed_by_another_unit_with_its_facts() {
    // The wrapper's shape in a program that is not closed: the record binding
    // is written by the factory, which the run-once view does not flatten
    // (held beyond its record).
    let a = r#"
        export var __perry_cjs_record: any;
        function __perry_cjs_factory() {
            function Reply(this: any, res: any) { this.raw = res; }
            __perry_cjs_record = { exports: Reply, loaded: false };
            return __perry_cjs_record.exports;
        }
        __perry_cjs_factory();
        __perry_cjs_factory();
    "#;
    let main = r#"
        import { __perry_cjs_record as __perry_cjs_rec_0 } from "./a";
        const R = __perry_cjs_rec_0.exports;
        const r = new R(2);
        console.log(r.raw);
    "#;
    check_construction(&hirs(&[("a", a), ("main", main)]), "Reply");
}

#[test]
fn an_exported_constructor_function_constructed_by_another_module_has_its_construction_facts() {
    // The same channel without any binding write: the function itself is
    // the export.
    let a = r#"
        export function Reply(this: any, res: any) { this.raw = res; this.request = null; }
    "#;
    let main = r#"
        import { Reply } from "./a";
        const r = new Reply(2);
        console.log(r.raw);
    "#;
    check_construction(&hirs(&[("a", a), ("main", main)]), "Reply");
}

#[test]
fn a_method_of_the_constructed_instance_runs_on_it_in_the_owner() {
    // The prototype's functions are the layout's methods: the reader's call
    // runs the owner's `send` on the instance, whose post-birth store
    // (`sent`) is a writer of the owner's layout, as in the whole program.
    let a = r#"
        export var rec: any;
        function make() {
            function Reply(this: any, res: any) { this.raw = res; }
            Reply.prototype.send = function (this: any) { this.sent = true; return this.raw; };
            rec = { exports: Reply };
        }
        make();
        make();
    "#;
    let main = r#"
        import { rec } from "./a";
        const R = rec.exports;
        const r = new R(2);
        console.log(r.send());
    "#;
    let h = hirs(&[("a", a), ("main", main)]);
    check_construction(&h, "Reply");
    let u = run(&h);
    let t = fninst(&u, "Reply");
    assert!(
        t.fields.iter().any(|f| f.key == "sent"),
        "send ran on the instance:\n{}",
        u.dump_text()
    );
}

fn run(h: &[(String, Module)]) -> ProgramFacts {
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig::default();
    crate::compute(&list, &cfg)
}
