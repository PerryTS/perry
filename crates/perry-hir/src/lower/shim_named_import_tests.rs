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

/// Every function a `perry/*` dispatch table lowers is a manifest member, so
/// the gate never turns a supported call into a deferred throw.
#[test]
fn every_perry_dispatch_row_is_a_manifest_member() {
    let tables: [(&str, &[perry_dispatch::MethodRow]); 8] = [
        ("perry/ui", perry_dispatch::PERRY_UI_TABLE),
        ("perry/system", perry_dispatch::PERRY_SYSTEM_TABLE),
        ("perry/i18n", perry_dispatch::PERRY_I18N_TABLE),
        ("perry/ios", perry_dispatch::PERRY_IOS_TABLE),
        ("perry/updater", perry_dispatch::PERRY_UPDATER_TABLE),
        ("perry/media", perry_dispatch::PERRY_MEDIA_TABLE),
        ("perry/background", perry_dispatch::PERRY_BACKGROUND_TABLE),
        ("perry/audio", perry_dispatch::PERRY_AUDIO_TABLE),
    ];
    let missing: Vec<String> = tables
        .iter()
        .flat_map(|(module, rows)| {
            rows.iter()
                .filter(|row| perry_api_manifest::module_lacks_member(module, row.method))
                .map(move |row| format!("{module}.{}", row.method))
        })
        .collect();
    assert!(
        missing.is_empty(),
        "missing from the API manifest: {missing:?}"
    );
}

/// Codegen lowers some `perry/*` calls by hand (`module == "perry/ui" && method
/// == "onFrame"`), ahead of any dispatch table. Those names must be manifest
/// members too: the gate reads the manifest alone, so a hand-lowered name it
/// lacks compiles to a deferred throw (onFrame, cancelFrame). The set is read
/// from the codegen branch sources, not listed here. Names starting `__` are
/// HIR-synthesized and never written by users.
#[test]
fn every_hand_lowered_perry_call_is_a_manifest_member() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../perry-codegen/src/lower_call/native");
    let mut seen = 0usize;
    let mut missing: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("codegen native branch dir") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for line in text.lines() {
            let Some(at) = line.find("module == \"perry/") else {
                continue;
            };
            let rest = &line[at + "module == \"".len()..];
            let module = &rest[..rest.find('"').unwrap()];
            let mut tail = rest;
            while let Some(m) = tail.find("method == \"") {
                tail = &tail[m + "method == \"".len()..];
                let method = &tail[..tail.find('"').unwrap()];
                if method.starts_with("__") {
                    continue;
                }
                seen += 1;
                if perry_api_manifest::module_lacks_member(module, method) {
                    missing.push(format!("{module}.{method}"));
                }
            }
        }
    }
    assert!(
        seen > 10,
        "scan found only {seen} hand-lowered calls; did the branch files move?"
    );
    assert!(
        missing.is_empty(),
        "hand-lowered by codegen but missing from the API manifest: {missing:?}"
    );
}

/// onFrame / cancelFrame are lowered by hand in codegen; the gate must not
/// defer them to a runtime throw.
#[test]
fn perry_ui_on_frame_and_cancel_frame_are_not_unimplemented() {
    let hir = lower(
        "import { App, Text, onFrame, cancelFrame } from \"perry/ui\";\n\
         function tick(): void { onFrame(tick); }\n\
         const id = onFrame(tick); cancelFrame(id);\n\
         App({ title: \"t\", width: 200, height: 100, body: Text(\"hi\") });",
        true,
    )
    .expect("onFrame/cancelFrame must lower in strict mode");
    assert!(!hir.contains("not implemented"), "{hir}");
}

#[test]
fn perry_ui_text_styling_lowers_to_its_runtime_call() {
    let hir = lower(
        "import { Text, textSetFontSize, textSetColor } from \"perry/ui\";\n\
         const t = Text(\"x\"); textSetFontSize(t, 20); textSetColor(t, 1, 0, 0, 1);",
        true,
    )
    .expect("supported perry/ui setters must lower in strict mode");
    assert!(!hir.contains("not implemented"), "{hir}");
}
