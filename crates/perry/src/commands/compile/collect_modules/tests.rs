//! Tests for the dynamic-import glob expansion + module collection driver.
//! Split out of `collect_modules.rs` to keep that file under the file-size gate.

use super::{
    ModuleWalk, collect_js_module_imports, collect_modules, env_defines_for_lowering,
    expand_dynamic_import_glob, file_loader_import_sources, package_has_unsupported_node_addon,
    refuse_compile_package_native_addon,
};
use crate::OutputFormat;
use crate::commands::compile::{CompilationContext, DefineValue};
use crate::commands::progress::VerboseProgress;
use std::collections::{BTreeMap, HashSet};

#[test]
fn approved_node_addon_is_recorded_as_a_relocatable_graph_member() {
    let dir = tempfile::tempdir().expect("tempdir");
    let package = dir.path().join("node_modules/demo-addon");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"demo-addon","version":"1.2.3"}"#,
    )
    .unwrap();
    let addon = package.join("binding.node");
    std::fs::copy(std::env::current_exe().unwrap(), &addon).unwrap();
    let addon = addon.canonicalize().unwrap();

    let mut denied = CompilationContext::new(dir.path().to_path_buf());
    let error = ModuleWalk::run(&mut denied, |walk| {
        super::native_addon::collect_or_refuse_node_addon(walk, &addon, None)
    })
    .expect_err("unlisted addon must be denied");
    assert!(error.to_string().contains("perry.nativeAddons"));

    let mut allowed = CompilationContext::new(dir.path().to_path_buf());
    allowed
        .native_addon_packages
        .insert("demo-addon".to_string());
    assert!(
        ModuleWalk::run(&mut allowed, |walk| {
            super::native_addon::collect_or_refuse_node_addon(walk, &addon, None)
        })
        .unwrap()
    );
    let record = allowed
        .native_addons
        .get("demo-addon/binding.node")
        .expect("recorded logical addon");
    assert_eq!(record.package, "demo-addon");
    assert_eq!(record.version, "1.2.3");
    assert_eq!(record.entry_relative, std::path::Path::new("binding.node"));
    assert!(record.ship_package_payload);
}

#[test]
fn platform_payload_inherits_only_a_declared_wrapper_opt_in() {
    let dir = tempfile::tempdir().expect("tempdir");
    let modules = dir.path().join("node_modules");
    let wrapper = modules.join("@demo/addon");
    // Exercise a non-hoisted npm layout as well as the ordinary wrapper ->
    // optional platform dependency relationship.
    let payload = wrapper.join("node_modules/@demo/addon-win32-x64-msvc");
    std::fs::create_dir_all(&wrapper).unwrap();
    std::fs::create_dir_all(&payload).unwrap();
    std::fs::write(
        wrapper.join("package.json"),
        r#"{"name":"@demo/addon","optionalDependencies":{"@demo/addon-win32-x64-msvc":"1.0.0"}}"#,
    )
    .unwrap();
    std::fs::write(
        payload.join("package.json"),
        r#"{"name":"@demo/addon-win32-x64-msvc","version":"1.0.0"}"#,
    )
    .unwrap();
    let addon = payload.join("addon.node");
    std::fs::copy(std::env::current_exe().unwrap(), &addon).unwrap();
    let addon = addon.canonicalize().unwrap();

    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.native_addon_packages.insert("@demo/addon".to_string());
    assert!(
        ModuleWalk::run(&mut ctx, |walk| {
            super::native_addon::collect_or_refuse_node_addon(walk, &addon, None)
        })
        .unwrap()
    );
    let record = ctx
        .native_addons
        .get("@demo/addon-win32-x64-msvc/addon.node")
        .unwrap();
    assert_eq!(record.package, "@demo/addon");
}

/// `@img/sharp-win32-x64` is approved by its own name and exports the versions
/// that `sharp` reads by a computed name.
#[test]
fn an_approved_platform_package_gives_its_exported_json() {
    let dir = tempfile::tempdir().unwrap();
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    for (name, platform, taken) in [
        ("demo-win32-x64", r#""os":["win32"],"cpu":["x64"],"#, true),
        ("demo-x64", r#""cpu":["x64"],"#, true),
        ("demo", "", false),
    ] {
        let package = dir.path().join("node_modules").join(name);
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            package.join("package.json"),
            format!(
                r#"{{"name":"{name}",{platform}"exports":{{"./versions":"./versions.json","./demo.node":"./index.cjs"}}}}"#
            ),
        )
        .unwrap();
        for file in ["versions.json", "index.cjs"] {
            std::fs::write(package.join(file), "{}").unwrap();
        }
        ctx.native_addon_packages.insert(name.to_string());
        let index = package.join("index.cjs");
        let modules = ModuleWalk::run(&mut ctx, |walk| {
            anyhow::Ok(super::platform_package_modules(walk, &index))
        })
        .unwrap();
        let names: Vec<_> = modules
            .iter()
            .map(|file| file.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names.contains(&"versions.json"), taken, "{name}: {names:?}");
        assert!(names.contains(&"index.cjs"), "{name}: {names:?}");
    }
}

fn collect_entry(root: &std::path::Path, entry: &std::path::Path) -> anyhow::Result<()> {
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        entry,
        &mut ctx,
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
    .map(|_| ())
}

#[test]
fn missing_relative_namespace_import_reports_attempted_file_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("missing.ts");
    std::fs::write(
        &entry,
        "import * as bundle from \"./sub/absent.js\";\nconsole.log(bundle);\n",
    )
    .expect("write entry");

    let err = collect_entry(dir.path(), &entry)
        .expect_err("a namespace import of a missing relative module must fail");
    let message = err.to_string();
    let attempted = dir.path().join("sub").join("absent.js");

    assert!(
        message.contains("relative namespace import"),
        "got: {message}"
    );
    assert!(
        message.contains(&attempted.display().to_string()),
        "diagnostic must include the attempted absolute path; got: {message}"
    );
    assert!(
        message.contains("module file was not found"),
        "got: {message}"
    );
    assert!(message.contains("build step"), "got: {message}");
    assert!(!message.contains("compilePackages"), "got: {message}");
    assert!(!message.contains("stdlib bindings"), "got: {message}");
    assert!(!message.contains("named imports"), "got: {message}");
}

#[test]
fn missing_bare_namespace_import_keeps_binding_guidance() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("missing.ts");
    std::fs::write(
        &entry,
        "import * as bundle from \"package-that-does-not-exist\";\nconsole.log(bundle);\n",
    )
    .expect("write entry");

    let err = collect_entry(dir.path(), &entry)
        .expect_err("a namespace import of a missing bare package must fail");
    let message = err.to_string();

    assert!(message.contains("no stdlib bindings"), "got: {message}");
    assert!(message.contains("named imports"), "got: {message}");
    assert!(message.contains("perry.compilePackages"), "got: {message}");
    assert!(
        !message.contains("module file was not found"),
        "got: {message}"
    );
}

