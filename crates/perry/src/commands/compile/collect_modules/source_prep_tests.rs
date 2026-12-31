//! Source preparation ahead of the walk must not change what the walk
//! produces: the same program collected with workers and on the walk thread
//! alone yields identical modules and context effects; and the compile's
//! second walk collects the same with the first walk's prepared sources as
//! without them.

use super::source_prep::{PrepClass, PreparedSources, ReadSource, WalkSources};
use super::walk_config::WalkConfig;
use super::{collect_modules, collect_modules_with_sources};
use crate::OutputFormat;
use crate::commands::compile::CompilationContext;
use crate::commands::progress::VerboseProgress;
use perry_parser::reads::Evidence;
use std::collections::HashSet;
use std::path::Path;

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// A CommonJS program with a require cycle, an ESM module, a TypeScript
/// class, a JSON module, a text asset, a stdlib require, a computed require
/// (a diagnostic), a dependency shared by several importers and a module the
/// walk prepares after the `import.meta.require` rewrite.
fn fixture(root: &Path) {
    write(
        root,
        "main.js",
        r#"const a = require('./a');
const b = require('./lib/b.js');
const data = require('./data.json');
const os = require('os');
const name = 'c';
const dynamic = require('./' + name);
module.exports = { run() { return a.x + b.y + data.z + dynamic.c(); } };
console.log(module.exports.run(), os.platform().length > 0);
"#,
    );
    write(
        root,
        "a.js",
        r#"const c = require('./c');
exports.x = 1;
exports.later = function () { return c.c(); };
"#,
    );
    write(
        root,
        "c.js",
        r#"const a = require('./a');
exports.c = () => a.x + 1;
"#,
    );
    write(
        root,
        "lib/b.js",
        r#"import { Point } from "./point.ts";
import shared from "./shared.js";
import note from "./note.txt";
import { where } from "./meta.js";
export const y = new Point(2, 0).x + shared.length + note.length + where().length;
"#,
    );
    write(
        root,
        "lib/point.ts",
        r#"import shared from "./shared.js";
export class Point {
  constructor(public x: number, public y: number) {}
  label(): string { return shared + this.x; }
}
"#,
    );
    write(root, "lib/shared.js", "module.exports = 'shared';\n");
    write(
        root,
        "lib/meta.js",
        "export function where() { return typeof require + import.meta.url; }\n",
    );
    write(root, "lib/note.txt", "a text asset\n");
    write(root, "data.json", r#"{ "z": 3 }"#);
}

/// Everything the walk leaves behind that later stages read, as the sorted
/// lines of its `Debug` rendering: HIR types hold `HashMap`s whose iteration
/// order differs between two serial walks, so blocks may move but no line may
/// change, appear or disappear.
fn collect(root: &Path, workers: usize) -> Vec<String> {
    let mut lines: Vec<String> = render(root, workers).lines().map(str::to_string).collect();
    lines.sort();
    lines
}

fn fixture_ctx(root: &Path, workers: usize) -> CompilationContext {
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.entry_canonical = Some(root.join("main.js").canonicalize().unwrap());
    ctx.debug_symbols = true;
    ctx.source_prep_workers = Some(workers);
    ctx
}

fn render(root: &Path, workers: usize) -> String {
    render_with(root, &mut fixture_ctx(root, workers))
}

fn render_with(root: &Path, ctx: &mut CompilationContext) -> String {
    let entry = root.join("main.js");
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    collect_modules(
        &entry,
        ctx,
        &mut visited,
        super::WalkMode {
            format: OutputFormat::Text,
            target: None,
            class_ids: &class_ids,
            skip_transforms: false,
            progress: &progress,
        },
        None,
    )
    .expect("fixture collects");
    render_ctx(ctx, visited, &class_ids)
}

fn render_ctx(
    ctx: &CompilationContext,
    visited: HashSet<std::path::PathBuf>,
    class_ids: &perry_hir::ClassIds,
) -> String {
    let mut visited: Vec<_> = visited.into_iter().collect();
    visited.sort();
    let mut debug_sources: Vec<_> = ctx
        .cjs_wrap_debug_sources
        .iter()
        .map(|(path, source)| {
            (
                path.clone(),
                source.wrapped_source.clone(),
                source.prefix_line_count,
            )
        })
        .collect();
    debug_sources.sort();
    let class_ids = class_ids.given_since(0);
    format!(
        "modules: {:#?}\nvisited: {visited:?}\nclass_ids: {class_ids:?}\n\
         needs_stdlib: {}\nnative_module_imports: {:?}\njs_modules: {:?}\n\
         debug_sources: {debug_sources:?}\nembedded_assets: {:?}",
        ctx.native_modules,
        ctx.needs_stdlib,
        ctx.native_module_imports,
        ctx.js_modules.keys().collect::<Vec<_>>(),
        ctx.embedded_assets,
    )
}

#[test]
fn prepared_ahead_and_serial_walks_collect_identical_modules() {
    let dir = tempfile::tempdir().expect("tempdir");
    fixture(dir.path());
    let serial = collect(dir.path(), 0);
    let text = serial.join("\n");
    // The fixture went through the CommonJS wrap and the TypeScript lowering.
    assert!(text.contains("main.js") && text.contains("point.ts"));
    assert!(text.contains("__perry_cjs_factory"));
    assert_eq!(collect(dir.path(), 0), serial, "two serial walks agree");
    // Repeat to give worker timing a chance to vary.
    for _ in 0..4 {
        assert_eq!(collect(dir.path(), 4), serial);
    }
    assert_eq!(collect(dir.path(), 1), serial);
}

/// `require` follows `perry.compilePackages` as `import` does: a listed npm
/// package brings its own code, and Perry's version of it is not linked.
#[test]
fn a_required_npm_package_does_not_link_our_version_of_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(
        root,
        "node_modules/better-sqlite3/package.json",
        r#"{"name":"better-sqlite3","version":"1.0.0","main":"index.js"}"#,
    );
    write(
        root,
        "node_modules/better-sqlite3/index.js",
        "module.exports = class Database {};",
    );
    for source in [
        "const Database = require('better-sqlite3'); console.log(Database);",
        "import { createRequire } from 'node:module';\n\
         console.log(createRequire(import.meta.url)('better-sqlite3'));",
    ] {
        write(root, "main.js", source);
        for listed in [false, true] {
            let mut ctx = fixture_ctx(root, 0);
            if listed {
                ctx.compile_packages.insert("better-sqlite3".into());
            }
            render_with(root, &mut ctx);
            assert_eq!(
                ctx.native_module_imports.contains("better-sqlite3"),
                !listed,
                "listed: {listed}, {source}"
            );
        }
    }
}

