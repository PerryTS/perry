//! Rule R-IMPORT-PARENT (`gen/heritage.rs`): a class whose heritage names an
//! import binding is linked, before the solve, to the class declaration that
//! binding resolves to (ECMA-262 16.2.1.6.3 ResolveExport), when nothing
//! assigns that declaration's binding (15.7.15, 13.15.2). Every other import
//! leaves the parent a value (§17.2).

use super::*;

/// The modules solved as one whole program; `./x` imports and re-export
/// sources resolve to `x.ts`.
fn whole(mods: &[(&str, &str)], sabotage: Option<&str>) -> ProgramFacts {
    let hirs: Vec<(String, perry_hir::Module)> = mods
        .iter()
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
        .collect();
    let mut cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    for (path, hir) in &hirs {
        for e in &hir.exports {
            let (perry_hir::Export::ReExport { source, .. }
            | perry_hir::Export::ExportAll { source }
            | perry_hir::Export::NamespaceReExport { source, .. }) = e
            else {
                continue;
            };
            if let Some(n) = source.strip_prefix("./") {
                cfg.export_sources
                    .entry(path.clone())
                    .or_default()
                    .insert(source.clone(), format!("{n}.ts"));
            }
        }
    }
    cfg.max_work = Some(50_000_000);
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    let pf = crate::compute(&list, &cfg);
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    pf
}

/// The importer: `Nd` extends the binding `Ev` of `import` and stores
/// `isNode` after `super()`.
fn importer(import: &str) -> String {
    format!(
        "{import}\n\
         class Nd extends Ev {{ isNode: any; constructor() {{ super(); this.isNode = true; }} }}\n\
         const n: any = new Nd(); console.log(n.isNode, n.who());\n"
    )
}

const BASE: &str = "export class Base { who() { return 'base'; } }\n";
const OTHER: &str =
    "export class Other { o: any; constructor() { this.o = 1; } who() { return 'other'; } }\n";

/// `Nd` is linked to class `parent`: it is the ancestor, its method is the
/// one called, and the field the constructor stores after `super()` is never
/// absent (the read holds `true` alone).
#[track_caller]
fn assert_linked(pf: &ProgramFacts, parent: &str) {
    let nd = tmpl(pf, "Nd");
    let p = tmpl(pf, parent);
    assert_eq!(
        nd.ancestors,
        vec![p.class_id.unwrap()],
        "{}",
        pf.dump_text()
    );
    assert_eq!(
        field(nd, "isNode").kind.desc(),
        "true",
        "{}",
        pf.dump_text()
    );
    let who = format!(":{parent}::who#");
    assert!(pf.dump_text().contains(&who), "{}", pf.dump_text());
}

/// What the solve reports when a class's evaluated heritage is not the
/// parent it was linked to by name.
const WRONG_LINK: &str = "is not its linked parent";

/// `Nd`'s parent stayed a value before the solve: the field may be absent
/// on its objects, and no link disagrees with the evaluated heritage.
#[track_caller]
fn assert_value_parent(pf: &ProgramFacts) {
    let nd = tmpl(pf, "Nd");
    assert_ne!(
        field(nd, "isNode").kind.desc(),
        "true",
        "{}",
        pf.dump_text()
    );
    let hard = nd.hard.as_deref().unwrap_or("");
    assert!(!hard.contains(WRONG_LINK), "{}", pf.dump_text());
}

/// A negative control linked `Nd` to a class its heritage does not evaluate
/// to: the field counts as never absent, and the evaluated heritage shows
/// the link to be wrong (E11).
#[track_caller]
fn assert_wrong_link(pf: &ProgramFacts) {
    let nd = tmpl(pf, "Nd");
    assert_eq!(
        field(nd, "isNode").kind.desc(),
        "true",
        "{}",
        pf.dump_text()
    );
    let hard = nd.hard.as_deref().unwrap_or("");
    assert!(hard.contains(WRONG_LINK), "{}", pf.dump_text());
}

#[test]
fn an_exported_class_declaration_is_the_parent() {
    let lib = BASE.replace("Base", "Ev");
    let main = importer("import { Ev } from './lib';");
    let pf = whole(&[("lib", &lib), ("main", &main)], None);
    assert_linked(&pf, "Ev");
}

