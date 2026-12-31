//! A package's TypeScript sources stand in for its published JavaScript only
//! when they are self-contained (`package_sources_self_contained`): the
//! Supabase CLI linked `@posthog/core` and `@supabase/supabase-js` from their
//! sources, whose `@/utils` alias and unpublished `@supabase/tracing` import
//! were left unbound.

use super::package_source::any_declaration;
use super::resolve_package_source_entry;
use std::fs;
use std::path::{Path, PathBuf};

/// A package shipping `dist/index.js` with a source map to `src/index.ts`,
/// whose text is `source`; plus a `src/util.ts` it may import.
fn package(root: &Path, name: &str, source: &str) -> (PathBuf, PathBuf) {
    let dir = root.join("node_modules").join(name);
    fs::create_dir_all(dir.join("dist")).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("dist/index.js"), "export const x = 1;\n").unwrap();
    fs::write(
        dir.join("dist/index.js.map"),
        r#"{"version":3,"file":"index.js","sources":["../src/index.ts"],"mappings":""}"#,
    )
    .unwrap();
    fs::write(dir.join("src/index.ts"), source).unwrap();
    fs::write(dir.join("src/util.ts"), "export const u = 1;\n").unwrap();
    fs::write(
        dir.join("package.json"),
        serde_json::json!({ "name": name, "type": "module", "module": "./dist/index.js" })
            .to_string(),
    )
    .unwrap();
    let source = dir.join("src/index.ts").canonicalize().unwrap();
    (dir, source)
}

#[test]
fn a_path_alias_keeps_the_package_on_its_javascript() {
    let root = tempfile::tempdir().unwrap();
    let (dir, _) = package(
        root.path(),
        "aliased",
        "import { u } from '@/utils';\nexport const x = u;\n",
    );
    assert_eq!(resolve_package_source_entry(&dir, None), None);
}

#[test]
fn an_unpublished_workspace_import_keeps_the_package_on_its_javascript() {
    let root = tempfile::tempdir().unwrap();
    let (dir, _) = package(
        root.path(),
        "bundles-tracing",
        "import { u } from './util.js';\nexport { parse } from '@scope/not-installed';\nexport const x = u;\n",
    );
    assert_eq!(resolve_package_source_entry(&dir, None), None);
}