/// `@parcel/watcher` is Perry's facade until `perry.nativeAddons` approves the
/// npm original: listing it in `compilePackages` alone changes nothing.
#[test]
fn an_approved_watcher_is_the_npm_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(
        root,
        "node_modules/@parcel/watcher/package.json",
        r#"{"name":"@parcel/watcher","version":"1.0.0","main":"index.js"}"#,
    );
    write(
        root,
        "node_modules/@parcel/watcher/index.js",
        "exports.subscribe = function original() {};",
    );
    for source in [
        "import watcher from '@parcel/watcher'; watcher.subscribe('.', () => {});",
        "const watcher = require('@parcel/watcher'); watcher.subscribe('.', () => {});",
    ] {
        write(root, "main.js", source);
        for approved in [false, true] {
            let mut ctx = fixture_ctx(root, 0);
            ctx.compile_packages.insert("@parcel/watcher".into());
            if approved {
                ctx.native_addon_packages.insert("@parcel/watcher".into());
            }
            let rendered = render_with(root, &mut ctx);
            assert_eq!(
                rendered.contains("module: \"@parcel/watcher\""),
                !approved,
                "approved: {approved}, {source}"
            );
        }
    }
}

/// The fixture walked twice the way a compile walks it
/// (`rerun_collect_with_class_field_types`: the second walk lowers against
/// the first walk's class field types, with computed-require diagnostics
/// off), the second walk reusing the first walk's prepared sources or not.
/// Returns the sorted rendering after the second walk, how many sources the
/// first walk kept and how many the second left unused.
fn collect_twice(root: &Path, workers: usize, reuse: bool) -> (Vec<String>, usize, usize) {
    let entry = root.join("main.js");
    let mut ctx = fixture_ctx(root, workers);
    let mut visited = HashSet::new();
    let mut class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    let mut prepared = PreparedSources::default();
    let walk = |ctx: &mut CompilationContext,
                visited: &mut HashSet<std::path::PathBuf>,
                class_ids: &perry_hir::ClassIds,
                sources: WalkSources| {
        collect_modules_with_sources(
            &entry,
            ctx,
            visited,
            super::WalkMode {
                format: OutputFormat::Text,
                target: None,
                class_ids,
                skip_transforms: false,
                progress: &progress,
            },
            None,
            sources,
        )
        .expect("fixture collects");
    };
    walk(
        &mut ctx,
        &mut visited,
        &class_ids,
        WalkSources::Keep(&mut prepared),
    );
    let kept = prepared.len();
    let mut field_types = std::collections::HashMap::new();
    for module in ctx.native_modules.values() {
        for class in &module.classes {
            let fields = class
                .fields
                .iter()
                .map(|f| (f.name.clone(), f.ty.clone()))
                .collect();
            field_types.entry(class.name.clone()).or_insert(fields);
        }
    }
    ctx.cross_module_class_field_types = field_types.into();
    ctx.cjs_require_diagnostics = false;
    ctx.native_modules.clear();
    ctx.reexport_pruner = Default::default();
    visited.clear();
    class_ids = perry_hir::ClassIds::sequential(1);
    if reuse {
        walk(
            &mut ctx,
            &mut visited,
            &class_ids,
            WalkSources::Reuse(&mut prepared),
        );
    } else {
        // Keeping into a set nobody reads prepares every module afresh.
        walk(
            &mut ctx,
            &mut visited,
            &class_ids,
            WalkSources::Keep(&mut PreparedSources::default()),
        );
    }
    let left = prepared.len();
    let mut lines: Vec<String> = render_ctx(&ctx, visited, &class_ids)
        .lines()
        .map(str::to_string)
        .collect();
    lines.sort();
    (lines, kept, left)
}

