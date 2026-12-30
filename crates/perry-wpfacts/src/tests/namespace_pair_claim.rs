//! The check-mode claim of a namespace pair (`Gen::namespace_pair`).
use super::*;
use perry_hir::ValueKinds as K;

/// `NamespacePatched(N) ? N.m(…) : <intrinsic>` is one source call: the
/// claim about its value holds what the generic arm returns.
fn claim(src: &str, key: &str) -> Option<u16> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut set = perry_hir::PatchedBuiltins::new();
    perry_hir::scan_patched_builtins(&module, &mut set);
    set.namespace_pairs = true;
    perry_hir::set_patched_builtins(std::sync::Arc::new(set));
    let hir = perry_hir::lower_module(&module, "t", "t.ts");
    perry_hir::clear_patched_builtins();
    let cfg = FactsConfig {
        verify_facts: true,
        namespace_pairs: true,
        max_work: Some(50_000_000),
        ..Default::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir.expect("lowers"))], &cfg);
    let claims = &pf.bindings[0].value_kinds;
    claims.iter().find(|c| c.1 == key).map(|c| c.2)
}

#[test]
fn a_call_of_a_member_the_namespace_lacks_has_the_given_ones_result() {
    let src = "export {};
Object.setPrototypeOf(Number, { extra() { return \"s\"; } });
const v: any = Number.extra(1);
console.log(v);
";
    let claim = claim(src, "extra()");
    assert!(claim.is_none_or(|k| k & K::STRING != 0), "{claim:?}");
}

/// The generic arm of a call nothing replaced returns nothing: its value is
/// no claim about the call.
#[test]
fn a_call_with_an_intrinsic_without_a_claim_has_none() {
    let calls = [
        ("JSON.parse(\"{}\")", "parse()", K::OBJECTS),
        ("JSON.stringify({ a: 1 })", "stringify()", K::STRING),
        ("Object.keys({ a: 1 })", "keys()", K::OBJECTS),
        ("Object.hasOwn({ a: 1 }, \"a\")", "hasOwn()", K::TRUE),
        ("Symbol.for(\"a\")", "for()", K::SYMBOL),
    ];
    for (call, key, holds) in calls {
        let claim = claim(
            &format!("export {{}};\nconst v: any = {call};\nconsole.log(v);\n"),
            key,
        );
        assert!(claim.is_none_or(|k| k & holds != 0), "{call}: {claim:?}");
    }
}