#[test]
fn env_defines_for_lowering_strips_prefix_and_maps_kinds() {
    // #5009: only `process.env.*` define keys are honored, the prefix is
    // stripped to the bare env var name, and each DefineValue kind maps to the
    // matching perry_hir::EnvDefine.
    let mut define = std::collections::HashMap::new();
    define.insert(
        "process.env.NODE_ENV".to_string(),
        DefineValue::Str("production".into()),
    );
    define.insert("process.env.DEBUG".to_string(), DefineValue::Bool(false));
    define.insert("process.env.LEVEL".to_string(), DefineValue::Number(3.0));
    define.insert("process.env.MISSING".to_string(), DefineValue::Null);
    // A non-`process.env.*` key is ignored (no other define namespace today).
    define.insert("__DEV__".to_string(), DefineValue::Bool(true));

    let mapped = env_defines_for_lowering(&define);
    assert_eq!(mapped.len(), 4, "the non-process.env key is dropped");
    assert!(!mapped.contains_key("__DEV__"));
    assert!(matches!(
        mapped.get("NODE_ENV"),
        Some(perry_hir::EnvDefine::Str(s)) if s == "production"
    ));
    assert!(matches!(
        mapped.get("DEBUG"),
        Some(perry_hir::EnvDefine::Bool(false))
    ));
    assert!(matches!(
        mapped.get("LEVEL"),
        Some(perry_hir::EnvDefine::Num(n)) if *n == 3.0
    ));
    assert!(matches!(
        mapped.get("MISSING"),
        Some(perry_hir::EnvDefine::Null)
    ));
}