#[test]
fn second_walk_with_first_walk_sources_collects_identical_modules() {
    let dir = tempfile::tempdir().expect("tempdir");
    fixture(dir.path());
    let (fresh, kept, _) = collect_twice(dir.path(), 0, false);
    // main, a, c, b, point, shared, meta, data.json, note.txt, and the
    // CommonJS support module the wrapped ones import.
    assert_eq!(kept, 10, "the first walk keeps every plain module source");
    assert!(fresh.join("\n").contains("__perry_cjs_factory"));
    for workers in [0, 4, 1] {
        let (reused, kept, left) = collect_twice(dir.path(), workers, true);
        assert_eq!(kept, 10);
        assert_eq!(left, 0, "the second walk takes every kept source");
        assert_eq!(reused, fresh, "workers {workers}");
    }
}

#[test]
fn kept_source_is_reused_only_for_the_same_classification() {
    let dir = tempfile::tempdir().expect("tempdir");
    fixture(dir.path());
    let ctx = fixture_ctx(dir.path(), 0);
    let class = PrepClass {
        wrap_eligible: true,
        is_json: false,
        is_text: false,
        is_entry: false,
    };
    let path = dir.path().join("a.js").canonicalize().unwrap();
    let read = super::source_prep::prepare_plain(
        &path,
        class,
        &super::source_prep::PrepInputs::of(&WalkConfig::of(&ctx), None),
    )
    .unwrap();
    let mut prepared = PreparedSources::default();
    WalkSources::Keep(&mut prepared).start(&ctx, None);
    prepared.keep(&path, class, &read, Evidence::default());
    assert_eq!(prepared.len(), 1);
    // A walk under other settings drops what was kept.
    let mut other = fixture_ctx(dir.path(), 0);
    other.debug_symbols = false;
    WalkSources::Reuse(&mut prepared).start(&other, None);
    assert_eq!(prepared.len(), 0);
    // Same settings, other classification: taken and not used.
    WalkSources::Keep(&mut prepared).start(&ctx, None);
    prepared.keep(&path, class, &read, Evidence::default());
    WalkSources::Reuse(&mut prepared).start(&ctx, None);
    let unwrapped = PrepClass {
        wrap_eligible: false,
        ..class
    };
    assert!(prepared.take(&path, unwrapped).is_none());
    assert_eq!(prepared.len(), 0);
    // Same settings and classification: the kept source itself.
    prepared.keep(&path, class, &read, Evidence::default());
    let Some((
        ReadSource::Prepared {
            prepared: Ok(taken),
            ..
        },
        _,
    )) = prepared.take(&path, class)
    else {
        panic!("kept source not taken");
    };
    let ReadSource::Prepared {
        prepared: Ok(original),
        ..
    } = &read
    else {
        panic!("a.js is a plain source");
    };
    assert_eq!(taken.source, original.source);
    assert!(taken.was_cjs_wrapped);
}

