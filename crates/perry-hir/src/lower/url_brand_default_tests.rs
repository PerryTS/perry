// NH-NEW-BRAND control: without a native host, `new URL(..)` is Perry's URL,
// so its setters and toString keep the URL intrinsics (default-feature IR is
// unchanged by the native-host rule).

fn lowered(body: &str) -> String {
    let source = format!("export function go(first: any, second: any) {{ {body} }}");
    let parsed = perry_parser::parse_typescript(&source, "url_brand.ts").unwrap();
    let hir = crate::lower_module(&parsed, "url_brand", "url_brand.ts").unwrap();
    format!("{hir:?}")
}

#[test]
fn default_url_construction_keeps_perry_url_intrinsics() {
    let text = lowered(
        "const u = new URL(first()); u.search = \"\"; u.searchParams.set(\"a\", second()); return u.toString();",
    );
    assert!(text.contains("Named(\"URL\")"), "{text}");
    assert!(text.contains("UrlSetSearch"), "{text}");
    assert!(text.contains("UrlInstanceToString"), "{text}");
    let text = lowered("return new URL(first()).toString();");
    assert!(text.contains("UrlInstanceToString"), "{text}");
}
