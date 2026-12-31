use super::*;

const PAYLOAD: &str = "@fixture/addon-platform";

/// The wrapper's modules: a `require` of the payload package by a literal name
/// and by a computed one, made by `createRequire` and by CommonJS.
const WRAPPER_MJS: &str = r#"
import { createRequire } from 'node:module';
const load = createRequire(import.meta.url);
const platform = ['plat', 'form'].join('');
export const literal = load('@fixture/addon-platform/addon.node');
export const computed = load(`@fixture/addon-platform/${'addon'}.node`.replace('platform', platform));
export const direct = load(`@fixture/addon-${platform}/direct`);
export const info = load(`@fixture/addon-${platform}/package`).version;
const file = load.resolve(`@fixture/addon-${platform}/addon.node`);
export const resolved = load(file) === literal && load.cache[file].exports === literal;
"#;

/// The package has a second wrapper that computes every request, so that no
/// literal leads the compiler to the payload's `index.cjs`.
const WRAPPER_CJS: &str = r#"
const platform = ['plat', 'form'].join('');
const name = `@fixture/addon-${platform}/addon.node`;
exports.computed = require(name);
exports.resolved = require(require.resolve(name)) === exports.computed;
"#;

const MAIN_MJS: &str = r#"
import { createRequire } from 'node:module';
import * as addon from 'fixture-addon';
console.log(addon.literal.answer, addon.computed === addon.literal, addon.direct === addon.literal, addon.info, addon.resolved);
if (process.argv[2]) {
  const load = createRequire(import.meta.url);
  for (const request of ['unlisted-addon', 'unlisted-addon/lib/addon.node']) {
    try { load(request); console.log('loaded', request); }
    catch (error) { console.log('refused', request); }
  }
}
"#;

const MAIN_CJS: &str = r#"
const addon = require('fixture-addon');
console.log(addon.computed.answer, addon.resolved);
"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A payload package answers `<package>/addon.node` with a CommonJS file that
/// loads the binary, as `@img/sharp-<platform>` does.
fn write_payload(package: &Path, name: &str) {
    write(
        &package.join("package.json"),
        &serde_json::json!({"name": name, "version": "1.2.3", "exports": {
            ".": "./index.cjs",
            "./addon.node": "./index.cjs",
            "./direct": {"import": "./missing.mjs", "require": "./lib/addon.node"},
            "./lib/addon.node": "./lib/addon.node",
            "./package": "./package.json",
        }})
        .to_string(),
    );
    write(
        &package.join("index.cjs"),
        "module.exports = require('./lib/addon.node');",
    );
    std::fs::create_dir_all(package.join("lib")).unwrap();
}

#[test]
fn exported_loaders_of_addon_packages_survive_relocation() {
    if !require_tool("clang") {
        return;
    }
    #[cfg(windows)]
    if !require_tool("llvm-dlltool") {
        return;
    }
    for (main, main_text, wrapper, wrapper_text, isolated, expected) in [
        (
            "main.mjs",
            MAIN_MJS,
            "index.mjs",
            WRAPPER_MJS,
            false,
            "8523 true true 1.2.3 true\n",
        ),
        (
            "main.cjs",
            MAIN_CJS,
            "index.cjs",
            WRAPPER_CJS,
            false,
            "8523 true\n",
        ),
        #[cfg(unix)]
        (
            "main.mjs",
            MAIN_MJS,
            "index.mjs",
            WRAPPER_MJS,
            true,
            "8523 true true 1.2.3 true\n",
        ),
    ] {
        let subject = format!("{main}, isolated store: {isolated}");
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let modules = source.join("node_modules");
        write(
            &source.join("package.json"),
            &serde_json::json!({"private": true, "perry": {
                "compilePackages": ["fixture-addon"],
                "allow": {"compilePackages": ["fixture-addon", PAYLOAD]},
                "nativeAddons": ["fixture-addon"],
            }})
            .to_string(),
        );
        // pnpm links a package's dependencies beside it, out of a store.
        let (wrapper_dir, payload_dir) = if isolated {
            (
                modules.join(".pnpm/fixture-addon@1.0.0/node_modules/fixture-addon"),
                modules
                    .join(".pnpm/payload@1.2.3/node_modules")
                    .join(PAYLOAD),
            )
        } else {
            (modules.join("fixture-addon"), modules.join(PAYLOAD))
        };
        write(
            &wrapper_dir.join("package.json"),
            &serde_json::json!({"name": "fixture-addon", "version": "1.0.0",
                "exports": format!("./{wrapper}"),
                "optionalDependencies": {PAYLOAD: "1.2.3"}})
            .to_string(),
        );
        write(&wrapper_dir.join(wrapper), wrapper_text);
        write_payload(&payload_dir, PAYLOAD);
        compile_addon(&source, &payload_dir.join("lib"));
        #[cfg(unix)]
        if isolated {
            use std::os::unix::fs::symlink;
            symlink(&wrapper_dir, modules.join("fixture-addon")).unwrap();
            let link = wrapper_dir
                .with_file_name("@fixture")
                .join("addon-platform");
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            symlink(&payload_dir, link).unwrap();
        }
        let unlisted = modules.join("unlisted-addon");
        write_payload(&unlisted, "unlisted-addon");
        std::fs::copy(
            payload_dir.join("lib/addon.node"),
            unlisted.join("lib/addon.node"),
        )
        .unwrap();
        let entry = source.join(main);
        write(&entry, main_text);

        let install = temp.path().join("install");
        std::fs::create_dir_all(&install).unwrap();
        let name = if cfg!(windows) { "app.exe" } else { "app" };
        let output = compile_app(&source, &entry, &install.join(name));
        assert!(
            output.status.success(),
            "{subject}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if main == "main.mjs" {
            let mut with_files = Command::new(install.join(name));
            with_files.arg("unlisted");
            let output = run(with_files, "an addon that nativeAddons does not list");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                format!(
                    "{expected}refused unlisted-addon\nrefused unlisted-addon/lib/addon.node\n"
                ),
                "{subject}"
            );
        }
        std::fs::remove_dir_all(&source).unwrap();
        let relocated = temp.path().join("relocated");
        std::fs::rename(&install, &relocated).unwrap();
        let output = run(Command::new(relocated.join(name)), &subject);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{subject}"
        );
    }
}