#[test]
fn source_prepared_after_the_rewrite_is_reused_only_for_the_same_rewrite_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    fixture(dir.path());
    let ctx = fixture_ctx(dir.path(), 0);
    let class = PrepClass {
        wrap_eligible: true,
        is_json: false,
        is_text: false,
        is_entry: false,
    };
    let path = dir.path().join("lib/meta.js").canonicalize().unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    let inputs = super::source_prep::PrepInputs::of(&WalkConfig::of(&ctx), None);
    let prepared =
        super::source_prep::prepare_from_raw(raw.clone(), &path, class, &inputs).unwrap();
    let mut sources = PreparedSources::default();
    WalkSources::Keep(&mut sources).start(&ctx, None);
    sources.keep_after_rewrite(&path, class, raw.clone(), &prepared, Evidence::default());
    // Not a source prepared straight from the file: left for the rewrite.
    assert!(sources.take(&path, class).is_none());
    assert_eq!(sources.len(), 1);
    // Another rewrite output: taken and not used.
    assert!(
        sources
            .take_after_rewrite(&path, class, &format!("{raw}\n"))
            .is_none()
    );
    assert_eq!(sources.len(), 0);
    sources.keep_after_rewrite(&path, class, raw.clone(), &prepared, Evidence::default());
    let (taken, _) = sources
        .take_after_rewrite(&path, class, &raw)
        .expect("same rewrite output");
    assert_eq!(taken.source, prepared.source);
}

#[test]
fn explicit_commonjs_entry_gets_bindings_without_source_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CompilationContext::new(dir.path().to_path_buf());
    let class = PrepClass {
        wrap_eligible: true,
        is_json: false,
        is_text: false,
        is_entry: true,
    };
    for (filename, wrapped) in [("entry.cjs", true), ("entry.mjs", false)] {
        let path = dir.path().join(filename);
        let prepared = super::source_prep::prepare_from_raw(
            "console.log(typeof module, typeof require, typeof exports);".to_string(),
            &path,
            class,
            &super::source_prep::PrepInputs::of(&WalkConfig::of(&ctx), None),
        )
        .unwrap();
        assert_eq!(prepared.was_cjs_wrapped, wrapped, "{filename}");
    }
}

