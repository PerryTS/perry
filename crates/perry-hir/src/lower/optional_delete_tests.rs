//! `delete` through an optional chain.

fn error(src: &str) -> Option<String> {
    let mut cache = perry_diagnostics::SourceCache::new();
    let parsed = perry_parser::parse_typescript_with_cache(src, "t.ts", &mut cache).expect("parse");
    crate::lower_module(&parsed.module, "t", "t.ts")
        .err()
        .map(|error| error.to_string())
}

#[test]
fn only_a_private_name_cannot_be_deleted() {
    for (deleted, refused) in [
        ("o.#x", true),
        ("o?.#x", true),
        ("(o?.a.#x)", true),
        ("o?.#x.y", false),
        ("o?.x", false),
    ] {
        let src = format!("class A {{ #x: any; f(o: any) {{ return delete {deleted}; }} }}");
        let error = error(&src);
        assert_eq!(error.is_some(), refused, "{deleted}: {error:?}");
    }
}