#[test]
fn expands_directory_files_matching_suffix() {
    // #1674 sub-B: glob `./plugins/*.ts` against the importing module's dir.
    let base = std::env::temp_dir().join(format!("perry_glob_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let plugins = base.join("plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    std::fs::write(plugins.join("alpha.ts"), "export const x=1;").unwrap();
    std::fs::write(plugins.join("beta.ts"), "export const x=2;").unwrap();
    std::fs::write(plugins.join("notes.md"), "ignored: wrong suffix").unwrap();
    let importing = base.join("main.ts");
    std::fs::write(&importing, "").unwrap();

    let got =
        expand_dynamic_import_glob(importing.to_str().unwrap(), "./plugins/", ".ts", 64, false);
    assert_eq!(
        got.specifiers,
        vec![
            "./plugins/alpha.ts".to_string(),
            "./plugins/beta.ts".to_string()
        ]
    );

    // A directory with no matches yields nothing (→ rejected promise).
    let none =
        expand_dynamic_import_glob(importing.to_str().unwrap(), "./plugins/", ".mjs", 64, false);
    assert!(none.specifiers.is_empty());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn require_glob_spells_files_and_directories_like_node() {
    let base = std::env::temp_dir().join(format!("perry_require_glob_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("lib/dir")).unwrap();
    std::fs::create_dir_all(base.join("lib/empty")).unwrap();
    std::fs::write(base.join("lib/a.js"), "").unwrap();
    std::fs::write(base.join("lib/b.json"), "").unwrap();
    std::fs::write(base.join("lib/LICENSE"), "").unwrap();
    std::fs::write(base.join("lib/dir/index.js"), "").unwrap();
    let importing = base.join("main.js");
    std::fs::write(&importing, "").unwrap();
    let importing = importing.to_str().unwrap();

    let got = expand_dynamic_import_glob(importing, "./lib/", "", 64, true);
    assert_eq!(
        got.specifiers,
        [
            "./lib/LICENSE",
            "./lib/a",
            "./lib/a.js",
            "./lib/b",
            "./lib/b.json",
            "./lib/dir"
        ]
    );
    // Four files and the directory with an index; the empty directory is not a module.
    assert_eq!(got.entries, 4);
    assert_eq!(got.files.len(), 3);

    // `import()` takes the file name exactly: no extension probing, no directories.
    let got = expand_dynamic_import_glob(importing, "./lib/", "", 64, false);
    assert_eq!(
        got.specifiers,
        ["./lib/LICENSE", "./lib/a.js", "./lib/b.json"]
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn dependency_is_transformed_before_importer_for_cross_module_inline() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let dep = root.join("dep.ts");
    let entry = root.join("entry.ts");

    std::fs::write(
        &dep,
        r#"
export class Dep {
  marker(): number {
return 424242;
  }
}
"#,
    )
    .expect("write dep");
    std::fs::write(
        &entry,
        r#"
import { Dep } from "./dep";

const dep = new Dep();
const got = dep.marker();
console.log(got);
"#,
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect modules");

    let entry_hir = ctx
        .native_modules
        .get(&entry.canonicalize().unwrap())
        .expect("entry module collected");
    let entry_debug = format!("{entry_hir:?}");

    assert!(
        entry_debug.contains("424242"),
        "entry HIR should contain the dependency method literal after cross-module inlining:\n{entry_debug}"
    );
}

#[test]
fn fs_promises_named_glob_in_class_enables_regex_engine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("entry.ts");
    std::fs::write(
        &entry,
        r#"
import { glob as findFiles } from "node:fs/promises";
class Scanner {
  static scan() {
    return findFiles("**/*.ts");
  }
}
const iterator = Scanner.scan();
void iterator;
"#,
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect modules");
    // Optional features are selected over the whole collected program, after
    // the CommonJS closed-world pass (run_pipeline), not per collected module.
    super::feature_detect::detect_program_optional_feature_usage(&mut ctx).unwrap();

    assert!(
        ctx.uses_regex,
        "aliased fs/promises.glob in a class body must retain the regex-backed glob engine"
    );
}

#[test]
fn unrelated_named_glob_does_not_enable_regex_engine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("entry.ts");
    std::fs::write(
        dir.path().join("util.ts"),
        r#"
export function glob(pattern: string): string {
  return pattern;
}
"#,
    )
    .expect("write dependency");
    std::fs::write(
        &entry,
        r#"
import { glob } from "./util";
const value = glob("not-a-runtime-glob");
void value;
"#,
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect modules");
    // Optional features are selected over the whole collected program, after
    // the CommonJS closed-world pass (run_pipeline), not per collected module.
    super::feature_detect::detect_program_optional_feature_usage(&mut ctx).unwrap();

    assert!(
        !ctx.uses_regex,
        "an unrelated external named glob binding must not retain the regex engine"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_entry_resolves_relative_imports_from_lexical_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let real_parent = root.join("real-parent");
    let alias_parent = root.join("alias-parent");
    let real_app = real_parent.join("app");
    let alias_app = alias_parent.join("app");
    let alias_outside = alias_parent.join("outside");
    let real_outside = real_parent.join("outside");

    std::fs::create_dir_all(&real_app).expect("mkdir real app");
    std::fs::create_dir_all(&alias_outside).expect("mkdir alias outside");
    std::fs::create_dir_all(&real_outside).expect("mkdir real outside");
    std::os::unix::fs::symlink(&real_app, &alias_app).expect("symlink app");

    let dep = alias_outside.join("dep.ts");
    let decoy_dep = real_outside.join("dep.ts");
    let child = alias_app.join("child.ts");
    let entry = alias_app.join("entry.ts");

    std::fs::write(
        &dep,
        r#"
export class ExternalCtor {
  value: string;
  constructor(value: string) {
    this.value = value;
  }
  marker(): string {
    return this.value;
  }
}
"#,
    )
    .expect("write dep");
    std::fs::write(
        &decoy_dep,
        r#"
export class ExternalCtor {
  value: string;
  constructor(value: string) {
    this.value = "decoy:" + value;
  }
  marker(): string {
    return this.value;
  }
}
"#,
    )
    .expect("write decoy dep");
    std::fs::write(
        &child,
        r#"
import { ExternalCtor } from "../outside/dep";

export function makeValue(): string {
  const value = new ExternalCtor("ready");
  return value.marker();
}
"#,
    )
    .expect("write child");
    std::fs::write(
        &entry,
        r#"
import { makeValue } from "./child";

console.log(makeValue());
"#,
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(alias_parent.to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect modules");

    let dep_canonical = dep.canonicalize().expect("canonical dep");
    let decoy_canonical = decoy_dep.canonicalize().expect("canonical decoy dep");
    assert!(
        ctx.native_modules.contains_key(&dep_canonical),
        "relative imports from a symlinked entry must resolve from the lexical path; collected modules: {:?}",
        ctx.native_modules.keys().collect::<Vec<_>>()
    );
    assert!(
        !ctx.native_modules.contains_key(&decoy_canonical),
        "source-visible lexical imports must win over the canonical sibling decoy; collected modules: {:?}",
        ctx.native_modules.keys().collect::<Vec<_>>()
    );
}

#[test]
fn js_import_scan_follows_bare_dot_and_dotdot_specifiers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let app = root.join("app");
    std::fs::create_dir_all(&app).expect("mkdir app");
    std::fs::write(root.join("index.js"), "export const parent = 1;\n").expect("write parent");
    std::fs::write(app.join("index.js"), "export const current = 1;\n").expect("write current");
    let child = app.join("child.js");
    std::fs::write(&child, "import '.';\nexport * from '..';\n").expect("write child");

    let imports = collect_js_module_imports(&child, "import '.';\nexport * from '..';\n");
    let collected = imports
        .into_iter()
        .map(|path| path.canonicalize().expect("canonical import"))
        .collect::<HashSet<_>>();

    assert!(collected.contains(&app.join("index.js").canonicalize().unwrap()));
    assert!(collected.contains(&root.join("index.js").canonicalize().unwrap()));
}

fn write_compile_package_fixture(
    root: &std::path::Path,
    package_name: &str,
    package_json_extra: &str,
) -> std::path::PathBuf {
    let package = root.join("node_modules").join(package_name);
    let lib = package.join("lib");
    std::fs::create_dir_all(&lib).expect("create package lib");
    let package_json = format!(
        r#"{{
  "name": "{package_name}",
  "version": "1.0.0",
  "main": "./lib/index.js"{package_json_extra}
}}"#
    );
    std::fs::write(package.join("package.json"), package_json).expect("write package json");
    std::fs::write(
        lib.join("index.js"),
        r#"
exports.value = 42;
"#,
    )
    .expect("write package entry");

    let entry = root.join("entry.ts");
    std::fs::write(
        &entry,
        format!(
            r#"
import * as pkg from "{package_name}";
console.log(typeof pkg);
"#
        ),
    )
    .expect("write entry");
    entry
}

fn collect_compile_package(
    root: &std::path::Path,
    entry: &std::path::Path,
    package_name: &str,
) -> anyhow::Result<()> {
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.compile_packages.insert(package_name.to_string());
    ctx.allow_native_library.push(package_name.to_string());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        entry,
        &mut ctx,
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
    .map(|_| ())
}

fn collect_with_package_policy(
    root: &std::path::Path,
    entry: &std::path::Path,
    compile_packages: &[&str],
    allow_compile_packages: &[&str],
) -> anyhow::Result<CompilationContext> {
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.compile_packages
        .extend(compile_packages.iter().map(|name| (*name).to_string()));
    ctx.allow_compile_packages.extend(
        allow_compile_packages
            .iter()
            .map(|name| (*name).to_string()),
    );
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        entry,
        &mut ctx,
        &mut visited,
        super::WalkMode {
            format: OutputFormat::Text,
            target: None,
            class_ids: &class_ids,
            skip_transforms: false,
            progress: &progress,
        },
        None,
    )?;
    Ok(ctx)
}

#[test]
fn statically_reachable_trusted_js_package_is_aot_compiled_without_route_entry() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let entry = write_compile_package_fixture(
        root,
        "reachable-js",
        r#",
  "exports": {
    ".": {
      "node": "./lib/index.js",
      "default": "./lib/browser.js"
    }
  }"#,
    );
    let package = root.join("node_modules/reachable-js/lib");
    let package_entry = package.join("index.js");
    let helper = package.join("helper.cjs");
    let browser_decoy = package.join("browser.js");
    std::fs::write(&helper, "exports.value = 42;\n").expect("write CJS helper");
    std::fs::write(&browser_decoy, "throw new Error('wrong condition');\n")
        .expect("write condition decoy");
    std::fs::write(
        &package_entry,
        "exports.value = require('./helper.cjs').value;\n",
    )
    .expect("write package entry");

    // Model a host that retains a small explicit compilePackages list while
    // trusting the reachable dependency graph. The wildcard allow must apply to
    // routing: reachable-js is compiled, not placed in js_modules.
    let ctx = collect_with_package_policy(root, &entry, &["some-eager-package"], &["*"])
        .expect("collect trusted reachable JS");
    let canonical_entry = package_entry.canonicalize().unwrap();
    let canonical_helper = helper.canonicalize().unwrap();
    let canonical_browser_decoy = browser_decoy.canonicalize().unwrap();

    assert!(ctx.aot_discovered_modules.contains(&canonical_entry));
    assert!(ctx.aot_discovered_modules.contains(&canonical_helper));
    assert!(ctx.native_modules.contains_key(&canonical_entry));
    assert!(ctx.native_modules.contains_key(&canonical_helper));
    assert!(!ctx.native_modules.contains_key(&canonical_browser_decoy));
    assert!(ctx.js_modules.is_empty());
}

#[test]
fn statically_reachable_untrusted_js_package_keeps_runtime_refusal_routing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let entry = write_compile_package_fixture(root, "untrusted-js", "");
    let package_entry = root.join("node_modules/untrusted-js/lib/index.js");

    let ctx = collect_with_package_policy(root, &entry, &["trusted-only"], &["trusted-only"])
        .expect("collect graph through the refusal classification");
    let canonical_entry = package_entry.canonicalize().unwrap();

    assert!(!ctx.aot_discovered_modules.contains(&canonical_entry));
    assert!(!ctx.native_modules.contains_key(&canonical_entry));
    assert!(
        ctx.js_modules
            .contains_key(&canonical_entry.to_string_lossy().to_string())
    );
}

fn guard_compile_package(
    root: &std::path::Path,
    package_name: &str,
    entry: &std::path::Path,
) -> anyhow::Result<()> {
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.compile_packages.insert(package_name.to_string());
    ctx.compile_package_dirs.insert(
        root.join("node_modules")
            .join(package_name)
            .canonicalize()
            .expect("package root"),
    );
    ModuleWalk::run(&mut ctx, |walk| {
        refuse_compile_package_native_addon(walk, entry, None)
    })
}

fn assert_compile_package_native_addon_rejected(
    marker_setup: impl FnOnce(&std::path::Path),
    expected_marker: &str,
) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let entry = write_compile_package_fixture(root, "node-pty", "");
    let package = root.join("node_modules/node-pty");
    marker_setup(&package);

    let err = collect_compile_package(root, &entry, "node-pty")
        .expect_err("node native addon packages should not enter compilePackages");
    let message = err.to_string();
    assert!(message.contains("node-pty"), "got: {message}");
    assert!(message.contains("Node native addon"), "got: {message}");
    assert!(message.contains(expected_marker), "got: {message}");
    assert!(message.contains("perry.compilePackages"), "got: {message}");
    assert!(
        message.contains(r#""nativeAddons": ["node-pty"]"#),
        "got: {message}"
    );
}

#[test]
fn compile_package_with_binding_gyp_is_rejected() {
    assert_compile_package_native_addon_rejected(
        |package| {
            std::fs::write(package.join("binding.gyp"), "{}\n").expect("write binding.gyp");
        },
        "binding.gyp",
    );
}

#[test]
fn file_loader_import_registers_binary_asset_without_utf8_decoding() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let asset = root.join("tone.mp3");
    let entry = root.join("entry.ts");
    std::fs::write(&asset, [0xff, 0xfb, 0x90, 0x64, 0x00]).expect("write binary asset");
    std::fs::write(
        &entry,
        r#"
import tone from "./tone.mp3" with { type: "file" };
console.log(tone);
"#,
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect modules");

    let canonical_asset = asset.canonicalize().unwrap();
    let (name, path) = ctx.embedded_assets.first().expect("registered file asset");
    assert_eq!(path, &canonical_asset);
    assert!(name.starts_with("__perry_imports/"));
    assert!(name.ends_with("/tone.mp3"));
    assert!(ctx.native_modules.contains_key(&canonical_asset));
}

fn assert_dynamic_asset_import(source: &str, filename: &str, bytes: &[u8]) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let asset = root.join(filename);
    let entry = root.join("entry.ts");
    std::fs::write(&asset, bytes).expect("write asset");
    std::fs::write(&entry, source).expect("write entry");

    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect modules");

    let canonical_asset = asset.canonicalize().unwrap();
    assert!(ctx.file_loader_asset_paths.contains(&canonical_asset));
    assert!(
        ctx.embedded_assets
            .iter()
            .any(|(name, path)| path == &canonical_asset && name.ends_with(filename))
    );
    assert!(ctx.native_modules.contains_key(&canonical_asset));
}

#[test]
fn invalid_wtf8_static_asset_specifier_is_not_collected_as_empty() {
    let module = perry_parser::parse_typescript(
        r#"import asset from "\uD800" with { type: "file" };"#,
        "entry.ts",
    )
    .expect("lone surrogate import source is valid JavaScript syntax");
    assert!(file_loader_import_sources(&module).is_empty());
}

#[test]
fn dynamic_wasm_import_attribute_returns_embedded_path() {
    assert_dynamic_asset_import(
        r#"
export async function load() {
  return import("./tree-sitter.wasm", { with: { type: "wasm" } });
}
"#,
        "tree-sitter.wasm",
        &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00],
    );
}

#[test]
fn dynamic_file_import_attribute_handles_tree_sitter_queries() {
    assert_dynamic_asset_import(
        r#"
export async function load() {
  return import("./highlights.scm", { with: { type: "file" } });
}
"#,
        "highlights.scm",
        b"(comment) @comment\n",
    );
}

#[test]
fn missing_relative_reexport_fails_at_collection() {
    // TypeScript's `_namespaces/ts.ts` re-exports the build-generated
    // `diagnosticInformationMap.generated.js`. With the file absent, dropping
    // the edge left `Diagnostics` as an undefined symbol at link time.
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let entry = root.join("entry.ts");
    std::fs::write(
        &entry,
        "export * from \"./missing.generated.js\";\nexport const ok = 1;\n",
    )
    .expect("write entry");
    // A `.d.ts`-only target is type-only and still compiles.
    std::fs::write(root.join("types.d.ts"), "export type T = number;\n").expect("write d.ts");
    let typed = root.join("typed.ts");
    std::fs::write(
        &typed,
        "export * from \"./types.js\";\nexport const ok = 1;\n",
    )
    .expect("write typed");

    let collect = |path: &std::path::Path| {
        let mut ctx = CompilationContext::new(root.to_path_buf());
        ctx.entry_canonical = Some(path.canonicalize().unwrap());
        let mut visited = HashSet::new();
        let class_ids = perry_hir::ClassIds::sequential(1);
        let progress = VerboseProgress::new(OutputFormat::Json, 0);
        collect_modules(
            path,
            &mut ctx,
            &mut visited,
            super::WalkMode {
                format: OutputFormat::Json,
                target: None,
                class_ids: &class_ids,
                skip_transforms: false,
                progress: &progress,
            },
            None,
        )
        .map(|_| ())
    };
    let error = collect(&entry).unwrap_err().to_string();
    assert!(error.contains("Could not resolve re-export"), "{error}");
    assert!(error.contains("missing.generated.js"), "{error}");
    assert!(error.contains("generated module"), "{error}");
    collect(&typed).expect("a .d.ts-only re-export is type-only");
}

#[test]
fn an_import_of_a_removed_module_says_so() {
    let ads = "was removed because it never showed ads";
    let pdf = "was removed from Perry. Use the npm package `pdf-lib` or `pdfkit` instead";
    for (source, why) in [
        (
            "import { js_ads_banner_create } from \"perry/ads\";\njs_ads_banner_create(\"a\", \"banner\");\n",
            ads,
        ),
        (
            "import * as ads from \"perry/ads\";\nconsole.log(ads);\n",
            ads,
        ),
        ("export * from \"perry/ads\";\n", ads),
        ("export * as ads from \"perry/ads\";\n", ads),
        ("export { js_ads_banner_create } from \"perry/ads\";\n", ads),
        ("export { createPdf } from \"@perryts/pdf\";\n", pdf),
        (
            "import { AdBanner } from \"perry/ui\";\nAdBanner(\"a\", \"banner\");\n",
            ads,
        ),
        (
            "import { createPdf } from \"@perryts/pdf\";\ncreatePdf({});\n",
            pdf,
        ),
        (
            "import * as pdf from \"@perryts/pdf\";\nconsole.log(pdf);\n",
            pdf,
        ),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = dir.path().join("entry.ts");
        std::fs::write(&entry, source).expect("write entry");
        let mut ctx = CompilationContext::new(dir.path().to_path_buf());
        ctx.entry_canonical = Some(entry.canonicalize().unwrap());
        let error = collect_modules(
            &entry,
            &mut ctx,
            &mut HashSet::new(),
            super::WalkMode {
                format: OutputFormat::Json,
                target: None,
                class_ids: &perry_hir::ClassIds::sequential(1),
                skip_transforms: false,
                progress: &VerboseProgress::new(OutputFormat::Json, 0),
            },
            None,
        )
        .unwrap_err();
        let error = format!("{error:#}");
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn an_installed_package_with_the_name_of_a_removed_module_is_compiled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/@perryts/pdf");
    std::fs::create_dir_all(&package).expect("package dir");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@perryts/pdf","version":"1.0.0","type":"module","main":"index.js"}"#,
    )
    .expect("write package.json");
    std::fs::write(
        package.join("index.js"),
        "export const createPdf = () => 1;\n",
    )
    .expect("write package");
    let entry = root.join("entry.ts");
    std::fs::write(
        &entry,
        "import { createPdf } from \"@perryts/pdf\";\nexport * from \"@perryts/pdf\";\ncreatePdf();\n",
    )
    .expect("write entry");
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    ctx.compile_packages.insert("@perryts/pdf".to_string());
    collect_modules(
        &entry,
        &mut ctx,
        &mut HashSet::new(),
        super::WalkMode {
            format: OutputFormat::Json,
            target: None,
            class_ids: &perry_hir::ClassIds::sequential(1),
            skip_transforms: false,
            progress: &VerboseProgress::new(OutputFormat::Json, 0),
        },
        None,
    )
    .expect("the installed package answers the import");
    let compiled = package.join("index.js").canonicalize().unwrap();
    assert!(ctx.native_modules.contains_key(&compiled));
}

#[test]
fn missing_generated_module_fails_with_preparation_remediation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let entry = root.join("entry.ts");
    std::fs::write(
        &entry,
        r#"
export async function load() {
  return import("opencode-web-ui.gen.ts");
}
"#,
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Json, 0);
    let error = collect_modules(
        &entry,
        &mut ctx,
        &mut visited,
        super::WalkMode {
            format: OutputFormat::Json,
            target: None,
            class_ids: &class_ids,
            skip_transforms: false,
            progress: &progress,
        },
        None,
    )
    .unwrap_err()
    .to_string();

    assert!(
        error.contains("Could not resolve generated module"),
        "{error}"
    );
    assert!(error.contains("upstream preparation command"), "{error}");
    assert!(error.contains("--asset-module"), "{error}");
    assert!(error.contains("perry.codegen"), "{error}");
}

#[test]
fn wildcard_preflight_skips_node_native_addon_package() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_compile_package_fixture(root, "optional-accelerator", "");
    let package = root.join("node_modules/optional-accelerator");
    std::fs::write(package.join("binding.gyp"), "{}\n").expect("write binding.gyp");

    assert!(package_has_unsupported_node_addon(&package));
}