#[test]
fn commonjs_worker_entries_survive_preparation_and_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    write(
        &root,
        "main.js",
        "const { Worker } = require('node:worker_threads'); new Worker('./a.cjs');",
    );
    write(
        &root,
        "a.cjs",
        "const { Worker: Child } = require('worker_threads'); new Child('./b.cjs');",
    );
    write(
        &root,
        "b.cjs",
        "require('node:worker_threads').parentPort.postMessage('leaf');",
    );
    let mut ctx = fixture_ctx(&root, 0);
    collect_modules(
        &root.join("main.js"),
        &mut ctx,
        &mut HashSet::new(),
        super::WalkMode {
            format: OutputFormat::Text,
            target: None,
            class_ids: &perry_hir::ClassIds::sequential(1),
            skip_transforms: false,
            progress: &VerboseProgress::new(OutputFormat::Text, 0),
        },
        None,
    )
    .unwrap();
    for (importer, target) in [("main.js", "a.cjs"), ("a.cjs", "b.cjs")] {
        let target = root.join(target);
        assert!(
            ctx.native_modules.contains_key(&target),
            "missing {}",
            target.display()
        );
        assert!(
            ctx.worker_url_entries
                .iter()
                .any(|(_, path)| path == &target)
        );
        let module = &ctx.native_modules[&root.join(importer)];
        assert!(
            module.imports.iter().any(|edge| {
                edge.resolved_path.as_deref() == target.to_str() && edge.is_dynamic
            })
        );
        assert!(format!("{module:?}").contains("NewDynamic"));
    }
    let (fresh, _, _) = collect_twice(&root, 0, false);
    for workers in [0, 1, 4] {
        let (reused, _, left) = collect_twice(&root, workers, true);
        assert_eq!(reused, fresh);
        assert_eq!(left, 0);
    }
}

/// Collect a program twice, as a compile does, with ids named by the classes.
/// The id of each class, by module file and class name.
fn named_ids(root: &Path) -> std::collections::BTreeMap<(String, String), u32> {
    let entry = root.join("main.ts");
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    let first = perry_hir::ClassIds::first_walk("main.ts");
    let mut walk = |ctx: &mut CompilationContext, class_ids: &perry_hir::ClassIds| {
        visited.clear();
        ctx.native_modules.clear();
        ctx.reexport_pruner = Default::default();
        collect_modules(
            &entry,
            ctx,
            &mut visited,
            super::WalkMode {
                format: OutputFormat::Text,
                target: None,
                class_ids,
                skip_transforms: false,
                progress: &progress,
            },
            None,
        )
        .expect("program collects");
    };
    walk(&mut ctx, &first);
    let second = first.plan(None).expect("a first walk can be planned");
    walk(&mut ctx, &second);
    let mut ids = std::collections::BTreeMap::new();
    for (path, module) in &ctx.native_modules {
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        for class in &module.classes {
            ids.insert((file.clone(), class.name.clone()), class.id);
        }
    }
    ids
}

#[test]
fn an_added_class_and_a_new_import_order_leave_the_other_named_ids() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(
        root,
        "one.ts",
        "export class One { a = 1; }\nexport const p = { u: 1, v: 2 };\n",
    );
    write(
        root,
        "two.ts",
        "export class Two { b = 2; }\nexport const make = () => class { c = 3; };\n",
    );
    write(
        root,
        "main.ts",
        "import { One, p } from './one';\nimport { Two, make } from './two';\n\
         console.log(new One().a, new Two().b, p.u, new (make())().c);\n",
    );
    let before = named_ids(root);
    assert!(before.len() >= 4, "{before:?}");
    assert!(before.values().all(|id| *id != 0 && *id < 1 << 16));

    write(
        root,
        "one.ts",
        "class Added { z = 9; }\nexport const added = new Added();\n\
         export class One { a = 1; }\nexport const p = { u: 1, v: 2 };\n",
    );
    write(
        root,
        "main.ts",
        "import { Two, make } from './two';\nimport { One, p, added } from './one';\n\
         console.log(new One().a, new Two().b, p.u, new (make())().c, added.z);\n",
    );
    let after = named_ids(root);
    assert_eq!(after.len(), before.len() + 1);
    for (class, id) in &before {
        assert_eq!(after.get(class), Some(id), "{class:?}");
    }
}

