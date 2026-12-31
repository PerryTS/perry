//! A call without its required argument is a run-time error of the callee.
use perry_diagnostics::SourceCache;

fn lower(src: &str) -> anyhow::Result<String> {
    let mut cache = SourceCache::new();
    let parsed = perry_parser::parse_typescript_with_cache(src, "missing.ts", &mut cache)?;
    crate::lower_module(&parsed.module, "test", "missing.ts").map(|module| format!("{module:?}"))
}

#[test]
fn a_call_without_its_required_argument_reaches_the_function() {
    for (src, name, node) in [
        ("new URL();", "URL", "UrlNew"),
        ("new URL;", "URL", "UrlNew"),
        ("atob();", "atob", "Atob("),
        ("btoa();", "btoa", "Btoa("),
        ("structuredClone();", "structuredClone", "StructuredClone {"),
    ] {
        let hir = lower(src).unwrap_or_else(|error| panic!("{src}: {error}"));
        assert!(!hir.contains(node), "{src}: {hir}");
        assert!(
            hir.contains(&format!("property: \"{name}\"")),
            "{src}: {hir}"
        );
    }
}

#[test]
fn an_explicit_undefined_is_an_argument() {
    for (src, node) in [
        ("new URL(undefined);", "UrlNew"),
        ("atob(undefined);", "Atob("),
        ("btoa(undefined);", "Btoa("),
        ("structuredClone(undefined);", "StructuredClone {"),
    ] {
        let hir = lower(src).unwrap_or_else(|error| panic!("{src}: {error}"));
        assert!(hir.contains(node), "{src}: {hir}");
    }
}