#[test]
fn static_pure_js_subpath_of_auto_skipped_native_addon_is_aot_compiled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package = root.join("node_modules/native-with-wrapper");
    std::fs::create_dir_all(&package).expect("create package");
    std::fs::write(
        package.join("package.json"),
        r#"{
  "name": "native-with-wrapper",
  "version": "1.0.0",
  "type": "module",
  "exports": { "./wrapper": "./wrapper.js" }
}"#,
    )
    .expect("write package json");
    std::fs::write(package.join("binding.gyp"), "{}\n").expect("write binding.gyp");
    let wrapper = package.join("wrapper.js");
    std::fs::write(
        &wrapper,
        "export function createWrapper(binding) { return binding; }\n",
    )
    .expect("write wrapper");
    let entry = root.join("entry.ts");
    std::fs::write(
        &entry,
        r#"
import { createWrapper } from "native-with-wrapper/wrapper";
console.log(createWrapper({ ok: true }).ok);
"#,
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.auto_skipped_node_addon_packages
        .insert("native-with-wrapper".to_string());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect pure wrapper subpath");

    let canonical_wrapper = wrapper.canonicalize().unwrap();
    assert!(ctx.aot_discovered_modules.contains(&canonical_wrapper));
    assert!(ctx.native_modules.contains_key(&canonical_wrapper));
    assert!(ctx.js_modules.is_empty());
}

