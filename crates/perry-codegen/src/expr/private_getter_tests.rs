//! A read of an instance private getter calls the getter's body.

use crate::compile_module;

fn body_of(source: &str, method: &str) -> String {
    let file = "/nonexistent-perry-fixture-root/private_getter.ts";
    let ast = perry_parser::parse_typescript(source, file).unwrap();
    let hir = perry_hir::lower_module(&ast, "private_getter", file).unwrap();
    let options = crate::temp_root_coverage::entry_opts();
    let ir = String::from_utf8(compile_module(&hir, options).unwrap()).unwrap();
    ir.split("\ndefine ")
        .find(|f| f.lines().next().is_some_and(|l| l.contains(method)))
        .unwrap_or_else(|| panic!("no {method} in:\n{ir}"))
        .to_string()
}

fn direct_calls(body: &str) -> usize {
    body.lines()
        .filter(|l| l.contains("call double @perry_method_") && l.contains("__get_"))
        .count()
}

#[test]
fn a_getter_read_calls_the_body_and_keeps_the_checked_read_for_a_miss() {
    for read in ["o.#v", "o.#v()", "o.#v + 1"] {
        let body = body_of(
            &format!(
                "class K {{ n: any = 1; get #v(): any {{ return this.n; }}
                   read(o: any) {{ return {read}; }} }}
                 console.log(new K().read(new K()));"
            ),
            "__read(",
        );
        assert_eq!(direct_calls(&body), 1, "{read}:\n{body}");
        assert!(body.contains("pgetter.miss"), "{read}:\n{body}");
        assert!(body.contains("@js_private_guard_site("), "{read}:\n{body}");
        assert!(
            body.contains("@js_object_get_field_by_name_f64("),
            "{read}:\n{body}"
        );
    }
}

#[test]
fn a_static_getter_and_a_lone_setter_keep_the_checked_read() {
    for member in [
        "static get #v(): any { return 1; }",
        "set #v(x: any) { this.n = x; }",
    ] {
        let body = body_of(
            &format!(
                "class K {{ n: any = 1; {member} read(o: any) {{ return o.#v; }} }}
                 try {{ console.log(new K().read(K)); }} catch (e) {{ console.log(e); }}"
            ),
            "__read(",
        );
        assert_eq!(direct_calls(&body), 0, "{member}:\n{body}");
    }
}
