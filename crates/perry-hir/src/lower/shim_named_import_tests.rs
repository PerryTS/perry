//! A named import a bundled shim's manifest lacks takes the #463 gate of its
//! member form (#15209). Strict mode turns the gate into a lowering error, so
//! `Ok` vs `Err` shows exactly which spellings are gated.

use perry_diagnostics::SourceCache;

fn lower(src: &str, strict: bool) -> Result<String, String> {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            crate::set_unimplemented_strict_mode(strict);
            let mut cache = SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&src, "shim_named.ts", &mut cache)
                    .expect("parse should succeed");
            let result = super::lower_module(&parsed.module, "test", "shim_named.ts")
                .map(|m| format!("{m:?}"))
                .map_err(|e| e.to_string());
            let _ = crate::take_deferred_eval_sites();
            result
        })
        .expect("spawn lower thread")
        .join()
        .expect("lower thread panicked")
}

const NAMED: &str = "import { fetchText } from \"node-fetch\"; fetchText(\"x\");";
const MEMBER: &str = "import fetch from \"node-fetch\"; fetch.fetchText(\"x\");";
const GATE: &str = "`node-fetch.fetchText` is not implemented in Perry";

#[test]
fn named_and_member_forms_report_the_same_refusal_in_strict_mode() {
    let named = lower(NAMED, true).expect_err("the named form must be refused");
    let member = lower(MEMBER, true).expect_err("the member form must be refused");
    assert!(named.contains(GATE), "{named}");
    let message = |e: &str| e[e.find('`').unwrap()..].to_string();
    assert_eq!(message(&named), message(&member));
}

#[test]
fn named_form_defers_to_a_runtime_error_by_default() {
    let hir = lower(NAMED, false).expect("the default mode must compile");
    assert!(
        hir.contains("node-fetch.fetchText is not implemented in Perry"),
        "{hir}"
    );
}

#[test]
fn aliased_named_import_reports_the_imported_name() {
    let err = lower(
        "import { fetchText as ft } from \"node-fetch\"; ft(\"x\");",
        true,
    )
    .expect_err("the alias must be refused");
    assert!(err.contains(GATE), "{err}");
}

#[test]
fn implemented_type_only_and_shadowed_imports_are_not_gated() {
    for src in [
        "import { Headers } from \"node-fetch\"; console.log(new Headers());",
        "import { fetchText } from \"node-fetch\"; type T = typeof fetchText; const n: number = 1;",
        "import { fetchText } from \"node-fetch\"; function f(fetchText: number) { return fetchText; } f(1);",
    ] {
        lower(src, true).unwrap_or_else(|e| panic!("{src}\nmust compile in strict mode: {e}"));
    }
}

#[test]
fn unknown_core_export_keeps_the_node_diagnostic() {
    let err = lower("import { nope } from \"crypto\"; nope();", true)
        .expect_err("a missing core export must still error");
    assert!(
        err.contains("does not provide an export named 'nope'"),
        "{err}"
    );
}