#[test]
fn compile_package_with_prebuilds_dir_is_rejected() {
    assert_compile_package_native_addon_rejected(
        |package| {
            std::fs::create_dir_all(package.join("prebuilds/win32-x64")).expect("create prebuilds");
        },
        "prebuilds/",
    );
}

#[test]
fn compile_package_with_node_file_is_rejected() {
    assert_compile_package_native_addon_rejected(
        |package| {
            let dir = package.join("build/Release");
            std::fs::create_dir_all(&dir).expect("create build dir");
            std::fs::write(dir.join("addon.node"), b"not a real addon")
                .expect("write addon marker");
        },
        "*.node",
    );
}

#[test]
fn external_compile_package_root_still_gets_native_addon_preflight() {
    let dir = tempfile::tempdir().expect("tempdir");
    let host = dir.path().join("host");
    let package = dir.path().join("linked-addon");
    std::fs::create_dir_all(&host).expect("host directory");
    std::fs::create_dir_all(&package).expect("linked package directory");
    std::fs::write(package.join("package.json"), r#"{"name":"linked-addon"}"#)
        .expect("linked package manifest");
    std::fs::write(package.join("binding.gyp"), "{}\n").expect("native addon marker");
    let entry = package.join("index.js");
    std::fs::write(&entry, "module.exports = 1\n").expect("linked package entry");

    let mut ctx = CompilationContext::new(host);
    ctx.compile_package_dirs
        .insert(package.canonicalize().expect("canonical linked package"));
    let error = ModuleWalk::run(&mut ctx, |walk| {
        refuse_compile_package_native_addon(
            walk,
            &entry.canonicalize().expect("canonical linked entry"),
            None,
        )
    })
    .expect_err("an external file: dependency must retain package-wide preflight");
    assert!(error.to_string().contains("binding.gyp"), "{error}");
}

/// `argon2` loads its addon by a computed name: no edge of the graph leads to a
/// `.node` file, so the import itself is refused.
#[test]
fn an_import_of_a_package_with_an_unapproved_addon_stops_the_build() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_compile_package_fixture(root, "argon2", "");
    write_compile_package_fixture(root, "optional-user", "");
    let consumer = root.join("node_modules/optional-user/lib/index.js");
    std::fs::write(
        &consumer,
        "try { module.exports = require('argon2') } catch { module.exports = null }\n",
    )
    .expect("write consumer");
    let build = |source: &str, approved: bool, target: Option<&str>| {
        let entry = root.join("entry.ts");
        std::fs::write(&entry, source).expect("write entry");
        let mut ctx = CompilationContext::new(root.to_path_buf());
        ctx.entry_canonical = Some(entry.canonicalize().unwrap());
        for package in ["argon2", "optional-user"] {
            ctx.compile_packages.insert(package.to_string());
            ctx.allow_compile_packages.push(package.to_string());
        }
        if approved {
            ctx.native_addon_packages.insert("argon2".to_string());
        }
        collect_modules(
            &entry,
            &mut ctx,
            &mut HashSet::new(),
            super::WalkMode {
                format: OutputFormat::Text,
                target,
                class_ids: &perry_hir::ClassIds::sequential(1),
                skip_transforms: false,
                progress: &VerboseProgress::new(OutputFormat::Text, 0),
            },
            None,
        )
        .map(drop)
        .map_err(|error| error.to_string())
    };
    let import = "import argon2 from 'argon2'; console.log(argon2);";
    let error = build(import, false, None).expect_err("not approved");
    assert!(error.contains(r#""nativeAddons": ["argon2"]"#), "{error}");
    for export in [
        "export { default } from 'argon2';",
        "export * from 'argon2';",
        "export * as a from 'argon2';",
    ] {
        let error = build(export, false, None).expect_err(export);
        assert!(error.contains(r#""nativeAddons": ["argon2"]"#), "{error}");
        build(export, true, None).expect("approved");
    }
    let error = build(import, false, Some("ios")).expect_err("no addon on a phone");
    assert_eq!(error.lines().count(), 1, "{error}");
    assert!(error.contains("`ios` cannot load one"), "{error}");
    for target in ["web", "wasi", "wasip1"] {
        let error = build(import, false, Some(target)).expect_err("no `.node` file in WebAssembly");
        assert_eq!(error.lines().count(), 1, "{error}");
        assert!(
            error.contains("for the web or WASI, cannot load"),
            "{error}"
        );
    }
    build(import, true, None).expect("approved");
    build("import 'optional-user';", false, None).expect("the package catches it");
    std::fs::write(&consumer, "module.exports = require('argon2')\n").expect("write consumer");
    let error = build("import 'optional-user';", false, None).expect_err("it always loads");
    assert!(error.contains(r#""nativeAddons": ["argon2"]"#), "{error}");
}

#[test]
fn compile_package_with_node_directory_is_allowed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_compile_package_fixture(root, "directory-node", "");
    let package = root.join("node_modules/directory-node");
    std::fs::create_dir_all(package.join("build/not-an-addon.node")).expect("create .node dir");
    let entry = package
        .join("lib/index.js")
        .canonicalize()
        .expect("entry path");

    guard_compile_package(root, "directory-node", &entry)
        .expect(".node directories should not be treated as native addon files");
}

#[test]
fn compile_package_with_gypfile_package_json_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let entry = write_compile_package_fixture(
        root,
        "nativeish",
        r#",
  "gypfile": true"#,
    );

    let err = collect_compile_package(root, &entry, "nativeish")
        .expect_err("gypfile packages should not enter compilePackages");
    let message = err.to_string();
    assert!(message.contains("nativeish"), "got: {message}");
    assert!(message.contains("package.json gypfile"), "got: {message}");
    assert!(message.contains("perry.nativeAddons"), "got: {message}");
}

#[test]
fn compile_package_with_gypfile_false_is_allowed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_compile_package_fixture(
        root,
        "not-gyp",
        r#",
  "gypfile": false"#,
    );
    let entry = root
        .join("node_modules/not-gyp/lib/index.js")
        .canonicalize()
        .expect("entry path");

    guard_compile_package(root, "not-gyp", &entry)
        .expect("gypfile false should not be treated as a native addon marker");
}

#[test]
fn compile_package_with_native_addon_loader_dependency_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let entry = write_compile_package_fixture(
        root,
        "loader-native",
        r#",
  "dependencies": {
    "node-gyp-build": "^4.8.0"
  }"#,
    );

    let err = collect_compile_package(root, &entry, "loader-native")
        .expect_err("node-gyp-build packages should not enter compilePackages");
    let message = err.to_string();
    assert!(message.contains("loader-native"), "got: {message}");
    assert!(
        message.contains("native addon loader dependency"),
        "got: {message}"
    );
    assert!(message.contains("perry.nativeAddons"), "got: {message}");
}

#[test]
fn compile_package_with_loader_dev_dependency_is_allowed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_compile_package_fixture(
        root,
        "loader-dev-only",
        r#",
  "devDependencies": {
    "bindings": "^1.5.0"
  }"#,
    );
    let entry = root
        .join("node_modules/loader-dev-only/lib/index.js")
        .canonicalize()
        .expect("entry path");

    guard_compile_package(root, "loader-dev-only", &entry)
        .expect("dev-only native addon loader dependencies should not be hard rejected");
}

#[test]
fn compile_package_nested_manifest_uses_compile_package_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_compile_package_fixture(root, "nested-native", "");
    let package = root.join("node_modules/nested-native");
    let nested = package.join("lib/esm");
    std::fs::create_dir_all(&nested).expect("nested dir");
    std::fs::write(nested.join("package.json"), r#"{ "type": "module" }"#)
        .expect("nested package json");
    std::fs::write(nested.join("index.js"), "export const value = 42;\n").expect("nested entry");
    std::fs::write(package.join("binding.gyp"), "{}\n").expect("write binding.gyp");
    let entry = nested.join("index.js").canonicalize().expect("entry path");

    let err = guard_compile_package(root, "nested-native", &entry)
        .expect_err("root native marker should be detected past nested package.json");
    let message = err.to_string();
    assert!(message.contains("nested-native"), "got: {message}");
    assert!(message.contains("binding.gyp"), "got: {message}");
}

#[test]
fn normal_compile_package_without_native_addon_is_allowed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_compile_package_fixture(root, "pure-js", "");
    let entry = root
        .join("node_modules/pure-js/lib/index.js")
        .canonicalize()
        .expect("entry path");

    guard_compile_package(root, "pure-js", &entry).expect("pure JS package should not be rejected");
}