/// The whole preparation of an ES module that loads packages through
/// `createRequire`: each module is part of the program, and the call names it by
/// the key it is registered under.
#[test]
fn a_created_require_names_the_modules_of_the_program() {
    // The scans over the text take a quote for the end of a specifier.
    for (project, mark) in [
        ("plain", ""),
        ("it's a project", ""),
        ("marked", "\u{feff}"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join(project);
        for (file, text) in [
            (
                "listed/package.json",
                r#"{"exports":{"./x.node":"./index.cjs"}}"#,
            ),
            ("listed/index.cjs", "module.exports = 1;"),
            ("unlisted/package.json", r#"{"main":"index.js"}"#),
            ("unlisted/index.js", "module.exports = 2;"),
            ("esm/package.json", r#"{"type":"module","main":"index.js"}"#),
            ("esm/index.js", "export const a = 1;"),
            ("events/package.json", r#"{"main":"events.js"}"#),
            ("events/events.js", "module.exports = 3;"),
        ] {
            write(&root, &format!("node_modules/{file}"), text);
        }
        write(
            &root,
            "main.js",
            &format!(
                r#"{mark}import {{ createRequire }} from "node:module";
const require = createRequire(import.meta.url);
export const all = [
  require("listed/x.node"),
  createRequire(import.meta.url)('unlisted'),
  require("unlisted/package.json"),
  require("esm"),
  createRequire(import.meta.url)("events/"),
  () => require("events"),
  () => require("missing"),
  () => require("node:fs"),
  () => require.resolve("listed/x.node"),
  (require) => require("listed/x.node"),
  () => require(request),
];
const request = "listed/x.node";
"#
            ),
        );
        let mut ctx = CompilationContext::new(root.clone());
        ctx.compile_packages
            .extend(["listed", "esm", "events"].map(String::from));
        let entry = root.join("main.js");
        ctx.entry_canonical = Some(entry.clone());
        let raw = std::fs::read_to_string(&entry).unwrap();
        let class = PrepClass {
            wrap_eligible: true,
            is_json: false,
            is_text: false,
            is_entry: true,
        };
        let inputs = super::source_prep::PrepInputs::of(&WalkConfig::of(&ctx), None);
        let source = super::source_prep::prepare_from_raw(raw, &entry, class, &inputs)
            .unwrap()
            .source;
        let module = |file: &str| root.join("node_modules").join(file);
        for (call, file) in [
            ("  require(", "listed/index.cjs"),
            ("  createRequire(import.meta.url)(", "unlisted/index.js"),
            ("  require(", "unlisted/package.json"),
            ("  createRequire(import.meta.url)(", "events/events.js"),
        ] {
            let path = module(file).canonicalize().unwrap();
            let key = perry_hir::source_remap::baked_path_of(&path).into_owned();
            let call = format!("{call}{}),\n", serde_json::to_string(&key).unwrap());
            assert!(source.contains(&call), "{project}: {call} in\n{source}");
        }
        for left in [
            "() => require(\"missing\"),",
            "() => require(\"node:fs\"),",
            "() => require(\"events\"),",
            "() => require.resolve(\"listed/x.node\"),",
            "(require) => require(\"listed/x.node\"),",
            // A call before the declaration throws.
            "() => require(request),",
        ] {
            assert!(source.contains(left), "{project}: {left} in\n{source}");
        }

        render_with(&root, &mut ctx);
        for file in ["listed/index.cjs", "unlisted/package.json"] {
            let path = module(file).canonicalize().unwrap();
            assert!(ctx.native_modules.contains_key(&path), "{project}: {file}");
        }
    }
}
