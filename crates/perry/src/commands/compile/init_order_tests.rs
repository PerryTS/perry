use super::*;
use crate::commands::progress::VerboseProgress;

/// The answer for one module, by walking all it requests.
fn reaches_tla(ctx: &CompilationContext, path: &Path, seen: &mut HashSet<PathBuf>) -> bool {
    seen.insert(path.to_owned())
        && (ctx.native_modules[path].has_top_level_await
            || static_requested_paths(ctx, path)
                .iter()
                .any(|target| reaches_tla(ctx, target, seen)))
}

/// The names of the modules that reach top-level await, checked against a walk
/// from each module of the program.
fn reaching(files: &[(&str, &str)]) -> Vec<String> {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().canonicalize().unwrap();
    for (name, source) in files {
        std::fs::write(dir.join(name), source).unwrap();
    }
    let mut ctx = CompilationContext::new(dir.clone());
    super::super::collect_modules::collect_modules(
        &dir.join("main.ts"),
        &mut ctx,
        &mut HashSet::new(),
        crate::commands::compile::collect_modules::WalkMode {
            format: OutputFormat::Text,
            target: None,
            class_ids: &perry_hir::ClassIds::sequential(1),
            skip_transforms: false,
            progress: &VerboseProgress::new(OutputFormat::Text, 0),
        },
        None,
    )
    .unwrap();
    assert_eq!(ctx.native_modules.len(), files.len());
    let reaching = modules_reaching_tla(&ctx);
    for path in ctx.native_modules.keys() {
        let walked = reaches_tla(&ctx, path, &mut HashSet::new());
        assert_eq!(reaching.contains(path), walked, "{}", path.display());
    }
    let mut names: Vec<String> = reaching
        .iter()
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

const MAIN: &str = "import './one';\nimport './star';\nimport './late';\nimport './plain';\n\
                    import('./dynamic').then(() => 0);\n";

/// `one` and `two` import each other above `waits`; `star` re-exports it,
/// `late` defers it, and `dynamic` is reached by `import()` only.
fn program(waits: &str) -> Vec<String> {
    reaching(&[
        ("main.ts", MAIN),
        (
            "one.ts",
            "import { two } from './two';\nexport function one(): number { return two(); }\n",
        ),
        (
            "two.ts",
            "import { one } from './one';\nimport { w } from './waits';\nexport function two(): number { return w > 9 ? one() : 2; }\n",
        ),
        ("star.ts", "export * from './waits';\n"),
        (
            "late.ts",
            "import defer * as ns from './waits';\nexport function late() { return ns.w; }\n",
        ),
        (
            "plain.ts",
            "export const p = 1;\nimport('./star').then(() => 0);\n",
        ),
        (
            "dynamic.ts",
            "import { w } from './waits';\nconsole.log(w);\n",
        ),
        ("waits.ts", waits),
    ])
}

#[test]
fn await_is_reached_through_cycles_reexports_and_deferred_requests() {
    let awaits = "export const w = await Promise.resolve(1);\n";
    let names = ["dynamic", "late", "main", "one", "star", "two", "waits"];
    assert_eq!(program(awaits), names);
}

#[test]
fn a_program_without_await_has_no_module_that_reaches_it() {
    assert!(program("export const w = 1;\n").is_empty());
}
