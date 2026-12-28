use super::namespaces::{KeptNamespaces, ModuleView, Namespaces, Program, Shape};
use super::*;
use perry_codegen::NamespaceEntryKind as Kind;
use perry_hir::ExportBindings;

fn lower(name: &str, source: &str) -> perry_hir::Module {
    let filename = format!("/virtual/{name}.ts");
    let ast = perry_parser::parse_typescript(source, &filename).unwrap();
    perry_hir::lower_module(&ast, name, &filename).unwrap()
}

fn path(name: &str) -> PathBuf {
    PathBuf::from(format!("/virtual/{name}.ts"))
}

/// The view of a module whose `./x` leads to module `x` where `leads` holds.
fn view(name: &str, source: &str, leads: &dyn Fn(&str) -> bool) -> ModuleView {
    let module = lower(name, source);
    let found = Arc::new((Shape::of(&module), BTreeSet::new()));
    ModuleView::of(&path(name), &module, found, |source| {
        let target = source.strip_prefix("./")?;
        leads(target).then(|| target.to_owned())
    })
}

/// A program of `modules` (name, source) that takes the namespace of `top`.
fn program(modules: &[(&str, &str)]) -> Program {
    let leads = |target: &str| modules.iter().any(|(name, _)| *name == target);
    let views = modules.iter().map(|(name, text)| view(name, text, &leads));
    Program {
        modules: views.collect(),
        requested: HashSet::from([path("top")]),
        bun_platform: false,
    }
}

const TOP: (&str, &str) = ("top", "export { value as result } from './leaf';");
const LEAF: (&str, &str) = (
    "leaf",
    "export function value(a: number) { return a; } export const other = 2;",
);

fn kind(namespaces: &Namespaces, member: &str) -> Kind {
    let entries = &namespaces.per_module_namespace_entries[&path("top")];
    let entry = entries.iter().find(|entry| entry.name == member);
    entry.expect("a member").kind.clone()
}

/// What `then` finds after a session built `now`, with whether it took the
/// kept result over. Every case is also computed anew.
fn rebuilt(now: Program, then: impl Fn() -> Program) -> (Arc<Namespaces>, bool) {
    let kept = KeptNamespaces::default();
    let first = now.namespaces(Some(&kept)).unwrap();
    let second = then().namespaces(Some(&kept)).unwrap();
    assert_eq!(second, then().namespaces(None).unwrap());
    let same = Arc::ptr_eq(&first, &second);
    (second, same)
}

#[test]
fn a_body_edit_takes_the_namespaces_over() {
    let edited = "export function value(a: number) { return a + 1; } export const other = 3;";
    let (namespaces, same) = rebuilt(program(&[TOP, LEAF]), || program(&[TOP, ("leaf", edited)]));
    assert!(same);
    assert_eq!(
        kind(&namespaces, "result"),
        Kind::ForeignFunction {
            source_prefix: "leaf".into(),
            source_local: "value".into(),
            param_count: 1
        }
    );
}

#[test]
fn a_changed_declaration_is_another_question() {
    let edited =
        "export function value(a: number, b: number) { return a; } export const other = 2;";
    let (namespaces, same) = rebuilt(program(&[TOP, LEAF]), || program(&[TOP, ("leaf", edited)]));
    assert!(!same);
    let Kind::ForeignFunction { param_count, .. } = kind(&namespaces, "result") else {
        panic!("a function");
    };
    assert_eq!(param_count, 2);
}

#[test]
fn a_changed_row_is_another_question() {
    let edited = ("top", "export { other as result } from './leaf';");
    let (namespaces, same) = rebuilt(program(&[TOP, LEAF]), || program(&[edited, LEAF]));
    assert!(!same);
    assert!(matches!(
        kind(&namespaces, "result"),
        Kind::ForeignVar { source_local, .. } if source_local == "other"
    ));
}

#[test]
fn a_source_that_starts_to_lead_somewhere_is_another_answer() {
    let star = ("top", "export * from './leaf';");
    let alone = || {
        let leads = |target: &str| target == "top";
        let mut program = program(&[star, LEAF]);
        program.modules = vec![view(star.0, star.1, &leads), view(LEAF.0, LEAF.1, &leads)];
        program
    };
    let (namespaces, same) = rebuilt(alone(), || program(&[star, LEAF]));
    assert!(!same);
    assert!(matches!(
        kind(&namespaces, "value"),
        Kind::ForeignFunction { .. }
    ));
    let (_, same) = rebuilt(alone(), alone);
    assert!(same);
}

