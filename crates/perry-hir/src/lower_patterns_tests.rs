use crate::ir::Module;

const SOURCE: &str = "function f([a, b], { c }) { return a + b + c; }\n\
                      const g = ([x], { y }) => x + y;\n\
                      console.log(f([1, 2], { c: 3 }) + g([4], { y: 5 }));\n";

fn lower() -> Module {
    let parsed = perry_parser::parse_typescript(SOURCE, "destruct.ts").expect("source parses");
    crate::lower::lower_module(&parsed, "destruct", "destruct.ts").expect("source lowers")
}

fn param_names(m: &Module) -> Vec<String> {
    let mut names: Vec<String> = m
        .functions
        .iter()
        .flat_map(|f| f.params.iter().map(|p| p.name.clone()))
        .collect();
    for stmt in &m.init {
        crate::walker::stmt_any_expr(stmt, &mut |e| {
            if let crate::ir::Expr::Closure { params, .. } = e {
                names.extend(params.iter().map(|p| p.name.clone()));
            }
            false
        });
    }
    names
}

/// The synthetic names of destructuring parameters are a function of the
/// module alone: lowering other modules first in the same process (or on the
/// same thread) does not renumber them, so the HIR hash keying the object
/// cache is the same for the same source (#12693).
#[test]
fn destructuring_param_names_do_not_depend_on_earlier_lowerings() {
    let first = lower();
    let second = lower();
    let names = param_names(&first);
    assert!(
        names.iter().any(|n| n.starts_with("__arr_destruct_"))
            && names.iter().any(|n| n.starts_with("__obj_destruct_")),
        "fixture has synthetic destructuring names: {names:?}"
    );
    assert_eq!(names, param_names(&second));
    assert_eq!(
        crate::stable_hash::hash_module(&first),
        crate::stable_hash::hash_module(&second)
    );
}

/// `Param::is_pattern` holds exactly for the destructuring parameters, on
/// functions and on arrows: `f([a, b], { c })` and `([x], { y }) => ...`.
#[test]
fn is_pattern_marks_exactly_the_destructuring_params() {
    let m = lower();
    let mut flags: Vec<bool> = m
        .functions
        .iter()
        .flat_map(|f| f.params.iter().map(|p| p.is_pattern()))
        .collect();
    for stmt in &m.init {
        crate::walker::stmt_any_expr(stmt, &mut |e| {
            if let crate::ir::Expr::Closure { params, .. } = e {
                flags.extend(params.iter().map(|p| p.is_pattern()));
            }
            false
        });
    }
    assert_eq!(flags, vec![true, true, true, true]);
    let plain =
        perry_parser::parse_typescript("function h(a, b = 1, ...c) { return a; }\n", "plain.ts")
            .expect("source parses");
    let m = crate::lower::lower_module(&plain, "plain", "plain.ts").expect("source lowers");
    assert!(
        m.functions
            .iter()
            .flat_map(|f| f.params.iter())
            .all(|p| !p.is_pattern())
    );
}

/// `x?: T` counts towards `length` on every kind of function; an initializer
/// ends it, also one that is `undefined`.
#[test]
fn expected_argument_count_counts_optional_params() {
    let lower = |source: &str| {
        let parsed = perry_parser::parse_typescript(source, "optional.ts").expect("source parses");
        crate::lower::lower_module(&parsed, "optional", "optional.ts").expect("source lowers")
    };
    let m = lower(
        "function a2(a: any, b?: any) {}\n\
         function b2(a?: any, b?: any, c = 1, d?: any) {}\n\
         function c1(a?: any, ...rest: any[]) {}\n\
         function d1(a: any, b = undefined) {}\n\
         function e2(a: any, b?: any) { return arguments.length; }\n\
         function f2<T>(a: T, b?: T) { return a; }\n\
         f2<number>(1);\n\
         class K { constructor(public x: any, private y?: any) {} m(a?: any) {} static s(a: any, b?: any) {} }\n",
    );
    let length = |f: &crate::ir::Function| crate::ir::expected_argument_count(&f.params);
    for f in &m.functions {
        let expected = f.name.as_bytes()[1] - b'0';
        assert_eq!(length(f), u32::from(expected), "{}", f.name);
    }
    let class = m.classes.iter().find(|c| c.name == "K").expect("class K");
    assert_eq!(length(class.constructor.as_ref().expect("constructor")), 2);
    assert_eq!(length(&class.methods[0]), 1);
    assert_eq!(length(&class.static_methods[0]), 2);

    // The two run alike and differ in `length`, which the object cache keys on.
    assert_ne!(
        crate::stable_hash::hash_module(&lower("export function f(a?: any) {}")),
        crate::stable_hash::hash_module(&lower("export function f(a: any = undefined) {}"))
    );
}
