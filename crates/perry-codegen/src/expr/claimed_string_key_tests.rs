//! A property key that is only declared a string: the keyed read accepts a key
//! of any kind when its probe declines, and the delete tests the tag of the key.

fn body_of_run(key: &str) -> String {
    let source = format!(
        r#"
        function run(names: string[], text: string, error: any, at: number, table: any): any {{
            const read = table[{key}];
            table[{key}] = at;
            return delete table[{key}] ? read : at;
        }}
        console.log(run(["a"], "a", new Error("a"), 0, {{ a: 1 }}));
        "#
    );
    let ast = perry_parser::parse_typescript(&source, "claimed_key.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "claimed_key", "claimed_key.ts").unwrap();
    let options = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let ir = String::from_utf8(crate::compile_module(&hir, options).unwrap()).unwrap();
    let is_generic_run = |function: &&str| {
        let header = function.lines().next().unwrap();
        header.contains("@perry_fn_claimed_key__run$generic(")
    };
    let body = ir.split("\ndefine ").find(is_generic_run).unwrap();
    body.split("\n}").next().unwrap().to_string()
}

/// (a read accepts any key, the delete accepts any key). The read of the key
/// itself (`text[at]`) can be a keyed read too.
fn accepts_any_key(key: &str) -> (bool, bool) {
    let body = body_of_run(key);
    let reads: Vec<_> = body
        .lines()
        .filter(|line| line.contains("call double @js_object_get_keyed_slow("))
        .collect();
    assert!(!reads.is_empty(), "no keyed read of {key}:\n{body}");
    assert!(
        body.contains("@js_object_delete_field_value("),
        "no string delete of {key}:\n{body}"
    );
    (
        reads.iter().any(|line| line.contains("i32 1)")),
        body.contains("@js_object_delete_dynamic_value("),
    )
}

#[test]
fn a_key_that_is_only_declared_a_string_may_be_any_value() {
    for key in ["names[at]", "text[at]", "error.message", "error.name"] {
        assert_eq!(accepts_any_key(key), (true, true), "{key}");
    }
}

#[test]
fn a_key_that_is_a_string_by_construction_keeps_the_string_forms() {
    assert_eq!(accepts_any_key("String(at)"), (false, false));
}

#[test]
fn a_character_of_an_element_is_read_by_the_entry_that_tests_the_receiver() {
    let body = body_of_run("names[at][0]");
    assert!(body.contains("@js_string_index_get_boxed("), "{body}");
}

#[test]
fn a_store_under_a_claimed_key_takes_the_keyed_store() {
    let body = body_of_run("names[at]");
    assert!(body.contains("@js_put_value_set_dynamic("), "{body}");
}