#[test]
fn a_namespace_of_a_native_module_is_told_from_one_of_nothing() {
    let of = |source: &str| program(&[("top", source)]);
    let native = "export * as inner from 'node:path';";
    let nowhere = "export * as inner from 'not-a-module';";
    let (namespaces, same) = rebuilt(of(nowhere), || of(native));
    assert!(!same);
    assert!(matches!(
        kind(&namespaces, "inner"),
        Kind::NativeNamespace { .. }
    ));
    let (namespaces, _) = rebuilt(of(native), || of(nowhere));
    assert!(matches!(
        kind(&namespaces, "inner"),
        Kind::NestedNamespace { .. }
    ));
}

#[test]
fn a_requested_namespace_the_modules_and_the_platform_are_questions() {
    let base = || program(&[TOP, LEAF]);
    let (namespaces, same) = rebuilt(base(), || Program {
        requested: HashSet::from([path("top"), path("leaf")]),
        ..base()
    });
    assert!(!same && namespaces.dyn_target_paths.contains(&path("leaf")));
    let (_, same) = rebuilt(base(), || Program {
        bun_platform: true,
        ..base()
    });
    assert!(!same);
    let (_, same) = rebuilt(base(), || program(&[TOP, LEAF, ("more", "export {};")]));
    assert!(!same);
}

#[test]
fn an_exported_import_leads_to_its_module() {
    let bridge = (
        "top",
        "import { value as local } from './leaf'; export { local as result };",
    );
    let namespaces = program(&[bridge, LEAF]).namespaces(None).unwrap();
    assert!(matches!(
        kind(&namespaces, "result"),
        Kind::ForeignFunction { source_local, .. } if source_local == "value"
    ));
}

#[test]
fn outlined_entry_bindings_are_visible_but_unrelated_locals_are_not() {
    let source = "function __perry_entry_chunk_0() { let value = 7; } \
         function unrelated() { let privateName = 9; } \
         __perry_entry_chunk_0(); export { value };";
    let view = view("outlined", source, &|_| false);
    assert!(view.defines_local_binding("value"));
    assert!(!view.defines_local_binding("privateName"));
}

#[test]
fn the_type_only_names_are_those_the_predicate_holds_of() {
    let module = lower(
        "types",
        "import type { T } from './leaf'; import { type U, v } from './leaf'; \
         interface I { a: number } interface C { b: number } class C {} \
         type A = I; const A = 1; type B = I; \
         export { T, U, v, I, C, A, B };",
    );
    let names = module.type_only_export_bindings();
    for name in ["T", "U", "v", "I", "C", "A", "B", "absent"] {
        let holds = module.is_type_only_export_binding(name);
        assert_eq!(names.contains(name), holds, "{name}");
    }
    assert!(names.contains("I") && !names.contains("C"));
}

#[test]
fn a_site_is_told_by_its_specifier() {
    let sites = |source: &str| {
        let mut module = lower("main", source);
        perry_hir::for_each_dynamic_import_mut(&mut module, &mut |expr| {
            if let perry_hir::Expr::DynamicImport { arg, paths, .. } = expr
                && let perry_hir::Expr::String(spec) = arg.as_ref()
            {
                *paths = vec![spec.clone()];
            }
        });
        import_sites(&module)
    };
    let source = "async function f(p: any) { await import('./a'); await import(p); }";
    assert_eq!(sites(source), [Some("./a".to_owned()), None]);
    assert!(sites("const a = 1;").is_empty());
}

#[test]
fn of_two_modules_with_one_name_the_last_answers() {
    let wider = "export function value(a: number, b: number) { return a; }";
    let in_order = |last_is_wider: bool| {
        let mut program = program(&[TOP, LEAF, ("leaf", wider)]);
        program.modules[2].path = path("other");
        if !last_is_wider {
            program.modules.swap(1, 2);
        }
        program
    };
    let params = |namespaces: &Namespaces| match kind(namespaces, "result") {
        Kind::ForeignFunction { param_count, .. } => param_count,
        other => panic!("{other:?}"),
    };
    let (namespaces, same) = rebuilt(in_order(true), || in_order(false));
    assert!(!same);
    assert_eq!(params(&namespaces), 1);
    assert_eq!(params(&in_order(true).namespaces(None).unwrap()), 2);
}

#[test]
fn the_worker_paths_are_those_of_every_site() {
    let source = "import { Worker } from 'node:worker_threads'; \
         new Worker('./a.ts'); function f() { return new Worker('./b.ts'); }";
    let mut module = lower("main", source);
    let mut sites = 0;
    perry_hir::for_each_worker_new_mut(&mut module, &mut |expr| {
        if let perry_hir::Expr::WorkerNew { paths, .. } = expr {
            sites += 1;
            *paths = vec![format!("./{sites}.ts")];
        }
    });
    assert_eq!(sites, 2);
    let both = ["./1.ts", "./2.ts"].map(str::to_owned);
    assert_eq!(worker_paths(&module), BTreeSet::from(both));
    assert!(worker_paths(&lower("main", "const a = 1;")).is_empty());
}