#[test]
fn self_contained_sources_are_still_used() {
    let root = tempfile::tempdir().unwrap();
    let dep = root.path().join("node_modules/dep");
    fs::create_dir_all(&dep).unwrap();
    fs::write(dep.join("package.json"), r#"{"name":"dep"}"#).unwrap();
    let (dir, source) = package(
        root.path(),
        "contained",
        "import type { T } from '@types/not-installed';\nimport { u } from './util.js';\nimport d from 'dep';\nimport fs from 'node:fs';\nexport const x: T = [u, d, fs];\n",
    );
    assert_eq!(resolve_package_source_entry(&dir, None), Some(source));
}

/// `tldts` (Supabase CLI): its source imports `FLAG`, a `const enum` of
/// `tldts-core`, whose JavaScript exports no `FLAG` (the build inlined it).
/// Node runs `tldts`' JavaScript; Perry keeps it there too.
fn const_enum_dep(root: &Path) {
    let dep = root.join("node_modules/core");
    fs::create_dir_all(dep.join("dist/types/src")).unwrap();
    fs::write(
        dep.join("package.json"),
        r#"{"name":"core","module":"dist/index.js","types":"dist/types/index.d.ts"}"#,
    )
    .unwrap();
    fs::write(dep.join("dist/index.js"), "export function parse() {}\n").unwrap();
    fs::write(
        dep.join("dist/types/index.d.ts"),
        "export { FLAG, parse, IResult } from './src/factory';\n",
    )
    .unwrap();
    fs::write(
        dep.join("dist/types/src/factory.d.ts"),
        "export declare const enum FLAG {\n    ALL = 0\n}\nexport interface IResult {}\nexport declare function parse(): void;\n",
    )
    .unwrap();
}

#[test]
fn a_const_enum_imported_from_another_package_keeps_the_package_on_its_javascript() {
    let root = tempfile::tempdir().unwrap();
    const_enum_dep(root.path());
    let (dir, _) = package(
        root.path(),
        "uses-flag",
        "import { FLAG, parse, IResult } from 'core';\nexport const x = [FLAG.ALL, parse];\n",
    );
    assert_eq!(resolve_package_source_entry(&dir, None), None);
}

#[test]
fn other_bindings_of_a_package_with_a_const_enum_keep_the_sources() {
    let root = tempfile::tempdir().unwrap();
    const_enum_dep(root.path());
    let (dir, source) = package(
        root.path(),
        "uses-parse",
        "import { parse, type FLAG } from 'core';\nexport const x = parse;\n",
    );
    assert_eq!(resolve_package_source_entry(&dir, None), Some(source));
}

/// `zod`: `v4/core` and `v4/locales` import each other through `../`, so the
/// same declaration file is reached under ever longer spellings.
#[test]
fn declarations_that_import_each_other_across_folders_are_read_once() {
    let root = tempfile::tempdir().unwrap();
    let files = 6;
    for (own, other) in [("core", "locales"), ("locales", "core")] {
        fs::create_dir_all(root.path().join(own)).unwrap();
        let imports: String = (0..files)
            .map(|i| format!("export * from '../{other}/{i}.js';\n"))
            .collect();
        for i in 0..files {
            fs::write(root.path().join(format!("{own}/{i}.d.ts")), &imports).unwrap();
        }
    }
    let mut read = 0;
    let stopped = any_declaration(root.path().join("core/0.d.ts"), |_| {
        read += 1;
        read > 10 * files
    });
    assert!(!stopped, "read {read} declarations of {}", 2 * files);
    assert_eq!(read, 2 * files);
}

/// #15179: a source reading `import.meta.env` names a define the package's
/// bundler replaced in its published JavaScript (`@better-auth/core`'s
/// `BETTER_AUTH_VERSION`). Node runs that JavaScript; Perry keeps it there too,
/// also when the read sits in a source reached by a relative import.
#[test]
fn a_bundler_define_keeps_the_package_on_its_javascript() {
    let root = tempfile::tempdir().unwrap();
    let (dir, _) = package(
        root.path(),
        "versioned",
        "export const version = import.meta.env.PACKAGE_VERSION;\n",
    );
    assert_eq!(resolve_package_source_entry(&dir, None), None);

    let (dir, _) = package(
        root.path(),
        "versioned-deep",
        "export { u as version } from './util.js';\n",
    );
    fs::write(
        dir.join("src/util.ts"),
        "export const u = import.meta\n  .env?.BUILD_VERSION;\n",
    )
    .unwrap();
    assert_eq!(resolve_package_source_entry(&dir, None), None);
}

#[test]
fn import_meta_env_in_a_comment_or_string_keeps_the_sources() {
    let root = tempfile::tempdir().unwrap();
    let (dir, source) = package(
        root.path(),
        "mentions-env",
        "// the build replaces import.meta.env.X\nexport const x = ['import.meta.env', import.meta.url];\n",
    );
    fs::write(
        dir.join("src/chain.ts"),
        "const config = { import: { meta: { env: 1 } } };\nexport const y = config.import.meta.env;\n",
    )
    .unwrap();
    fs::write(
        &source,
        "export * from './chain.js';\nexport const x = ['import.meta.env', import.meta.url];\n",
    )
    .unwrap();
    assert_eq!(resolve_package_source_entry(&dir, None), Some(source));
}

/// `@better-auth/core` ships no maps, and its `src/index.ts` does not reach the
/// sources that read `import.meta.env`: those that its subpaths (`./context`,
/// `./env`) mirror count too (#15179).
#[test]
fn a_bundler_define_behind_a_mirrored_subpath_keeps_the_package_on_its_javascript() {
    for (name, text, kept) in [
        ("env-subpath", "import.meta.env.PACKAGE_VERSION", false),
        ("plain-subpath", "'1.2.3'", true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (dir, _) = package(root.path(), name, "export const x = 1;\n");
        fs::remove_file(dir.join("dist/index.js.map")).unwrap();
        fs::create_dir_all(dir.join("dist/context")).unwrap();
        fs::create_dir_all(dir.join("src/context")).unwrap();
        fs::write(
            dir.join("dist/context/index.mjs"),
            "export const version = '1.2.3';\n",
        )
        .unwrap();
        fs::write(
            dir.join("src/context/index.ts"),
            "export { version } from './global';\n",
        )
        .unwrap();
        fs::write(
            dir.join("src/context/global.ts"),
            format!("export const version = {text};\n"),
        )
        .unwrap();
        fs::write(
            dir.join("package.json"),
            serde_json::json!({
                "name": name,
                "type": "module",
                "exports": {
                    ".": "./dist/index.js",
                    "./context": { "default": "./dist/context/index.mjs" }
                }
            })
            .to_string(),
        )
        .unwrap();
        for subpath in [None, Some("context")] {
            assert_eq!(
                resolve_package_source_entry(&dir, subpath).is_some(),
                kept,
                "{name} {subpath:?}"
            );
        }
    }
}
