//! The check-mode claim of a namespace pair (`Gen::namespace_pair`).
use super::*;
use perry_hir::ValueKinds as K;

/// `NamespacePatched(N) ? N.m(…) : <intrinsic>` is one source call: the
/// claim about its value holds what the generic arm returns.
#[test]
fn a_call_of_a_member_the_namespace_lacks_has_the_given_ones_result() {
    let src = "export {};
Object.setPrototypeOf(Number, { extra() { return \"s\"; } });
const v: any = Number.extra(1);
console.log(v);
";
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
    let claim = pf.bindings[0]
        .value_kinds
        .iter()
        .find(|(_, key, _)| key == "extra()");
    assert!(
        claim.is_none_or(|(_, _, k)| k & K::STRING != 0),
        "{claim:?}"
    );
}
