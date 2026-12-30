//! Arrays that unknown code may hold (`BindingFacts::unheld_arrays`): where
//! interpreted code may run, a walk rests on the program's iteration claim
//! only for the arrays that code cannot reach.

use super::*;
use crate::FactsConfig;

const PROGRAM: &str = r#"
    function first(a: any) { for (const x of a) console.log(x); }
    function second(a: any) { for (const x of a) console.log(x); }
    function third(a: any) { for (const x of a) console.log(x); }
    const own: any = [1, 2];
    const given: any = [[3, 4]];
    const text = process.argv[2];
    BODY
    first(own);
    second(given);
    third(given[0]);
"#;

/// (`arrays_may_be_held`, `unheld_arrays` of the three parameters).
fn unheld(body: &str, linked: bool) -> (bool, [bool; 3]) {
    let src = PROGRAM.replace("BODY", body);
    let cfg = FactsConfig {
        dynamic_code: linked.then(|| "E14 test: new Function(...) @ t.ts".into()),
        ..Default::default()
    };
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = facts_with(&src, cfg);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let of = |func: &str| {
        let f = hir.functions.iter().find(|f| f.name == func);
        let id = f.expect("function").params[0].id;
        let local = mb.locals.iter().find(|(l, _)| *l == id);
        local.expect("parameter").1.unheld_arrays
    };
    (
        pf.arrays_may_be_held,
        [of("first"), of("second"), of("third")],
    )
}

#[test]
fn an_array_handed_to_interpreted_code_is_held_with_its_elements() {
    let got = unheld("new Function(\"a\", text)(given);", true);
    assert_eq!(got, (true, [true, false, false]));
}

#[test]
fn an_array_on_the_global_object_is_held() {
    let got = unheld(
        "(globalThis as any).shared = given; new Function(text)();",
        true,
    );
    assert_eq!(got, (true, [true, false, false]));
}

#[test]
fn a_value_interpreted_code_made_is_not_unheld() {
    let got = unheld("first(new Function(text)());", true);
    assert!(got.0 && !got.1[0], "{got:?}");
}

#[test]
fn without_interpreted_code_no_walk_asks() {
    assert!(!unheld("", false).0);
}