#[test]
fn perry_native_library_package_is_not_rejected_by_node_addon_guard() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_compile_package_fixture(
        root,
        "native-lib",
        r#",
  "perry": {
    "nativeLibrary": {
      "abiVersion": "0.5",
      "functions": [
        { "name": "js_native_lib_value", "params": [], "returns": "number" }
      ]
    }
  }"#,
    );
    let package = root.join("node_modules/native-lib");
    std::fs::write(package.join("binding.gyp"), "{}\n").expect("write binding.gyp");
    let entry = package
        .join("lib/index.js")
        .canonicalize()
        .expect("entry path");

    guard_compile_package(root, "native-lib", &entry)
        .expect("perry.nativeLibrary package should not be rejected by the Node addon guard");
}

#[cfg(unix)]
#[test]
fn bun_compile_package_js_esm_realpath_parses_as_module() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let node_modules = root.join("node_modules");
    let glob_pkg = node_modules.join(".bun/glob@13.0.5/node_modules/glob");
    let esm_dir = glob_pkg.join("dist/esm");
    std::fs::create_dir_all(&esm_dir).expect("create glob esm dir");
    std::fs::write(
        glob_pkg.join("package.json"),
        r#"{
  "name": "glob",
  "version": "13.0.5",
  "type": "module",
  "exports": {
".": {
  "import": {
    "default": "./dist/esm/index.min.js"
  },
  "require": {
    "default": "./dist/commonjs/index.min.js"
  }
}
  },
  "module": "./dist/esm/index.min.js",
  "main": "./dist/commonjs/index.min.js"
}"#,
    )
    .expect("write package json");
    std::fs::write(esm_dir.join("package.json"), r#"{ "type": "module" }"#)
        .expect("write esm package json");
    std::fs::write(esm_dir.join("dep.js"), "export const dep=41;\n").expect("write dep");
    std::fs::write(
        esm_dir.join("index.min.js"),
        r#"import{dep}from"./dep.js";const value=dep+1;export{value};"#,
    )
    .expect("write index");

    std::os::unix::fs::symlink(
        ".bun/glob@13.0.5/node_modules/glob",
        node_modules.join("glob"),
    )
    .expect("symlink glob");

    let entry = root.join("entry.ts");
    std::fs::write(
        &entry,
        r#"
import { value } from "glob";
console.log(value);
"#,
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.compile_packages.insert("glob".to_string());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);

    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect modules");

    let canonical_index = esm_dir.join("index.min.js").canonicalize().unwrap();
    let canonical_dep = esm_dir.join("dep.js").canonicalize().unwrap();
    assert!(
        ctx.native_modules.contains_key(&canonical_index),
        "glob ESM entry should be compiled natively from Bun realpath"
    );
    assert!(
        ctx.native_modules.contains_key(&canonical_dep),
        "glob ESM dependency should be compiled natively from Bun realpath"
    );
    assert!(
        ctx.js_modules.is_empty(),
        "compilePackages ESM files should not route through JS runtime"
    );
}

#[test]
fn generated_native_namespaces_compile_without_package_opt_ins() {
    for source in [
        "async function main() { const util = await import('node:util'); console.log(util.format('%s', 'ok')); } main();",
        "import * as util from 'node:util'; console.log(util['format']('%s', 'ok'));",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("main.ts");
        let cache = dir.path().join("node_modules/.cache/perry");
        std::fs::create_dir_all(&cache).unwrap();
        let cache = cache.canonicalize().unwrap();
        std::fs::write(&entry, source).unwrap();
        let ctx = collect_with_package_policy(&cache, &entry, &[], &[]).unwrap();
        assert!(
            ctx.js_runtime_importers.is_empty(),
            "{:?}",
            ctx.js_runtime_importers
        );
        assert!(
            ctx.native_modules
                .keys()
                .any(|path| path.starts_with(&cache))
        );
        let generated = ctx
            .native_modules
            .iter()
            .find(|(path, _)| path.starts_with(&cache))
            .unwrap()
            .1;
        assert!(generated.imports.iter().any(|import| {
            import.is_native && matches!(import.source.as_str(), "util" | "node:util")
        }));
    }
}

