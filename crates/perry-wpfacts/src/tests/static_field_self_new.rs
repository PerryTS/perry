//! A static field initializer that constructs its own capturing class
//! (`static mk = () => new Y(1)`, RenderResult's shape in a Next.js CJS
//! module) is lowered before the class registers its captures, so its
//! `new Y` gets the forwarded captures only from the end-of-body append. The
//! initializer stands twice, in the declaring body (the class evaluation runs
//! it) and in the class's `static_fields` (the one emitted definition of the
//! arrow); both must carry the append, or the arrow has two capture layouts
//! and the facts walk stops on "shared emitted closure capture layout
//! changed". The class is in a function that may run more than once (a CJS
//! module wrapper, a factory); a function-expression body and an arrow body
//! take different end-of-body passes.

use super::*;

fn static_arrow_forwards_the_captures(src: &str) {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let y = hir
        .classes
        .iter()
        .find(|c| c.name.starts_with('Y'))
        .expect("Y is lowered");
    let Some(perry_hir::Expr::Closure { captures, .. }) = y
        .static_fields
        .iter()
        .find(|f| f.name == "mk")
        .and_then(|f| f.init.as_ref())
    else {
        panic!("mk is a static arrow: {:#?}", y.static_fields);
    };
    assert_eq!(
        captures.len(),
        2,
        "the emitted mk captures the class binding and the forwarded F: {captures:?}"
    );
    // Walks every creation of the arrow against its emitted definition.
    compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
}

#[test]
fn static_arrow_new_self_in_a_function_expression_body() {
    static_arrow_forwards_the_captures(
        r#"
        const make = function () {
            var F = 7;
            class Y { static mk = () => new Y(1); v: number; constructor(e: number) { this.v = e + F; } }
            return Y.mk().v;
        };
        console.log(make(), make());
    "#,
    );
}

#[test]
fn static_arrow_new_self_in_an_arrow_body() {
    static_arrow_forwards_the_captures(
        r#"
        const make = () => {
            var F = 7;
            class Y { static mk = () => new Y(1); v: number; constructor(e: number) { this.v = e + F; } }
            return Y.mk().v;
        };
        console.log(make(), make());
    "#,
    );
}
