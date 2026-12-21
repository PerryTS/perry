//! `module_reads_app_identity` reports exactly the modules whose IR changes
//! with the app identity, whatever shape reaches the builtin.

use crate::{compile_module, module_reads_app_identity, AppMetadata, CompileOptions};

fn lower(src: &str) -> perry_hir::Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "lib.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "lib", "lib.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

fn ir(m: &perry_hir::Module, tag: &str, build_number: i64) -> String {
    let opts = CompileOptions {
        emit_ir_only: true,
        app_metadata: AppMetadata {
            version: format!("{tag}.0.0"),
            build_number,
            bundle_id: format!("com.perry.{tag}"),
            ..AppMetadata::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(m, opts).expect("compiles")).expect("UTF-8 IR")
}

/// The scan answers `reads`, and the object bakes the identity exactly then.
fn check(src: &str, reads: bool) {
    let m = lower(src);
    assert_eq!(module_reads_app_identity(&m), reads, "{src}");
    assert_eq!(ir(&m, "e", 7) != ir(&m, "g", 9), reads, "{src}");
}

#[test]
fn named_aliased_and_namespace_imports_are_reported() {
    check(
        "import { getBundleId } from 'perry/system'; export const v = () => getBundleId();",
        true,
    );
    check(
        "import { getAppVersion as av } from 'perry/system'; export const v = () => av();",
        true,
    );
    check(
        "import * as sys from 'perry/system'; export const v = () => sys.getAppBuildNumber();",
        true,
    );
}

#[test]
fn computed_member_bodies_are_reported() {
    check(
        "import { getBundleId } from 'perry/system'; const k = 'm';
         export class C { [k]() { return getBundleId(); } }",
        true,
    );
    check(
        "import { getBundleId } from 'perry/system'; const k = 'm';
         export class C { static get [k]() { return getBundleId(); } }",
        true,
    );
}

#[test]
fn re_exports_and_calls_through_other_modules_are_sound() {
    check("export { getBundleId } from 'perry/system';", false);
    // An importer of a re-export, and a call that cross-module inlining
    // rebinds to a `__perry_xmod_*` import of it.
    check(
        "import { getBundleId } from './reexp'; export const v = () => getBundleId();",
        true,
    );
    check(
        "import { getBundleId as __perry_xmod_0_getBundleId } from './reexp';
         export const v = () => __perry_xmod_0_getBundleId();",
        false,
    );
}

#[test]
fn a_function_value_is_sound() {
    check(
        "import { getBundleId } from 'perry/system'; const f: () => string = getBundleId;
         export const v = () => f();",
        false,
    );
}