#[test]
fn package_aliases_apply_to_every_reexport_form() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let package_entry = |name: &str| {
        let package = root.join("node_modules").join(name);
        std::fs::create_dir_all(&package).expect("create package");
        std::fs::write(
            package.join("package.json"),
            format!(r#"{{"name":"{name}","version":"1.0.0","main":"./index.js"}}"#),
        )
        .expect("write package json");
        let index = package.join("index.js");
        std::fs::write(&index, "exports.x = 1;\n").expect("write package entry");
        index.canonicalize().unwrap()
    };
    let unaliased: Vec<_> = ["from-all", "from-named", "from-ns"]
        .into_iter()
        .map(package_entry)
        .collect();
    let aliased: Vec<_> = ["to-all", "to-named", "to-ns"]
        .into_iter()
        .map(package_entry)
        .collect();
    let untouched = package_entry("plain");

    let entry = root.join("entry.ts");
    std::fs::write(
        &entry,
        "export * from \"from-all\";\n\
         export { x } from \"from-named\";\n\
         export * as ns from \"from-ns\";\n\
         export { x as plain } from \"plain\";\n",
    )
    .expect("write entry");

    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.allow_compile_packages.push("*".to_string());
    for (from, to) in [
        ("from-all", "to-all"),
        ("from-named", "to-named"),
        ("from-ns", "to-ns"),
    ] {
        ctx.package_aliases.insert(from.to_string(), to.to_string());
    }
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    collect_modules(
        &entry,
        &mut ctx,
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
    .expect("collect re-exports through aliased packages");

    let collected = |path: &std::path::PathBuf| {
        ctx.native_modules.contains_key(path)
            || ctx.js_modules.values().any(|module| &module.path == path)
    };
    for path in &aliased {
        assert!(collected(path), "aliased target not collected: {path:?}");
    }
    for path in &unaliased {
        assert!(!collected(path), "unaliased package collected: {path:?}");
    }
    assert!(collected(&untouched), "non-aliased re-export source lost");
    let module = &ctx.native_modules[&entry.canonicalize().unwrap()];
    for (source, kind) in [("to-all", 0), ("to-named", 1), ("to-ns", 2), ("plain", 1)] {
        assert!(
            module.exports.iter().any(|export| match export {
                perry_hir::Export::ExportAll { source: actual } => kind == 0 && actual == source,
                perry_hir::Export::ReExport { source: actual, .. } => kind == 1 && actual == source,
                perry_hir::Export::NamespaceReExport { source: actual, .. } =>
                    kind == 2 && actual == source,
                _ => false,
            }),
            "stored export source missing: {source}"
        );
    }
}

/// The specifiers of the module's requests, none of them an `import defer`.
fn requested(module: &perry_hir::Module) -> Vec<&str> {
    let requests = module.requested_modules.iter();
    requests
        .inspect(|request| assert!(!request.deferred))
        .map(|request| request.specifier.as_str())
        .collect()
}

#[test]
fn package_aliases_preserve_reexport_initialization_order() {
    for aliased in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let target = if aliased {
            root.join("node_modules/to/index.js")
        } else {
            root.join("a.ts")
        };
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        if aliased {
            std::fs::write(
                target.parent().unwrap().join("package.json"),
                r#"{"name":"to","main":"index.js","type":"module"}"#,
            )
            .unwrap();
            let original = root.join("node_modules/from");
            std::fs::create_dir_all(&original).unwrap();
            std::fs::write(
                original.join("package.json"),
                r#"{"name":"from","main":"index.js","type":"module"}"#,
            )
            .unwrap();
            std::fs::write(
                original.join("index.js"),
                "console.log('wrong'); export const x = 0;",
            )
            .unwrap();
        }
        std::fs::write(&target, "console.log('a'); export const x = 1;").unwrap();
        let b = root.join("b.ts");
        std::fs::write(&b, "console.log('b');").unwrap();
        let source = if aliased { "from" } else { "./a" };
        let hub = root.join("hub.ts");
        std::fs::write(
            &hub,
            format!("export * from \"{source}\";\nimport \"./b\";\nconsole.log('hub');"),
        )
        .unwrap();
        let entry = root.join("entry.ts");
        std::fs::write(&entry, "import { x } from './hub'; console.log(x);").unwrap();
        let before: Vec<_> = [&target, &b, &hub, &entry]
            .into_iter()
            .map(|p| (p.clone(), std::fs::read(p).unwrap()))
            .collect();
        let mut ctx = CompilationContext::new(root.to_path_buf());
        ctx.allow_compile_packages.push("*".into());
        if aliased {
            ctx.package_aliases.insert("from".into(), "to".into());
        }
        ctx.entry_canonical = Some(entry.canonicalize().unwrap());
        let mut visited = HashSet::new();
        let class_ids = perry_hir::ClassIds::sequential(1);
        let progress = VerboseProgress::new(OutputFormat::Text, 0);
        collect_modules(
            &entry,
            &mut ctx,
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
        .unwrap();
        let hub_module = &ctx.native_modules[&hub.canonicalize().unwrap()];
        let expected = if aliased { "to" } else { "./a" };
        assert_eq!(requested(hub_module), [expected, "./b"]);
        assert!(hub_module.exports.iter().any(|e| matches!(
            e, perry_hir::Export::ExportAll { source } if source == expected
        )));
        let order = super::super::init_order::topo_sort_non_entry_modules(
            &ctx,
            &entry.canonicalize().unwrap(),
            OutputFormat::Text,
            0,
        );
        let position = |path: &std::path::Path| {
            let module = &ctx.native_modules[&path.canonicalize().unwrap()];
            order.iter().position(|name| name == &module.name).unwrap()
        };
        assert!(
            position(&target) < position(&b),
            "export must initialize before the later import"
        );
        assert!(position(&b) < position(&hub));
        for (path, bytes) in before {
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
    }
}

#[test]
fn package_aliases_keep_first_request_and_erase_type_only_requests() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let package = root.join("node_modules/to");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"to","main":"index.js","type":"module"}"#,
    )
    .unwrap();
    std::fs::write(
        package.join("index.js"),
        "console.log('target'); export const x = 1;",
    )
    .unwrap();
    let b = root.join("b.ts");
    std::fs::write(&b, "console.log('b');").unwrap();
    let entry = root.join("entry.ts");
    std::fs::write(
        &entry,
        "import 'from'; import './b'; import 'second'; import type { T } from 'types';",
    )
    .unwrap();
    let input = std::fs::read(&entry).unwrap();
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.allow_compile_packages.push("*".into());
    ctx.package_aliases.insert("from".into(), "to".into());
    ctx.package_aliases.insert("second".into(), "to".into());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    collect_modules(
        &entry,
        &mut ctx,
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
    .unwrap();
    let module = &ctx.native_modules[&entry.canonicalize().unwrap()];
    assert_eq!(requested(module), ["to", "./b"]);
    assert_eq!(
        module
            .imports
            .iter()
            .filter(|i| !i.type_only)
            .map(|i| i.source.as_str())
            .collect::<Vec<_>>(),
        ["to", "./b", "to"]
    );
    assert_eq!(std::fs::read(&entry).unwrap(), input);
}

