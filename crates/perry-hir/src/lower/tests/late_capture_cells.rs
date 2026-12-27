//! A class in a function that reads a binding declared after it holds the
//! binding, not its value (`lower::late_capture_cells`).

fn lower(source: &str) -> crate::ir::Module {
    let ast = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    super::lower_module(&ast, "t", "t.ts").expect("source lowers")
}

fn body(src: &str) -> String {
    let hir = lower(src);
    let f = hir
        .functions
        .iter()
        .find(|f| f.name == "f")
        .expect("function f");
    format!("{:?}", f.body).replace(' ', "")
}

#[test]
fn a_later_binding_is_a_cell_from_the_start_of_its_block() {
    let body =
        body("function f() { class C { get() { return a; } } const a = 1; return new C(); }");
    let cell = body
        .find("init:Some(Array([],None))")
        .expect("an empty cell");
    let class = body.find("ClassExprFresh").expect("the class");
    let store = body.find("IndexSet").expect("the declaration's store");
    assert!(cell < class && class < store, "{body}");
    assert!(!body.contains("PreallocateTdzBoxes"), "{body}");
}

#[test]
fn a_binding_that_never_changes_is_copied() {
    let body =
        body("function f() { const a = 1; class C { get() { return a; } } return new C(); }");
    assert!(!body.contains("Array("), "{body}");
    assert!(!body.contains("RefreshClassExprCaptures"), "{body}");
}

#[test]
fn a_block_makes_its_own_cell_each_time_it_runs() {
    let body = body(
        "function f() { for (let i = 0; i < 2; i++) { class C { get() { return a; } } const a = i; new C(); } }",
    );
    let head = body.find("For{").expect("the loop");
    let cell = body.find("Array([],None)").expect("an empty cell");
    assert!(head < cell, "{body}");
}

#[test]
fn a_class_member_reads_the_cell_with_a_dead_zone_check() {
    let hir =
        lower("function f() { class C { get() { return a; } } const a = 1; return new C(); }");
    let class = hir.classes.iter().find(|c| c.name == "C").expect("class C");
    let get = format!("{:?}", class.methods[0].body);
    assert!(get.contains(crate::tdz_check::TDZ_THROW), "{get}");
}

#[test]
fn a_class_member_is_a_declaring_function_too() {
    let hir = lower(
        "class K { m() { let z = 1; class C { up() { z = z + 1; } } new C().up(); return z; } }",
    );
    let class = hir.classes.iter().find(|c| c.name == "K").expect("class K");
    let m = format!("{:?}", class.methods[0].body);
    assert!(
        m.contains("Array([Integer(1)]") || m.contains("Array([Number(1.0)]"),
        "{m}"
    );
}

/// Whether a class is the first evaluation is asked without a dead-zone check:
/// the read that follows has it.
#[test]
fn the_first_evaluation_test_does_not_throw() {
    let hir = lower(
        "function f() { class A { m() { return C; } } g(); class C { static v = 1; } \
         function g() { return C.v; } return new A(); }",
    );
    let text = format!("{hir:?}");
    let mut tests = 0;
    for (at, _) in text.match_indices("ClassIsFirstEvaluation { value: ") {
        let test = &text[at..];
        let test = &test[..test.find("template:").expect("a template")];
        assert!(!test.contains("js_throw_reference_error_tdz"), "{test}");
        tests += usize::from(test.contains("length"));
    }
    assert!(tests > 0, "g tests the cell: {text}");
}

/// `n` classes in one function, each naming the three after it.
fn classes_that_name_each_other(n: usize) -> String {
    (0..n)
        .map(|i| {
            let [a, b, c] = [1, 2, 5].map(|k| (i + k) % n);
            format!(
                "class C{i} {{ make() {{ return [new C{a}(), new C{b}(), k{c}]; }} }} \
                 const k{i} = {i}; "
            )
        })
        .collect()
}

/// The captures all snapshots in `hir` name together, and the snapshots.
fn snapshots(hir: &crate::ir::Module) -> (usize, usize) {
    let text = format!("{:?} {:?}", hir.functions, hir.init);
    let lists = text.split("RegisterClassCaptures {").skip(1);
    let sizes: Vec<usize> = lists
        .map(|list| {
            list[..list.find(']').expect("the list ends")]
                .matches("LocalGet(")
                .count()
        })
        .collect();
    (sizes.iter().sum(), sizes.len())
}

/// A class holds the cell of each binding that changes later, so one snapshot
/// is enough: a refresh after each declaration would make the function grow
/// with the cube of the number of classes.
#[test]
fn a_class_declaration_records_its_captures_once() {
    for n in [6, 24] {
        let classes = classes_that_name_each_other(n);
        for source in [
            format!("function f() {{ {classes} return C0; }}"),
            format!("(function () {{ {classes} globalThis.c = C0; }})();"),
            format!("const f = (o) => {{ {classes} o.c = C0; }}; f({{}}); f({{}});"),
        ] {
            let (captures, lists) = snapshots(&lower(&source));
            assert_eq!(lists, n, "one snapshot for each class: {source}");
            assert!(captures <= n * 2 * n, "{captures} captures: {source}");
        }
    }
}

#[test]
fn a_run_once_class_records_its_captures_where_it_is_evaluated() {
    let hir = lower(
        "(function () { const a = [1]; class C { get() { return [a, b]; } } const b = [2]; \
         globalThis.c = C; })();",
    );
    let init = format!("{:?}", hir.init);
    let [a, class, b] = ["name: \"a\"", "RegisterClassCaptures", "IndexSet"]
        .map(|text| init.find(text).unwrap_or_else(|| panic!("{text}: {init}")));
    assert!(a < class && class < b, "{init}");
}

/// `new (class { … })()` constructs the class value it has just evaluated.
#[test]
fn a_class_expression_constructed_at_once_holds_the_cell() {
    let late =
        body("function f() { const k = new (class { m = () => a; })(); const a = 1; return k; }");
    let cell = late
        .find("init:Some(Array([],None))")
        .expect("an empty cell");
    let class = late.find("NewDynamic{").expect("the construction");
    let store = late.find("IndexSet").expect("the declaration's store");
    assert!(cell < class && class < store, "{late}");

    let settled = body("function f() { const a = 1; return new (class { m = () => a; })(); }");
    assert!(!settled.contains("Array("), "{settled}");
}
