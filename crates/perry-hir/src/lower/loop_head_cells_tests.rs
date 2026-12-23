use super::*;

fn lower(source: &str) -> Module {
    let parsed = perry_parser::parse_typescript(source, "heads.ts").expect("parses");
    crate::lower::lower_module(&parsed, "heads", "heads.ts").expect("lowers")
}

/// The body of `function run() { ... }`.
fn run_body(source: &str) -> Vec<Stmt> {
    let module = lower(source);
    let f = module.functions.iter().find(|f| f.name == "run");
    f.expect("run").body.clone()
}

/// The ids the loop at `stmt` copies in front of its update.
fn copied(stmt: &Stmt) -> Vec<LocalId> {
    fn copies(e: &Expr, out: &mut Vec<LocalId>) {
        match e {
            Expr::Sequence(items) => items.iter().for_each(|e| copies(e, out)),
            Expr::LocalSet(id, value) => {
                if let Expr::Array(items, _) = value.as_ref() {
                    if matches!(items.as_slice(), [Expr::IndexGet { object, .. }]
                        if matches!(object.as_ref(), Expr::LocalGet(from) if from == id))
                    {
                        out.push(*id);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Some((_, _, Some(update), _)) = as_for(stmt) {
        copies(update, &mut out);
    }
    out.sort_unstable();
    out
}

fn copies_of(source: &str) -> usize {
    let body = run_body(source);
    let at = body.iter().position(|s| as_for(s).is_some()).expect("loop");
    copied(&body[at]).len()
}

#[test]
fn an_ordinary_counter_stays_a_local() {
    for source in [
        "function run(o: any) { for (let j = 0; j < 3; j++) { o.push(j); } }",
        "function run(o: any) { for (let j = 0; j < 3; j++) { o.push(() => j); } }",
        "function run(o: any) { for (let j = 0; j < 3; j++) { j += 1; o.push(() => j); } }",
        "function run(o: any) { for (let i = 0, k = 9; i < k; i++, k--) { o.push(() => i + k); } }",
        "function run(o: any) { let s = 0; for (let j = 0; j < 3; j++) { o.push(() => { s += j; }); } }",
    ] {
        assert_eq!(copies_of(source), 0, "{source}");
    }
}

#[test]
fn a_write_after_a_capture_makes_a_cell() {
    for source in [
        "function run(o: any) { for (let j = 0; j < 3; j++) { const b = () => { j += 1; }; b(); o.push(j); } }",
        "function run(o: any) { for (let j = 0; j < 3; j++) { o.push(() => j); j += 1; } }",
        "function run(o: any) { for (let j = 0; o.push(() => j), j < 3; j++) { j += 1; } }",
        "function run(o: any) { for (let j = 0; j < 3; o.push(() => j), j++) {} }",
        "function run(o: any) { for (let j = 0; (() => ++j < 5)(); ) { o.push(j); } }",
        "function run(o: any) { l: for (let j = 0; j < 3; j++) { o.push(() => j--); continue l; } }",
    ] {
        assert_eq!(copies_of(source), 1, "{source}");
    }
}

#[test]
fn no_closure_lists_a_cell_as_written() {
    let body = run_body(
        "function run(o: any) { for (let j = 0; j < 3; j++) { o.push(() => { j += 1; }); } }",
    );
    let text = format!("{body:?}");
    assert!(text.contains("mutable_captures: []"), "{text}");

    // `j += 1` in the closure is an element store; only the head update counts.
    assert!(
        !text.contains(" Update {") && !text.contains("(Update {"),
        "{text}"
    );
}

#[test]
fn both_bindings_of_a_two_part_head_are_copied() {
    assert_eq!(
        copies_of(
            "function run(o: any) { for (let i = 0, k = 9; i < k; i++, k--) { o.push(() => { i++; k--; }); } }"
        ),
        2
    );
}

#[test]
fn a_closure_of_the_head_keeps_the_binding_of_the_head() {
    let body = run_body(
        "function run(o: any) { for (let j = 0, w = () => { j += 10; return j; }; j < 3; j++) { o.push(w()); } }",
    );
    let at = body.iter().position(|s| as_for(s).is_some()).expect("loop");
    assert_eq!(copied(&body[at]).len(), 1);
    assert!(
        matches!(&body[at - 1], Stmt::Expr(Expr::LocalSet(id, _)) if [*id] == copied(&body[at])[..]),
        "the first iteration starts with a copy: {body:#?}"
    );
}

#[test]
fn a_destructured_head_is_one_binding_per_iteration() {
    let module = lower(
        "function run(o: any) { for (let { a } = { a: 0 }; a < 3; a++) { o.push(() => a); } }",
    );
    assert!(!module.classic_for_lexical_bindings.is_empty());
}

#[test]
fn a_method_on_the_value_of_a_cell_is_a_call() {
    let body = run_body(
        "function run(o: any) { for (let s: number[] = [1]; s.length; s.pop()) { o.push(() => { s = []; }); s.push(2); } }",
    );
    let text = format!("{body:?}");
    assert!(!text.contains("ArrayPush { array_id: 1"), "{text}");
    assert!(!text.contains("ArrayPop"), "{text}");
}