#[test]
fn a_renamed_export_and_a_renamed_import_name_the_declaration() {
    let lib = "class Base { who() { return 'base'; } }\nexport { Base as Pub };\n";
    let main = importer("import { Pub as Ev } from './lib';");
    let pf = whole(&[("lib", lib), ("main", &main)], None);
    assert_linked(&pf, "Base");
}

#[test]
fn a_reexport_chain_names_the_declaration() {
    let mid = "export { Base as Mid } from './lib';\n";
    let main = importer("import { Mid as Ev } from './mid';");
    let pf = whole(&[("lib", BASE), ("mid", mid), ("main", &main)], None);
    assert_linked(&pf, "Base");
}

#[test]
fn an_exported_import_binding_names_the_declaration() {
    let mid = "import { Base } from './lib';\nexport { Base as Ev };\n";
    let main = importer("import { Ev } from './mid';");
    let pf = whole(&[("lib", BASE), ("mid", mid), ("main", &main)], None);
    assert_linked(&pf, "Base");
}

#[test]
fn one_star_source_names_the_declaration() {
    let mid = "export * from './lib';\nexport const z = 1;\n";
    let main = importer("import { Base as Ev } from './mid';");
    let pf = whole(&[("lib", BASE), ("mid", mid), ("main", &main)], None);
    assert_linked(&pf, "Base");
}

#[test]
fn star_sources_that_do_not_export_the_name_resolve_nothing() {
    let mid = "export * from './other';\nexport * from './lib';\n";
    let main = importer("import { Base as Ev } from './mid';");
    let pf = whole(
        &[
            ("lib", BASE),
            ("other", OTHER),
            ("mid", mid),
            ("main", &main),
        ],
        None,
    );
    assert_linked(&pf, "Base");
}

#[test]
fn two_star_paths_to_one_declaration_agree() {
    let l = "export * from './lib';\n";
    let mid = "export * from './left';\nexport * from './right';\n";
    let main = importer("import { Base as Ev } from './mid';");
    let pf = whole(
        &[
            ("lib", BASE),
            ("left", l),
            ("right", l),
            ("mid", mid),
            ("main", &main),
        ],
        None,
    );
    assert_linked(&pf, "Base");
}

