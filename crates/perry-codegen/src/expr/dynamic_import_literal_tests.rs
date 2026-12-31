//! R3: the no-match arm of an `import()` whose specifier is a string literal
//! that resolved to a compiled module names no builtin when the program
//! cannot register loader hooks. It rejects through
//! `js_module_dynamic_import_not_found` and does not reference
//! `js_module_dynamic_import_fallback`, whose builtin install links every
//! builtin module. Every other site keeps the fallback.

use std::collections::HashMap;

const FALLBACK: &str = "@js_module_dynamic_import_fallback(";
const NOT_FOUND: &str = "@js_module_dynamic_import_not_found(";

/// The IR of `source` with each `import()` site's `paths` set to `paths`
/// and the dispatch map `targets` (specifier -> target prefix).
fn ir_of(source: &str, paths: &[&str], targets: &[(&str, &str)], hooks: bool) -> String {
    ir_in(source, paths, targets, hooks, false)
}

/// The same in a program with top-level await when `program_has_tla`.
fn ir_in(
    source: &str,
    paths: &[&str],
    targets: &[(&str, &str)],
    hooks: bool,
    program_has_tla: bool,
) -> String {
    let ast = perry_parser::parse_typescript(source, "main.ts").expect("parses");
    let mut module = perry_hir::lower_module(&ast, "main", "main.ts").expect("lowers");
    let mut sites = 0;
    perry_hir::for_each_dynamic_import_mut(&mut module, &mut |expr| {
        if let perry_hir::Expr::DynamicImport { paths: p, .. } = expr {
            *p = paths.iter().map(|s| s.to_string()).collect();
            sites += 1;
        }
    });
    assert_eq!(sites, 1, "one import() site in {source}");
    let dynamic_import_path_to_prefix: HashMap<String, String> = targets
        .iter()
        .map(|(spec, prefix)| (spec.to_string(), prefix.to_string()))
        .collect();
    String::from_utf8(
        crate::compile_module(
            &module,
            crate::CompileOptions {
                emit_ir_only: true,
                is_entry_module: true,
                target: Some("x86_64-unknown-linux-gnu".into()),
                dynamic_import_path_to_prefix,
                program_may_register_loader_hooks: hooks,
                program_has_tla,
                ..Default::default()
            },
        )
        .expect("compiles"),
    )
    .expect("utf8")
}

/// A `call` or `invoke` (inside a try region) of `callee`.
fn calls(ir: &str, callee: &str) -> bool {
    ir.lines()
        .any(|l| (l.contains("call ") || l.contains("invoke ")) && l.contains(callee))
}

const LITERAL: &str =
    "async function f() { const m: any = await import(\"./ui.ts\"); return m.Ui; }\nf();\n";

#[test]
fn a_literal_import_of_a_compiled_module_has_no_builtin_fallback() {
    let ir = ir_of(LITERAL, &["./ui.ts"], &[("./ui.ts", "ui_ts")], false);
    assert!(calls(&ir, NOT_FOUND), "{ir}");
    assert!(!calls(&ir, FALLBACK), "{ir}");
}

#[test]
fn a_program_that_may_register_hooks_keeps_the_fallback() {
    let ir = ir_of(LITERAL, &["./ui.ts"], &[("./ui.ts", "ui_ts")], true);
    assert!(calls(&ir, FALLBACK), "{ir}");
    assert!(!calls(&ir, NOT_FOUND), "{ir}");
}

#[test]
fn a_computed_specifier_keeps_the_fallback() {
    let source = "async function f(p: any) { const m: any = await import(p); return m.Ui; }\nf(process.argv[2]);\n";
    let ir = ir_of(source, &["./ui.ts"], &[("./ui.ts", "ui_ts")], false);
    assert!(calls(&ir, FALLBACK), "{ir}");
    assert!(!calls(&ir, NOT_FOUND), "{ir}");
}

