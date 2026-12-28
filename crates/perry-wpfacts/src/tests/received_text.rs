//! What an argument-type error's message runs on the argument it names
//! (`Protocol::ShallowInspect`): node lib/internal/errors.js
//! `determineSpecificType`, and for a value it cannot name so
//! lib/internal/util/inspect.js `inspect(value, { depth: -1 })`.
use super::*;

/// The kinds of field `h.v`, a String that a hook of `o` replaces with a
/// Number, after a call that rejects `o`.
fn after(decls: &str, o: &str) -> String {
    let pf = facts(&format!(
        "import * as crypto from \"node:crypto\";\nclass H {{ v: any = \"\"; }}\nconst h = new H();\n\
         {decls}\nconst o: any = {o};\n\
         try {{ crypto.randomBytes(o); }} catch {{}}\nconsole.log(h.v);\n"
    ));
    let d = pf.dump_text();
    let line = d.lines().find(|l| l.contains(" F v ")).expect("field v");
    let kind = line.split(" kind=").nth(1).expect("a kind");
    kind.split(' ').next().unwrap_or_default().to_owned()
}

const RUN: &str = "num|str";
const NOT_RUN: &str = "str";

#[test]
fn a_function_is_named_by_its_own_name() {
    assert_eq!(
        after(
            "class F { static get name(): any { h.v = 1; return \"F\"; } }",
            "F"
        ),
        RUN
    );
    assert_eq!(
        after(
            "class F { static get other(): any { h.v = 1; return \"F\"; } }",
            "F"
        ),
        NOT_RUN
    );
}

#[test]
fn the_text_of_a_functions_name_is_taken() {
    assert_eq!(
        after(
            "class F { static name: any = { toString() { h.v = 1; return \"F\"; } }; }",
            "F"
        ),
        RUN
    );
    assert_eq!(
        after(
            "class F { static other: any = { toString() { h.v = 1; return \"F\"; } }; }",
            "F"
        ),
        NOT_RUN
    );
}

#[test]
fn the_constructor_is_read() {
    assert_eq!(
        after(
            "",
            "{ get constructor() { h.v = 1; return { name: \"N\" }; } }"
        ),
        RUN
    );
    assert_eq!(
        after("", "{ get other() { h.v = 1; return { name: \"N\" }; } }"),
        NOT_RUN
    );
}

#[test]
fn the_constructors_name_is_read() {
    assert_eq!(
        after(
            "class C { static get name(): any { h.v = 1; return \"C\"; } }",
            "new C()"
        ),
        RUN
    );
    assert_eq!(
        after(
            "class C { static get other(): any { h.v = 1; return \"C\"; } }",
            "new C()"
        ),
        NOT_RUN
    );
}

#[test]
fn the_text_of_the_constructors_name_is_taken() {
    assert_eq!(
        after(
            "class C { static get name(): any { return { toString() { h.v = 1; return \"C\"; } }; } }",
            "new C()"
        ),
        RUN
    );
    assert_eq!(
        after(
            "class C { static get name(): any { return { other() { h.v = 1; return \"C\"; } }; } }",
            "new C()"
        ),
        NOT_RUN
    );
}

#[test]
fn a_constructor_that_is_a_proxy_runs_its_get_trap() {
    assert_eq!(
        after(
            "",
            "{ constructor: new Proxy({ name: \"N\" }, { get() { h.v = 1; return \"N\"; } }) }"
        ),
        RUN
    );
    assert_eq!(
        after(
            "",
            "{ constructor: new Proxy({ name: \"N\" }, { set() { h.v = 1; return true; } }) }"
        ),
        NOT_RUN
    );
}

#[test]
fn a_constructor_that_is_a_proxy_runs_its_has_trap() {
    assert_eq!(
        after(
            "",
            "{ constructor: new Proxy({ name: \"N\" }, { has() { h.v = 1; return true; } }) }"
        ),
        RUN
    );
    assert_eq!(
        after(
            "",
            "{ constructor: new Proxy({ name: \"N\" }, { deleteProperty() { h.v = 1; return true; } }) }"
        ),
        NOT_RUN
    );
}

