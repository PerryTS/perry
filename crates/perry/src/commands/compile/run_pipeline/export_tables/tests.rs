use super::edges::Edge;
use super::*;

/// A program by file name; a source `./x` leads to `/x.ts` where the program
/// has that module.
struct Program(perry_hir::ModuleMap);

/// `/a` declares `x`, `/b` renames it, `/c` takes all of `/b`.
const CHAIN: [(&str, &str); 3] = [
    ("a", "export function x(p: number): number { return p; }"),
    ("b", "export { x as y } from './a';"),
    ("c", "export * from './b'; export * from './later';"),
];

/// [`CHAIN`] with these modules added or in the place of its own.
fn chain(others: &[(&str, &str)]) -> Program {
    let mut modules = perry_hir::ModuleMap::new();
    for (name, source) in CHAIN.iter().chain(others) {
        let path = format!("/{name}.ts");
        let ast = perry_parser::parse_typescript(source, &path).unwrap();
        let module = perry_hir::lower_module(&ast, name, &path).unwrap();
        modules.insert(path.into(), module);
    }
    Program(modules)
}

impl Program {
    fn declared(&self) -> Declared {
        let ctx = CompilationContext::new("/".into());
        let mut tables = Tables::default();
        declared::classes(&self.0, &mut HashMap::new(), &mut tables.classes);
        declared::functions(&ctx, &self.0, &mut tables, &mut BTreeMap::new()).unwrap();
        declared::module_exports(
            &self.0,
            &mut tables.all_module_export_origin_names,
            &mut tables.all_module_exports,
        );
        let modules = edges::of_program(&self.0, |source, _| {
            let target = PathBuf::from(format!("/{}.ts", source.strip_prefix("./")?));
            self.0.contains_key(&target).then_some(target)
        });
        Declared { modules, tables }
    }

    fn propagated(&self) -> Tables {
        let Declared { modules, tables } = self.declared();
        tables.propagate(&modules)
    }

    /// The class the entry stands for in this program.
    fn class(&self, tables: &Tables, module: &str, name: &str) -> &perry_hir::Class {
        let at = tables.classes[&(module.to_owned(), name.to_owned())];
        let module = self.0.values().nth(at.module).unwrap();
        &module.classes[at.class]
    }
}

/// The module that declares what `module` exports as `name`, and its name
/// there.
fn origin<'t>(tables: &'t Tables, module: &str, name: &str) -> Option<(&'t str, &'t str)> {
    let (exported, origin) = tables.all_module_exports.get(module)?.get_key_value(name)?;
    let names = tables.all_module_export_origin_names.get(module);
    let origin_name = names.and_then(|names| names.get(name)).unwrap_or(exported);
    Some((origin, origin_name))
}

/// Whether the build of `now` takes over what the build of `then` kept. In
/// any case it must come to what a build of its own does.
fn taken_over(then: &Program, now: &Program) -> bool {
    let kept = KeptTables::default();
    let before = propagated(Some(&kept), then.declared()).unwrap();
    let after = propagated(Some(&kept), now.declared()).unwrap();
    assert_eq!(*after, now.propagated());
    Arc::ptr_eq(&before, &after)
}

#[test]
fn a_name_is_carried_through_a_rename_and_a_star() {
    let tables = chain(&[]).propagated();
    assert_eq!(origin(&tables, "/b.ts", "y"), Some(("/a.ts", "x")));
    assert_eq!(origin(&tables, "/c.ts", "y"), Some(("/a.ts", "x")));
    assert_eq!(origin(&tables, "/c.ts", "x"), None);
    let key = ("/c.ts".to_owned(), "y".to_owned());
    assert_eq!(tables.exported_func_param_counts.get(&key), Some(&1));
    assert_eq!(
        tables.exported_func_return_types.get(&key),
        Some(&perry_hir::types::Type::Number)
    );
}

#[test]
fn an_exported_import_leads_to_the_module_that_declares_it() {
    let program = chain(&[("d", "import { y as l } from './c'; export { l as z };")]);
    let tables = program.propagated();
    assert_eq!(origin(&tables, "/d.ts", "z"), Some(("/a.ts", "x")));
}

#[test]
fn an_own_export_is_not_replaced_by_a_star() {
    let own = "export * from './b'; export const y = 1;";
    let tables = chain(&[("c", own)]).propagated();
    assert_eq!(origin(&tables, "/c.ts", "y"), Some(("/c.ts", "y")));
}

#[test]
fn an_edited_body_takes_the_tables_over() {
    let body = "export function x(p: number): number { return p + 1; }";
    assert!(taken_over(&chain(&[]), &chain(&[("a", body)])));
}