#[test]
fn an_own_export_shadows_a_star_source() {
    let mid =
        "export * from './lib';\nclass Own { who() { return 'own'; } }\nexport { Own as Base };\n";
    let main = importer("import { Base as Ev } from './mid';");
    let pf = whole(&[("lib", BASE), ("mid", mid), ("main", &main)], None);
    assert_linked(&pf, "Own");
    assert!(
        !pf.dump_text().contains(":Base::who#"),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn a_cycle_of_star_exports_resolves_the_one_declaration() {
    let lib = "export * from './mid';\nexport class Base { who() { return 'base'; } }\n";
    let mid = "export * from './lib';\n";
    let main = importer("import { Base as Ev } from './mid';");
    let pf = whole(&[("lib", lib), ("mid", mid), ("main", &main)], None);
    assert_linked(&pf, "Base");
}

/// Two star sources bind the name differently: ResolveExport is ambiguous
/// and names no binding.
fn ambiguous(sabotage: Option<&str>) -> ProgramFacts {
    let a = "class Base { who() { return 'base'; } }\nexport { Base as Ev };\n";
    let b = "class Other { who() { return 'other'; } }\nexport { Other as Ev };\n";
    let mid = "export * from './a';\nexport * from './b';\n";
    let main = importer("import { Ev } from './mid';");
    whole(
        &[("a", a), ("b", b), ("mid", mid), ("main", &main)],
        sabotage,
    )
}

#[test]
fn star_sources_that_disagree_name_no_class() {
    assert_value_parent(&ambiguous(None));
}

#[test]
fn star_sources_that_disagree_sabotage() {
    // The control: taking the first source links a class the rule refuses.
    assert_wrong_link(&ambiguous(Some("importparentstar")));
}

#[test]
fn a_star_source_that_binds_the_name_to_no_class_refuses() {
    let b = "export const Base = 1;\n";
    let mid = "export * from './lib';\nexport * from './b';\n";
    let main = importer("import { Base as Ev } from './mid';");
    let pf = whole(
        &[("lib", BASE), ("b", b), ("mid", mid), ("main", &main)],
        None,
    );
    assert_value_parent(&pf);
}

#[test]
fn a_star_source_outside_the_program_refuses() {
    let mid = "export * from './lib';\nexport * from 'elsewhere';\n";
    let main = importer("import { Base as Ev } from './mid';");
    let pf = whole(&[("lib", BASE), ("mid", mid), ("main", &main)], None);
    assert_value_parent(&pf);
}

/// The exporter assigns its class declaration: the import reads the
/// binding, which holds another class when the child is defined.
fn written(write: &str, sabotage: Option<&str>) -> ProgramFacts {
    let lib = format!("export class Ev {{ who() {{ return 'ev'; }} }}\n{OTHER}{write}\n");
    let main = importer("import { Ev } from './lib';");
    whole(&[("lib", &lib), ("main", &main)], sabotage)
}

#[test]
fn an_assigned_declaration_is_no_parent_by_name() {
    assert_value_parent(&written("(Ev as any) = Other;", None));
}

#[test]
fn a_declaration_assigned_inside_a_function_is_no_parent_by_name() {
    let w = "const swap = () => { (Ev as any) = Other; };\nswap();";
    assert_value_parent(&written(w, None));
}

#[test]
fn an_assigned_declaration_sabotage() {
    // The control: ignoring the assignment links the declared class.
    assert_wrong_link(&written(
        "(Ev as any) = Other;",
        Some("importparentwritten"),
    ));
}

#[test]
fn an_assigned_declaration_behind_a_rename_is_no_parent_by_name() {
    let lib = format!(
        "class Base {{ who() {{ return 'base'; }} }}\n{OTHER}export {{ Base as Ev }};\n(Base as any) = Other;\n"
    );
    let main = importer("import { Ev } from './lib';");
    assert_value_parent(&whole(&[("lib", &lib), ("main", &main)], None));
}

#[test]
fn a_variable_holding_a_reassigned_class_expression_is_no_parent_by_name() {
    let lib =
        format!("export let Ev: any = class {{ who() {{ return 'ev'; }} }};\n{OTHER}Ev = Other;\n");
    let main = importer("import { Ev } from './lib';");
    assert_value_parent(&whole(&[("lib", &lib), ("main", &main)], None));
}

#[test]
fn a_default_import_is_no_parent_by_name() {
    let lib = "export default class Base { who() { return 'base'; } }\n";
    let main = importer("import Ev from './lib';");
    assert_value_parent(&whole(&[("lib", lib), ("main", &main)], None));
}

#[test]
fn a_default_export_imported_by_name_is_no_parent_by_name() {
    let lib = "export default class Base { who() { return 'base'; } }\n";
    let main = importer("import { default as Ev } from './lib';");
    assert_value_parent(&whole(&[("lib", lib), ("main", &main)], None));
}

#[test]
fn an_exported_function_is_no_parent_by_name() {
    let lib = "export function Ev(this: any) { this.o = 1; }\nEv.prototype.who = function () { return 'fn'; };\n";
    let main = importer("import { Ev } from './lib';");
    assert_value_parent(&whole(&[("lib", lib), ("main", &main)], None));
}

#[test]
fn a_heritage_read_in_the_dead_zone_defines_no_class() {
    // `lib` imports `main`, so `main` runs before `lib` declared the class:
    // the read throws (9.1.1.1.6), no `Nd` object exists and nothing is
    // stored.
    let lib = "import './main';\nexport class Ev { who() { return 'ev'; } }\n";
    let main = importer("import { Ev } from './lib';");
    let pf = whole(&[("lib", lib), ("main", &main)], None);
    let nd = tmpl(&pf, "Nd");
    assert_eq!(
        field(nd, "isNode").kind.desc(),
        "none",
        "{}",
        pf.dump_text()
    );
}