#[test]
fn an_unnamed_value_runs_its_custom_inspection() {
    assert_eq!(
        after(
            "",
            "{ constructor: 0, [Symbol.for(\"nodejs.util.inspect.custom\")]() { h.v = 1; return \"\"; } }"
        ),
        RUN
    );
    assert_eq!(
        after(
            "",
            "{ constructor: 0, [Symbol.for(\"other\")]() { h.v = 1; return \"\"; } }"
        ),
        NOT_RUN
    );
}

#[test]
fn an_unnamed_value_is_named_by_a_constructor_on_its_chain() {
    assert_eq!(
        after(
            "class C { static get name(): any { h.v = 1; return \"C\"; } }",
            "Object.create(C.prototype, { constructor: { value: undefined } })"
        ),
        RUN
    );
    assert_eq!(
        after(
            "class C { static get other(): any { h.v = 1; return \"C\"; } }",
            "Object.create(C.prototype, { constructor: { value: undefined } })"
        ),
        NOT_RUN
    );
}

#[test]
fn an_unnamed_value_reads_its_string_tag() {
    assert_eq!(
        after(
            "",
            "{ constructor: 0, get [Symbol.toStringTag]() { h.v = 1; return \"T\"; } }"
        ),
        RUN
    );
    assert_eq!(
        after(
            "",
            "{ constructor: 0, get [Symbol.iterator]() { h.v = 1; return \"T\"; } }"
        ),
        NOT_RUN
    );
}

#[test]
fn an_unnamed_error_reads_its_cause() {
    assert_eq!(
        after(
            "class E extends Error { get cause(): any { h.v = 1; return 0; } }\nE.prototype.constructor = undefined as any;",
            "new E()"
        ),
        RUN
    );
    assert_eq!(
        after(
            "class E extends Error { get other(): any { h.v = 1; return 0; } }\nE.prototype.constructor = undefined as any;",
            "new E()"
        ),
        NOT_RUN
    );
}

/// Control: of a value that is no typed array the text has no `length`.
#[test]
fn an_unnamed_object_does_not_read_its_length() {
    assert_eq!(
        after(
            "class A { get length(): any { h.v = 1; return 1; } }\nA.prototype.constructor = undefined as any;",
            "new A()"
        ),
        NOT_RUN
    );
}

#[test]
fn an_unnamed_typed_array_reads_its_length() {
    assert_eq!(
        after(
            "class A extends Uint8Array { get length(): any { h.v = 1; return 1; } }\nA.prototype.constructor = undefined as any;",
            "new A(1)"
        ),
        RUN
    );
    assert_eq!(
        after(
            "class A extends Uint8Array { get other(): any { h.v = 1; return 1; } }\nA.prototype.constructor = undefined as any;",
            "new A(1)"
        ),
        NOT_RUN
    );
}

/// The negative control of the kinds: an ordinary class instance runs none.
#[test]
fn an_ordinary_instance_runs_nothing() {
    assert_eq!(
        after("class C { x = 1; m() { h.v = 1; } }", "new C()"),
        NOT_RUN
    );
}

/// `getClassBase`: a class the custom inspection returns is shown with the
/// name of the class it extends.
#[test]
fn a_shown_class_reads_the_name_of_its_parent() {
    let shown = "{ constructor: 0, [Symbol.for(\"nodejs.util.inspect.custom\")]() { return D; } }";
    let parent = |key: &str| {
        format!(
            "class B {{ static get {key}(): any {{ h.v = 1; return \"B\"; }} }}\nclass D extends B {{}}"
        )
    };
    assert_eq!(after(&parent("name"), shown), RUN);
    assert_eq!(after(&parent("other"), shown), NOT_RUN);
}
