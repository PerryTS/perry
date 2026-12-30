use super::*;
use crate::OutputFormat;
use crate::commands::progress::VerboseProgress;
use std::path::PathBuf;

/// The context after a walk of `files`, whose last one is the entry.
fn collected(files: &[(&str, &str)]) -> (tempfile::TempDir, CompilationContext) {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in files {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let root = dir.path().canonicalize().unwrap();
    let mut ctx = CompilationContext::new(root.clone());
    super::super::collect_modules(
        &root.join(files.last().unwrap().0),
        &mut ctx,
        &mut HashSet::new(),
        super::super::WalkMode {
            format: OutputFormat::Text,
            target: None,
            class_ids: &perry_hir::ClassIds::sequential(1),
            skip_transforms: false,
            progress: &VerboseProgress::new(OutputFormat::Text, 0),
        },
        None,
    )
    .unwrap();
    (dir, ctx)
}

/// A method that reads `this` is no candidate.
const BOX: &str = "export class Box { v = 0; get1() { return 1; } }\n\
                   export function twice(x: number) { return x * 2; }\n";

#[test]
fn a_pool_grown_module_by_module_is_the_pool_of_all_modules() {
    let (_dir, ctx) = collected(&[
        ("b.ts", BOX),
        ("a.ts", "export class Box { v = 0; get1() { return 7; } }\n"),
        (
            "holder.ts",
            "import { Box } from './b';\nexport class Holder { box: Box = new Box(); }\n",
        ),
        (
            "main.ts",
            "import './a'; import { Holder } from './holder';\nconsole.log(new Holder().box.get1());\n",
        ),
    ]);
    let paths: Vec<&PathBuf> = ctx.native_modules.keys().collect();
    // Whatever order the modules arrive in, the smaller path provides a key.
    for order in [paths.clone(), paths.iter().rev().copied().collect()] {
        let mut pool = InlinePool::default();
        let mut so_far = perry_hir::ModuleMap::new();
        for path in order {
            so_far.insert(path.clone(), ctx.native_modules[path].clone());
            pool.sync(&so_far, Some(&WalkRecords::default()));
        }
        pool.verify(&ctx.native_modules).unwrap();
        let methods = pool.method_candidates("Box");
        assert_eq!(methods.len(), 1);
        let body = format!("{:?}", methods[0].1.func.body);
        assert!(body.contains('7'), "not a.ts's method: {body}");
        assert!(pool.method_candidates("Holder").is_empty());
    }
}

#[test]
fn the_check_finds_a_module_edited_behind_the_pool() {
    let (_dir, mut ctx) = collected(&[("b.ts", BOX), ("main.ts", "import './b';\n")]);
    let mut pool = InlinePool::default();
    pool.sync(&ctx.native_modules, Some(&WalkRecords::default()));
    pool.verify(&ctx.native_modules).unwrap();
    for module in ctx.native_modules.values_mut() {
        module.classes.clear();
    }
    assert!(pool.verify(&ctx.native_modules).is_err());
}

#[test]
fn a_barrel_publishes_its_targets_candidates() {
    let (dir, mut ctx) = collected(&[
        ("b.ts", BOX),
        ("star.ts", "export * from './b';\n"),
        ("named.ts", "export { twice as double } from './star';\n"),
        (
            "near.ts",
            "export function thrice(x: number) { return x * 3; }\n",
        ),
        // Both of its statements publish `twice`: the shorter way wins.
        (
            "two.ts",
            "export * from './star';\nexport { thrice as twice } from './near';\nexport * from './ring';\n",
        ),
        ("ring.ts", "export * from './two';\n"),
        (
            "main.ts",
            "import { double } from './named';\nimport './two';\nconsole.log(double(4));\n",
        ),
    ]);
    let root = dir.path().canonicalize().unwrap();
    sync(&mut ctx).unwrap();
    let pool = &ctx.inline_pool;
    let at = |file: &str, name: &str| {
        let path = root.join(file).to_string_lossy().into_owned();
        let found = pool.function_candidate(&(path, name.to_string()));
        found.map(|c| c.functions[0].name.clone())
    };
    assert_eq!(at("b.ts", "twice").as_deref(), Some("twice"));
    assert_eq!(at("star.ts", "twice").as_deref(), Some("twice"));
    assert_eq!(at("named.ts", "double").as_deref(), Some("twice"));
    assert_eq!(at("named.ts", "twice"), None);
    assert_eq!(at("two.ts", "twice").as_deref(), Some("thrice"));
    assert_eq!(at("ring.ts", "twice").as_deref(), Some("thrice"));
    assert_eq!(at("ring.ts", "none"), None);
}

/// A function that checks a binding of its module is no candidate. Outside
/// every import cycle no importer needs the check of an exported function.
#[test]
fn a_function_with_a_builtin_alias_is_a_candidate_outside_import_cycles() {
    let library = "import { twice } from './b';\nBUILTIN\n\
                   export function use(v: any) { return CALL; }\n\
                   export function other(x: number) { return twice(x); }\n";
    let offers = |builtin: &str, call: &str, b: &str| {
        let library = library.replace("BUILTIN", builtin).replace("CALL", call);
        let (dir, mut ctx) = collected(&[
            ("b.ts", b),
            ("library.ts", &library),
            (
                "main.ts",
                "import { use } from './library';\nconsole.log(use('a:'));\n",
            ),
        ]);
        let path = dir.path().canonicalize().unwrap().join("library.ts");
        sync(&mut ctx).unwrap();
        let key = (path.to_string_lossy().into_owned(), "use".to_string());
        ctx.inline_pool.function_candidate(&key).is_some()
    };
    let cycle = format!("import './library';\n{BOX}");
    for (builtin, call) in [
        ("const isArray = Array.isArray;", "isArray(v)"),
        ("const keys = Object.keys;", "keys(v).length"),
        (
            "const NativeURL = globalThis.URL;",
            "new NativeURL(v).protocol",
        ),
    ] {
        assert!(offers(builtin, call, BOX), "{call}");
        assert!(!offers(builtin, call, &cycle), "{call} in a cycle");
    }
}

#[test]
fn a_walk_leaves_no_pool_behind() {
    let (_dir, ctx) = collected(&[("b.ts", BOX), ("main.ts", "import './b';\n")]);
    assert!(ctx.inline_pool.modules.is_empty());
}

#[test]
fn an_offer_does_not_tell_where_its_source_stands() {
    let source = "export function twice(x: number) { return x * 2; }\n\
                  export function pair(x: number) { return { x, y: x + 1 }; }\n\
                  export class Box { get1() { return 1 + 2; } }\n";
    // The table rows go into a copy as they are, positions included.
    let offer = |source: &str, rows: bool| {
        let (dir, ctx) = collected(&[("b.ts", source), ("main.ts", "import './b';\n")]);
        let path = dir.path().canonicalize().unwrap().join("b.ts");
        let mut module = Module::clone(&ctx.native_modules[&path]);
        if !rows {
            module.closure_source_text.clear();
            module.native_function_sources.clear();
        }
        // The folder of the program is another one each time.
        module.name = "b".into();
        Offered::by(&module).digests()
    };
    let moved = format!("// moved\n\n{source}");
    let here = offer(source, false);
    assert!(here.methods.len() == 1 && !here.shapes.is_empty() && here.functions.len() == 2);
    assert_eq!(offer(&moved, false), here);
    let (rows, moved) = (offer(source, true), offer(&moved, true));
    assert_eq!(
        (&moved.methods, &moved.shapes),
        (&rows.methods, &rows.shapes)
    );
    assert_ne!(moved.functions["twice"], rows.functions["twice"]);
    // A distance inside a body reaches the importer.
    let wider = offer(&source.replace("return x * 2", "  return x * 2"), false);
    assert_ne!(wider.functions["twice"], here.functions["twice"]);
    assert_eq!(wider.functions["pair"], here.functions["pair"]);
    assert_eq!((wider.methods, wider.shapes), (here.methods, here.shapes));
}