/// Chooses its binary out of what `prebuilds/` holds, as `node-gyp-build` does.
const LISTING_LOADER: &str = r#"
const fs = require('fs');
const path = require('path');
const list = (dir) => { try { return fs.readdirSync(dir); } catch (error) { return [error.code]; } };
const prebuilds = path.join(__dirname, 'prebuilds');
const [tuple] = list(prebuilds);
const [entry] = fs.readdirSync(path.join(prebuilds, tuple), { withFileTypes: true });
module.exports = require(path.join(prebuilds, tuple, entry.name));
exports = module.exports;
exports.found = [entry.isFile(), entry.name, list(path.join(__dirname, 'build/Release'))[0]].join();
exports.other = list(path.join(__dirname, '../unlisted-addon/prebuilds'))[0];
exports.exists = [
  __dirname,
  path.join(prebuilds, tuple, entry.name),
  path.join(prebuilds, tuple, 'other.node'),
  path.join(__dirname, '../unlisted-addon/prebuilds', tuple, entry.name),
].map((file) => fs.existsSync(file)).join();
"#;

#[test]
fn a_loader_that_lists_its_prebuilds_survives_relocation() {
    if !require_tool("clang") {
        return;
    }
    #[cfg(windows)]
    if !require_tool("llvm-dlltool") {
        return;
    }
    let platform = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os => os,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        arch => arch,
    };
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    write(
        &source.join("package.json"),
        &serde_json::json!({"private": true, "perry": {
            "compilePackages": ["listing-addon"],
            "allow": {"compilePackages": ["listing-addon"]},
            "nativeAddons": ["listing-addon"],
        }})
        .to_string(),
    );
    for package in ["listing-addon", "unlisted-addon"] {
        let dir = source.join("node_modules").join(package);
        write(
            &dir.join("package.json"),
            &serde_json::json!({"name": package, "version": "1.0.0"}).to_string(),
        );
        write(&dir.join("index.js"), LISTING_LOADER);
        let prebuilds = dir.join(format!("prebuilds/{platform}-{arch}"));
        std::fs::create_dir_all(&prebuilds).unwrap();
        compile_addon(&source, &prebuilds);
    }
    let entry = source.join("main.cjs");
    write(
        &entry,
        "const addon = require('listing-addon');\nconsole.log(addon.answer, addon.found, addon.other, addon.exists);",
    );
    let install = temp.path().join("install");
    std::fs::create_dir_all(&install).unwrap();
    let name = if cfg!(windows) { "app.exe" } else { "app" };
    let output = compile_app(&source, &entry, &install.join(name));
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::remove_dir_all(&source).unwrap();
    let relocated = temp.path().join("relocated");
    std::fs::rename(&install, &relocated).unwrap();
    let output = run(
        Command::new(relocated.join(name)),
        "a loader that lists its prebuilds",
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "8523 true,addon.node,ENOENT ENOENT true,true,false,false\n"
    );
}