#[test]
fn a_literal_builtin_or_unresolved_specifier_keeps_the_fallback() {
    let vm =
        "async function f() { const m: any = await import(\"node:vm\"); return m.Script; }\nf();\n";
    let ir = ir_of(vm, &["node:vm"], &[("node:vm", "__native_mod__vm")], false);
    assert!(calls(&ir, FALLBACK), "{ir}");
    assert!(!calls(&ir, NOT_FOUND), "{ir}");
    let package = "async function f() { const m: any = await import(\"not-installed\"); return m.x; }\nf();\n";
    let ir = ir_of(package, &[], &[], false);
    assert!(calls(&ir, FALLBACK), "{ir}");
    assert!(!calls(&ir, NOT_FOUND), "{ir}");
}

#[test]
fn import_attributes_keep_the_fallback() {
    let source = "async function f() { const m: any = await import(\"./ui.ts\", { with: { type: \"json\" } }); return m.default; }\nf();\n";
    let ir = ir_of(source, &["./ui.ts"], &[("./ui.ts", "ui_ts")], false);
    assert!(calls(&ir, FALLBACK), "{ir}");
    assert!(!calls(&ir, NOT_FOUND), "{ir}");
}

#[test]
fn a_file_is_compared_by_its_url_and_a_specifier_by_its_text() {
    const NAMES_FILE: &str = "@js_module_dynamic_import_names_file(";
    const EQUALS: &str = "@js_string_equals(";
    let source = "async function f(b: any) { const m: any = await import(new URL(\"./ui.ts\", b).href); return m.Ui; }\nf(process.argv[1]);\n";
    let file = if cfg!(windows) {
        "C:/app/ui.ts"
    } else {
        "/app/ui.ts"
    };
    let ir = ir_of(source, &[file], &[(file, "ui_ts")], false);
    assert!(calls(&ir, NAMES_FILE), "{ir}");
    assert!(!calls(&ir, EQUALS), "{ir}");
    let ir = ir_of(LITERAL, &["./ui.ts"], &[("./ui.ts", "ui_ts")], false);
    assert!(calls(&ir, EQUALS), "{ir}");
    assert!(!calls(&ir, NAMES_FILE), "{ir}");
}

/// The match arm evaluates its target through the runtime, which turns a
/// throwing module body into a rejected promise: `import()` never throws.
#[test]
fn the_match_arm_evaluates_its_target_inside_the_promise() {
    let ir = ir_of(LITERAL, &["./ui.ts"], &[("./ui.ts", "ui_ts")], false);
    // The lines that name the target, so a failure stays readable.
    let target: Vec<&str> = ir
        .lines()
        .filter(|l| l.contains("ui_ts") || l.contains("dynamic_import"))
        .collect();
    let arm = target
        .iter()
        .find(|l| {
            (l.contains("call ") || l.contains("invoke "))
                && l.contains("@js_module_dynamic_import_evaluate(")
        })
        .unwrap_or_else(|| panic!("no evaluate call in {target:#?}"));
    assert!(arm.contains("ptr @ui_ts__init to i64"), "{arm}");
    assert!(
        ir.contains("ptrtoint ptr @__perry_ns_ui_ts to i64"),
        "{target:#?}"
    );
    assert!(!calls(&ir, "@ui_ts__init()"), "{target:#?}");
}

/// `import.defer()` evaluates the asynchronous dependencies of its target, so
/// with top-level await in the program it goes through the module record.
#[test]
fn a_deferred_import_awaits_only_in_a_program_with_top_level_await() {
    let source = "import.defer(\"./ui.ts\").then((m: any) => m.Ui);\n";
    for (program_has_tla, awaits) in [(false, false), (true, true)] {
        let targets = [("./ui.ts", "ui_ts")];
        let ir = ir_in(source, &["./ui.ts"], &targets, false, program_has_tla);
        assert!(calls(&ir, "@ui_ts__deferred_namespace()"));
        assert_eq!(calls(&ir, "@js_async_module_import_defer("), awaits);
        assert!(!calls(&ir, "@js_async_module_import("));
    }
}
