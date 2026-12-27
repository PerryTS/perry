//! The `URLSearchParams` constructor reads `Symbol.iterator` on the object it
//! fills when it is given one (node's `method === this[Symbol.iterator]`), so
//! a getter of a subclass runs inside `super()`.
use super::*;

const GETTER: &str = "tag = 1; get [Symbol.iterator](): any { self = this; return null; }";

/// Whether the getter may run on an object, which `self` holds then.
fn hits(src: &str) -> bool {
    let src = format!("let self: any;\n{src}\nconsole.log(self?.tag);");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    let site = pf
        .sites
        .iter()
        .find(|s| s.key == "tag" && !s.is_call)
        .expect("the read of self.tag");
    site.top || site.receivers.iter().any(|r| !r.starts_with("primitive:"))
}

#[test]
fn super_reads_the_iterator_of_the_instance() {
    let make = "new Params(new URLSearchParams('a=1'));";
    for class in [
        format!("class Params extends URLSearchParams {{ {GETTER} }}"),
        format!("class G extends URLSearchParams {{ {GETTER} }} class Params extends G {{}}"),
        format!(
            "class Params extends URLSearchParams {{ constructor(...a: any[]) {{ super(...(a as [any])); }} {GETTER} }}"
        ),
        format!(
            "import {{ URLSearchParams as P }} from 'node:url'; class Params extends P {{ {GETTER} }}"
        ),
    ] {
        assert!(hits(&format!("{class} {make}")), "{class}");
    }
}

#[test]
fn reflect_construct_reads_the_iterator_of_the_object_it_makes() {
    let class = format!("class NT {{ {GETTER} }}");
    let make = "Reflect.construct(URLSearchParams, [new URLSearchParams('a=1')], NT as any);";
    assert!(hits(&format!("{class} {make}")));
}

/// No argument, or no `super()` into `URLSearchParams`: the getter stays
/// unread.
#[test]
fn nothing_else_reads_it() {
    for src in [
        format!(
            "class Params extends URLSearchParams {{ constructor() {{ super(); }} {GETTER} }} new Params();"
        ),
        format!(
            "class Plain {{ {GETTER} }} new Plain(); new URLSearchParams(new URLSearchParams('a=1'));"
        ),
    ] {
        assert!(!hits(&src), "{src}");
    }
}