#[test]
fn a_changed_row_is_another_input() {
    for (name, source) in [
        ("b", "export { x as w } from './a';"),
        ("b", "export { x as y, x as w } from './a';"),
        ("c", "export * from './later'; export * from './b';"),
        (
            "c",
            "export * from './b'; export * as later from './later';",
        ),
    ] {
        assert!(
            !taken_over(&chain(&[]), &chain(&[(name, source)])),
            "{source}"
        );
    }
}

#[test]
fn a_changed_declaration_is_another_input() {
    for source in [
        "export function x(p: number, q: number): number { return p; }",
        "export function x(...p: number[]): number { return 1; }",
        "export function x(p: number): string { return ''; }",
        "export function x(this: any, p: number): number { return this.p; }",
        "export function x(p: number): number { return arguments.length; }",
        "export const x = 1;",
    ] {
        assert!(
            !taken_over(&chain(&[]), &chain(&[("a", source)])),
            "{source}"
        );
    }
}

#[test]
fn a_row_that_leads_to_another_module_is_another_input() {
    // `/a` and `/d` declare the same, so nothing but the target differs.
    for (row, name) in [
        ("export { x as y } from './?';", "y"),
        ("export * from './?';", "x"),
        ("import { x as l } from './?'; export { l as y };", "y"),
    ] {
        let to = |target| {
            let source = row.replace('?', target);
            chain(&[("b", source.as_str()), ("d", CHAIN[0].1)])
        };
        let (then, now) = (to("a"), to("d"));
        assert_eq!(then.declared().tables, now.declared().tables, "{row}");
        assert!(!taken_over(&then, &now), "{row}");
        let tables = now.propagated();
        assert_eq!(origin(&tables, "/c.ts", name), Some(("/d.ts", "x")));
    }
}

#[test]
fn a_source_that_starts_or_stops_to_resolve_is_another_input() {
    // Only what `./later` leads to differs, no module and no row.
    let with = |later: bool| {
        let mut declared = chain(&[]).declared();
        let star = &mut declared.modules[2].exports[1];
        assert_eq!(*star, Edge::Star { target: None });
        if later {
            *star = Edge::Star {
                target: Some("/a.ts".into()),
            };
        }
        declared
    };
    for (then, now) in [(false, true), (true, false)] {
        let kept = KeptTables::default();
        propagated(Some(&kept), with(then)).unwrap();
        let tables = propagated(Some(&kept), with(now)).unwrap();
        assert_eq!(origin(&tables, "/c.ts", "x").is_some(), now);
    }
}

#[test]
fn a_class_is_found_where_it_moved_to() {
    let then = chain(&[("a", "export class x {}")]);
    let now = chain(&[("a", "class other {} export class x {}")]);
    assert!(!taken_over(&then, &now));
    let tables = now.propagated();
    assert_eq!(now.class(&tables, "/c.ts", "y").name, "x");
}

#[test]
fn a_module_that_joins_before_the_others_is_another_input() {
    let class = ("b", "export class K {}");
    let (then, now) = (chain(&[class]), chain(&[class, ("Z", "")]));
    assert!(!taken_over(&then, &now));
    let tables = now.propagated();
    assert_eq!(now.class(&tables, "/c.ts", "K").name, "K");
}

#[test]
fn a_build_that_keeps_nothing_finds_the_same() {
    let program = chain(&[]);
    let tables = propagated(None, program.declared()).unwrap();
    assert_eq!(*tables, program.propagated());
}

/// `export *` of a wrapped CommonJS module leaves the wrap's record binding
/// out, and takes the same name of an ES module.
#[test]
fn a_star_leaves_the_record_of_a_wrapped_module_out() {
    let wrapped = "import { cache as __perry_cjs_cache } from 'perry:cjs'; \
                   export var __perry_cjs_record: any; export const v = 1;";
    let plain = "export const __perry_cjs_record = 1;";
    let name = "__perry_cjs_record";
    let star = |sources: &str| chain(&[("w", wrapped), ("p", plain), ("s", sources)]).propagated();
    let tables = star("export * from './w';");
    assert_eq!(origin(&tables, "/w.ts", name), Some(("/w.ts", name)));
    assert_eq!(origin(&tables, "/s.ts", "v"), Some(("/w.ts", "v")));
    assert_eq!(origin(&tables, "/s.ts", name), None);
    let tables = star("export * from './w'; export * from './p';");
    assert_eq!(origin(&tables, "/s.ts", name), Some(("/p.ts", name)));
}