fn package_aliases_collect_pruning_case(
    files: &[(&str, &str)],
    recollect: bool,
) -> (CompilationContext, tempfile::TempDir) {
    use clap::Parser;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut inputs = Vec::new();
    for (name, source) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, source).unwrap();
        inputs.push((path, source.as_bytes().to_vec()));
    }
    let entry = root.join("entry.ts");
    let mut ctx = CompilationContext::new(root.to_path_buf());
    ctx.allow_compile_packages.push("*".into());
    ctx.package_aliases.insert("from".into(), "to".into());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    let mut visited = HashSet::new();
    let class_ids = perry_hir::ClassIds::sequential(1);
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    let mut sources = super::PreparedSources::default();
    super::collect_modules_with_sources(
        &entry,
        &mut ctx,
        &mut visited,
        super::WalkMode {
            format: OutputFormat::Text,
            target: None,
            class_ids: &class_ids,
            skip_transforms: false,
            progress: &progress,
        },
        None,
        super::WalkSources::Keep(&mut sources),
    )
    .unwrap();
    if recollect {
        #[derive(Parser)]
        struct Args {
            #[command(flatten)]
            compile: super::super::CompileArgs,
        }
        let args =
            Args::try_parse_from([std::ffi::OsString::from("perry"), entry.into_os_string()])
                .unwrap();
        super::super::bootstrap::rerun_collect_with_class_field_types(
            &args.compile,
            &mut ctx,
            &mut visited,
            super::WalkMode {
                format: OutputFormat::Text,
                target: args.compile.target.as_deref(),
                class_ids: &class_ids,
                skip_transforms: false,
                progress: &progress,
            },
            None,
            sources,
        )
        .unwrap();
    }
    for (path, source) in inputs {
        assert_eq!(std::fs::read(path).unwrap(), source);
    }
    (ctx, dir)
}

#[test]
fn package_aliases_keep_transitive_star_exports_and_effectful_forwarding_dependencies() {
    for forwarded in [false, true] {
        let outer = if forwarded {
            "import { helper } from './pure.js'; export { helper }; export * from './inner.js';"
        } else {
            "export * from './inner.js';"
        };
        let entry = if forwarded {
            "import { a, helper } from './outer.js'; console.log(a, helper);"
        } else {
            "import { a } from './outer.js'; console.log(a);"
        };
        let (ctx, dir) = package_aliases_collect_pruning_case(
            &[
                ("entry.ts", entry),
                ("outer.js", outer),
                ("inner.js", "export * from 'from';"),
                ("pure.js", "export const helper = 'H';"),
                (
                    "node_modules/from/package.json",
                    r#"{"name":"from","main":"index.js","type":"module"}"#,
                ),
                ("node_modules/from/index.js", "export const b = 'wrong';"),
                (
                    "node_modules/to/package.json",
                    r#"{"name":"to","main":"index.js","type":"module"}"#,
                ),
                (
                    "node_modules/to/index.js",
                    "console.log('target'); export const a = 'A';",
                ),
            ],
            false,
        );
        let module =
            |path: &str| &ctx.native_modules[&dir.path().join(path).canonicalize().unwrap()];
        assert!(module("outer.js").exports.iter().any(|e| matches!(
            e, perry_hir::Export::ExportAll { source } if source == "./inner.js"
        )));
        assert!(module("inner.js").exports.iter().any(|e| matches!(
            e, perry_hir::Export::ExportAll { source } if source == "to"
        )));
        assert!(
            module("node_modules/to/index.js")
                .exports
                .iter()
                .any(|e| matches!(
                    e, perry_hir::Export::Named { exported, .. } if exported == "a"
                ))
        );
        if forwarded {
            assert!(
                module("outer.js")
                    .imports
                    .iter()
                    .any(|i| i.source == "./pure.js")
            );
        }
    }
}

#[test]
fn package_aliases_propagate_reexport_demand_through_the_second_walk() {
    let (ctx, dir) = package_aliases_collect_pruning_case(
        &[
            (
                "entry.ts",
                "import { a } from './hub.js'; import { b } from 'to'; console.log(a, b);",
            ),
            ("hub.js", "export { a } from 'from';"),
            (
                "node_modules/to/package.json",
                r#"{"name":"to","main":"index.js","type":"module"}"#,
            ),
            (
                "node_modules/to/index.js",
                "export const a = 'A'; export const b = 'B'; export const unused = 'U';",
            ),
        ],
        true,
    );
    assert!(!dir.path().join("node_modules/from").exists());
    let target = &ctx.native_modules[&dir
        .path()
        .join("node_modules/to/index.js")
        .canonicalize()
        .unwrap()];
    let exports: HashSet<_> = target
        .exports
        .iter()
        .filter_map(|e| match e {
            perry_hir::Export::Named { exported, .. } => Some(exported.as_str()),
            _ => None,
        })
        .collect();
    assert!(exports.contains("a"));
    assert!(exports.contains("b"));
    assert!(
        !exports.contains("unused"),
        "the second walk must actually apply pruning"
    );
}

/// The functions a module emits, by id: a declared function, a class member,
/// or the one closure body its copies share.
fn function_owners(module: &perry_hir::Module) -> BTreeMap<u32, Vec<String>> {
    let mut owners: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for f in &module.functions {
        owners.entry(f.id).or_default().push(f.name.clone());
    }
    for c in &module.classes {
        for f in c
            .constructor
            .iter()
            .chain(&c.methods)
            .chain(&c.static_methods)
            .chain(c.getters.iter().chain(&c.setters).map(|(_, f)| f))
            .chain(c.computed_members.iter().map(|m| &m.function))
        {
            let name = format!("{}.{}", c.name, f.name);
            owners.entry(f.id).or_default().push(name);
        }
    }
    let mut closures = std::collections::BTreeSet::new();
    perry_hir::for_each_module_expr(module, &mut |e| {
        if let perry_hir::Expr::Closure { func_id, .. } = e {
            closures.insert(*func_id);
        }
    });
    for id in closures {
        owners.entry(id).or_default().push("closure".into());
    }
    owners
}

#[test]
fn a_function_id_names_one_function_of_its_module_in_the_collected_program() {
    let (ctx, dir) = package_aliases_collect_pruning_case(
        &[
            (
                "entry.ts",
                "import { literal, built } from './shapes.ts';
                 let hits = 0;
                 function f0(x: number) { hits += x; return x + 1; }
                 function f1(x: number) { hits += x; return () => x; }
                 function f2(x: number) { hits += x; return [x]; }
                 const opts = { a: () => f0(1), b: () => f1(2), c: () => f2(3), d: () => hits };
                 class Own { #v = 1; get v() { return this.#v; } static s() { return 2; } }
                 console.log(literal(1), built(2), opts.a(), opts.b(), opts.c());
                 console.log(opts.d(), new Own().v, Own.s());",
            ),
            (
                "shapes.ts",
                "export function literal(v: any) { return { key: v, n: 1 }; }
                 export function built(v: any) {
                   const o: any = {}; for (let k = 0; k < 4; k++) o['p' + k] = v; return o;
                 }",
            ),
        ],
        false,
    );
    let module = &ctx.native_modules[&dir.path().join("entry.ts").canonicalize().unwrap()];
    let copied: Vec<_> = module
        .classes
        .iter()
        .filter(|c| c.name.starts_with("__AnonShape_"))
        .collect();
    assert!(
        copied.iter().any(|c| c.alloc_width_hint != 0)
            && copied.iter().any(|c| c.fields.len() == 2),
        "the shapes of both helpers are copied here: {copied:?}"
    );
    let shared: Vec<_> = function_owners(module)
        .into_iter()
        .filter(|(_, owners)| owners.len() > 1)
        .collect();
    assert!(shared.is_empty(), "one id, several functions: {shared:?}");
}
