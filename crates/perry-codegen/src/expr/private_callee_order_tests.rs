//! A call of a private member reads its callee before it evaluates an argument.

use crate::compile_module;

fn body_of(source: &str, method: &str) -> String {
    let file = "/nonexistent-perry-fixture-root/private_callee.ts";
    let ast = perry_parser::parse_typescript(source, file).unwrap();
    let hir = perry_hir::lower_module(&ast, "private_callee", file).unwrap();
    let options = crate::temp_root_coverage::entry_opts();
    let ir = String::from_utf8(compile_module(&hir, options).unwrap()).unwrap();
    ir.split("\ndefine ")
        .find(|f| f.lines().next().is_some_and(|l| l.contains(method)))
        .unwrap_or_else(|| panic!("no {method} in:\n{ir}"))
        .to_string()
}

fn assert_read_first(member: &str, read: &str) {
    let source = format!(
        "class K {{ {member} call(o: any) {{ return o.#f(Math.random()); }} }}
         console.log(new K().call(new K()));"
    );
    let body = body_of(&source, "__call(");
    let callee = body
        .find(read)
        .unwrap_or_else(|| panic!("no {read}:\n{body}"));
    let argument = body.find("@js_math_random").expect("the argument's call");
    assert!(callee < argument, "{member}: argument first\n{body}");
}

#[test]
fn a_private_field_is_read_before_the_arguments() {
    assert_read_first("#f: any = (x: any) => x;", "pfield.");
}

#[test]
fn a_private_getter_runs_before_the_arguments() {
    assert_read_first(
        "get #f(): any { return (x: any) => x; }",
        "@js_object_get_field_by_name_f64(",
    );
}
