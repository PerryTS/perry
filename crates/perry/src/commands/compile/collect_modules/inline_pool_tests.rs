use super::*;
use crate::commands::progress::VerboseProgress;
use crate::OutputFormat;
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
        OutputFormat::Text,
        None,
        &perry_hir::ClassIds::sequential(1),
        false,
        &VerboseProgress::new(OutputFormat::Text, 0),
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
        ("holder.ts", "import { Box } from './b';\nexport class Holder { box: Box = new Box(); }\n"),
        ("main.ts", "import './a'; import { Holder } from './holder';\nconsole.log(new Holder().box.get1());\n"),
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
        let key = ("Box".to_string(), "get1".to_string());
        let body = format!("{:?}", pool.methods()[&key].func.body);
        assert!(body.contains('7'), "not a.ts's method: {body}");
        let field = ("Holder".to_string(), "box".to_string());
        assert_eq!(pool.class_fields()[&field], "Box");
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
            "main.ts",
            "import { double } from './named';\nconsole.log(double(4));\n",
        ),
    ]);
    let root = dir.path().canonicalize().unwrap();
    let mut pool = InlinePool::default();
    pool.sync(&ctx.native_modules, Some(&WalkRecords::default()));
    let surface = ModuleWalk::run(&mut ctx, |unit| pool.surface(unit));
    let at = |file: &str, name: &str| {
        let path = root.join(file).to_string_lossy().into_owned();
        let found = surface.candidate(&(path, name.to_string()));
        found.map(|c| c.functions[0].name.clone())
    };
    assert_eq!(at("b.ts", "twice").as_deref(), Some("twice"));
    assert_eq!(at("star.ts", "twice").as_deref(), Some("twice"));
    assert_eq!(at("named.ts", "double").as_deref(), Some("twice"));
    assert_eq!(at("named.ts", "twice"), None);
}

#[test]
fn a_walk_leaves_no_pool_behind() {
    let (_dir, ctx) = collected(&[("b.ts", BOX), ("main.ts", "import './b';\n")]);
    assert!(ctx.inline_pool.modules.is_empty());
}
