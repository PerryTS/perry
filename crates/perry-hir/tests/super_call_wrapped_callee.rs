//! `(super.m)(x)` and `(super.m)?.(x)` are super method calls (#17791).

use perry_hir::lower_module;
use perry_parser::parse_typescript;

fn body_of_q(call: &str) -> String {
    let source = format!(
        "class A {{ m(x: number) {{ return x; }} }}
         class B extends A {{ q(xs: [number]) {{ return {call}; }} }}"
    );
    let parsed = parse_typescript(&source, "/tmp/super.ts").unwrap();
    let module = lower_module(&parsed, "super", "/tmp/super.ts").unwrap();
    let class = module.classes.iter().find(|c| c.name == "B").unwrap();
    format!("{:?}", class.methods[0].body)
}

#[test]
fn a_wrapped_super_callee_is_a_super_method_call() {
    for call in [
        "(super.m)(1)",
        "((super.m))(1)",
        "(super.m as any)(1)",
        "(<any>super.m)(1)",
        "super.m!(1)",
        "(super.m satisfies any)(1)",
        "(super[\"m\"])(1)",
    ] {
        let body = body_of_q(call);
        assert!(body.contains("SuperMethodCall {"), "{call}: {body}");
    }
    let body = body_of_q("(super.m as any)(...xs)");
    assert!(body.contains("CallSpread { callee: ObjectSuperPropertyGet {"));
    assert!(body.contains("receiver: This"), "{body}");
    for call in ["super.m?.(1)", "(super.m)?.(1)", "(super.m as any)?.(1)"] {
        let body = body_of_q(call);
        assert!(body.contains("this_arg: This"), "{call}: {body}");
    }
    // A comma expression gives the value, not the reference.
    assert!(!body_of_q("(0, super.m)(1)").contains("SuperMethodCall"));
}
