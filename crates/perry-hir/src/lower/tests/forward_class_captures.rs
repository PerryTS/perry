//! A class member (method, accessor, constructor, instance field initializer)
//! that names a later class declaration of the same scope reads that class's
//! binding when it runs, like an earlier closure does (`const read = () => C`).
//!
//! The class is evaluated before the binding has a value, so it cannot hold a
//! copy: the binding becomes a cell made at the start of its block, and the
//! class holds the cell. This covers an inner block that has left scope by the
//! time `C` initializes, several evaluations of the same declaration, and
//! instances created before `C` initializes, without repairing anything later.
//!
//! The scoping is exact: a catch clause or a block is no other function, and a
//! later class of the same name in an enclosing scope or function has a cell of
//! its own.
//!
//! The tests below read the lowered HIR for what the program can observe:
//! what each class captures, and what its methods read the later class
//! through.

fn lower(source: &str) -> crate::ir::Module {
    let ast = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    super::lower_module(&ast, "t", "t.ts").expect("source lowers")
}

/// The debug text without whitespace and without each `Return`'s source
/// offset (`Return(value,offset)` reads `Return(value)`): the assertions
/// compare the shape of what a body reads, not where it stands.
fn strip(debug: String) -> String {
    let text: String = debug.chars().filter(|ch| !ch.is_whitespace()).collect();
    let bytes = text.as_bytes();
    let mut cuts = Vec::new();
    for (at, _) in text.match_indices("Return(") {
        if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
            continue;
        }
        let open = at + "Return".len();
        let mut depth = 0usize;
        let mut close = open;
        for (i, &b) in bytes.iter().enumerate().skip(open) {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let digits = text[..close]
            .bytes()
            .rev()
            .take_while(u8::is_ascii_digit)
            .count();
        if digits > 0 && bytes[close - digits - 1] == b',' {
            cuts.push((close - digits - 1, close));
        }
    }
    cuts.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (from, to) in cuts {
        out.push_str(&text[copied..from]);
        copied = to;
    }
    out.push_str(&text[copied..]);
    out
}

fn main_body(module: &crate::ir::Module) -> String {
    let function = module
        .functions
        .iter()
        .find(|f| f.name == "main")
        .expect("fixture declares function main");
    strip(format!("{:?}", function.body))
}

fn class_text(module: &crate::ir::Module, name: &str) -> String {
    let class = module
        .classes
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("fixture declares class {name}"));
    strip(format!("{class:?}"))
}

/// The local id `Let{id:N,name:"<name>"` declares, first occurrence.
fn local_id(body: &str, name: &str) -> String {
    let marker = format!(",name:\"{name}\"");
    let at = body
        .find(&marker)
        .unwrap_or_else(|| panic!("`{name}` is declared in the body: {body}"));
    let digits: String = body[..at]
        .chars()
        .rev()
        .take_while(|ch| ch.is_ascii_digit())
        .collect();
    digits.chars().rev().collect()
}

/// The local id that the arrow function bound to `name` returns.
fn returned_local(body: &str, name: &str) -> String {
    let rest = &body[body
        .find(&format!(",name:\"{name}\""))
        .unwrap_or_else(|| panic!("`{name}` is declared in the body: {body}"))..];
    let read = "body:[Return(Some(LocalGet(";
    rest[rest.find(read).expect("the closure returns a local") + read.len()..]
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .collect()
}

/// Every capture list `RegisterClassCaptures` records for `class`.
fn registered_captures(body: &str, class: &str) -> Vec<String> {
    let marker = format!("RegisterClassCaptures{{class_name:\"{class}\",captures:[");
    body.match_indices(&marker)
        .map(|(at, _)| {
            let rest = &body[at + marker.len()..];
            rest[..rest.find(']').expect("capture list ends")].to_string()
        })
        .collect()
}

/// Asserts that local `id` is a cell, empty until its declaration runs.
fn assert_cell(body: &str, id: &str, name: &str) {
    let cell = format!(
        "Let{{id:{id},name:\"{name}\",ty:Array(Any),mutable:false,init:Some(Array([],None))"
    );
    assert!(body.contains(&cell), "`{name}` is an empty cell: {body}");
}

/// The read of the cell `object`.
fn cell_read(object: &str) -> String {
    format!("IndexGet{{object:{object},index:Integer(0)")
}

/// `Holder` holds the cell of the later class `C`, and so does the earlier
/// closure; nothing repairs the class after `C` initializes.
fn assert_holder_reads_c_through_its_cell(source: &str) {
    let module = lower(source);
    let body = main_body(&module);
    let holder = class_text(&module, "Holder");
    let c = local_id(&body, "C");
    assert_cell(&body, &c, "C");
    assert!(
        holder.contains("ClassEnvGet") && !holder.contains("ClassRef(\"C\")"),
        "Holder reads C from what it holds: {holder}"
    );
    let registered = registered_captures(&body, "Holder");
    assert!(
        !registered.is_empty() && registered.iter().all(|r| *r == format!("LocalGet({c})")),
        "Holder holds the cell itself: {body}"
    );
    assert!(
        !body.contains("RefreshClassExprCaptures{"),
        "nothing refreshes Holder: {body}"
    );
    assert!(
        body.contains(&format!("captures:[{c}]")),
        "the earlier closure captures the same cell: {body}"
    );
}

#[test]
fn loop_body_class_naming_a_later_class_reads_it_through_its_cell() {
    assert_holder_reads_c_through_its_cell(
        "function main() { const out = []; for (let i = 0; i < 2; i++) { \
         const read = () => C; class Holder { value() { return C; } } class C {} \
         out.push([new Holder().value() === C, read() === C]); } return out; }",
    );
}

#[test]
fn nested_block_class_naming_a_later_class_reads_it_through_its_cell() {
    assert_holder_reads_c_through_its_cell(
        "function main() { { const read = () => C; class Holder { value() { return C; } } \
         class C {} return [new Holder().value() === C, read() === C]; } }",
    );
}

#[test]
fn class_in_an_inner_block_copies_its_own_captures_and_holds_the_later_class_cell() {
    // `x` has left scope by the time `C` initializes, and never changes: the
    // class holds its value, next to the cell of `C`.
    let module = lower(
        "function main() { for (let i = 0; i < 1; i++) { \
         const read = () => C, classes = []; \
         { const x = i; class Holder { value() { return [x, C]; } } classes.push(Holder); } \
         class C {} const H = classes[0]; \
         return [new H().value()[1] === C, read() === C]; } }",
    );
    let body = main_body(&module);
    let holder = class_text(&module, "Holder");
    let x = local_id(&body, "x");
    let c = local_id(&body, "C");
    assert_cell(&body, &c, "C");
    assert_eq!(
        registered_captures(&body, "Holder"),
        vec![format!("LocalGet({c}),LocalGet({x})")],
        "Holder holds C's cell and `x`: {body}"
    );
    assert!(
        !holder.contains("ClassRef(\"C\")") && holder.contains("ClassEnvGet"),
        "Holder reads both from what it holds: {holder}"
    );
    assert!(
        !body.contains("RefreshClassExprCaptures{"),
        "nothing refreshes Holder: {body}"
    );
}

#[test]
fn every_evaluation_of_a_class_in_an_inner_loop_reads_the_later_class_through_its_cell() {
    assert_holder_reads_c_through_its_cell(
        "function main() { for (let outer = 0; outer < 1; outer++) { \
         const read = () => C, classes = []; \
         for (let j = 0; j < 2; j++) { class Holder { value() { return C; } } classes.push(Holder); } \
         class C {} const A = classes[0], B = classes[1]; \
         return [new A().value() === C, new B().value() === C]; } }",
    );
}

#[test]
fn class_with_an_evaluated_parent_reads_the_later_class_through_its_cell_for_early_instances() {
    // `new Holder()` runs before `C` initializes; an instance holds
    // the cell, not a copy of what was in it.
    assert_holder_reads_c_through_its_cell(
        "function main() { for (let i = 0; i < 1; i++) { \
         const read = () => C; class Holder extends Error { value() { return C; } } \
         const early = new Holder(); class C {} \
         return [early.value() === C, read() === C]; } }",
    );
}

#[test]
fn class_naming_an_earlier_class_still_captures_it() {
    let module = lower(
        "function main() { const out = []; for (let i = 0; i < 2; i++) { \
         class C {} const read = () => C; class Holder { value() { return C; } } \
         out.push([new Holder().value() === C, read() === C]); } return out; }",
    );
    let body = main_body(&module);
    let c = local_id(&body, "C");
    assert_eq!(
        registered_captures(&body, "Holder"),
        vec![format!("LocalGet({c})")],
        "a backward reference is initialized when the capture is taken: {body}"
    );
    assert!(
        !body.contains("RefreshClassExprCaptures{"),
        "nothing needs refreshing: {body}"
    );
}

#[test]
fn class_in_a_nested_closure_naming_a_later_class_of_the_outer_function_captures_it_live() {
    // The closure runs after `C` initialized, and reads the same cell the
    // earlier closure does.
    let module = lower(
        "function main() { const read = () => C; \
         const make = () => { class Holder { value() { return C; } } return Holder; }; \
         class C {} return [make(), read()]; }",
    );
    let body = main_body(&module);
    let c = local_id(&body, "C");
    assert_eq!(
        registered_captures(&body, "Holder")
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from([format!("LocalGet({c})")]),
        "the class captures C's cell: {body}"
    );
    assert_cell(&body, &c, "C");
}

#[test]
fn generator_with_a_parameter_default_naming_a_later_class_captures_it() {
    // The default is evaluated by the generator's own call, in its
    // activation, so the generator must be a closure over C's binding.
    for default in ["value = C", "{ a: value = C } = {}", "value = () => C"] {
        let module = lower(&format!(
            "function main() {{ for (let i = 0; i < 1; i++) {{ \
             function* read({default}) {{ yield value; }} class C {{}} return read; }} }}"
        ));
        let body = main_body(&module);
        let c = local_id(&body, "C");
        assert!(
            body.contains("is_generator:true") && body.contains(&format!("captures:[{c}]")),
            "generator with default `{default}` must be a closure capturing C: {body}"
        );
        assert!(
            !body.contains("FuncRef("),
            "generator with default `{default}` must not take the captureless path: {body}"
        );
    }
}

#[test]
fn generator_without_outer_references_stays_captureless() {
    let module = lower(
        "function main() { for (let i = 0; i < 1; i++) { \
         function* read(value = 1) { yield value; } class C {} return read; } }",
    );
    let body = main_body(&module);
    // The block binds the name, so the generator is a closure, made anew in
    // each iteration, and it captures nothing.
    assert!(
        body.contains(",captures:[],mutable_captures:[],") && body.contains("is_generator:true"),
        "{body}"
    );
}

/// `Holder` holds a closure that was created while the class definition was
/// evaluated (a computed key, the heritage, a static initializer) and that
/// reads the later class `C`: it is a closure over C's own binding, so it
/// observes the evaluated class, not the class template. The binding is a cell
/// when a member of `Holder` reads it too, and a pre-allocated box otherwise.
fn assert_definition_time_closure_reads_c_live(source: &str) {
    let module = lower(source);
    let body = main_body(&module);
    let holder = class_text(&module, "Holder");
    let c = local_id(&body, "C");
    let bare = format!("body:[Return(Some(LocalGet({c})))],captures:[{c}]");
    if holder.contains("ClassEnvGet") {
        assert_cell(&body, &c, "C");
        assert!(
            body.contains(&cell_read(&format!("LocalGet({c})"))),
            "the closure made while Holder is defined reads C's cell: {body}"
        );
        // The class has its own copy of that closure.
        assert!(
            !body.contains(&bare) && !holder.contains(&bare),
            "no closure returns the cell itself: {body} {holder}"
        );
    } else {
        assert!(
            body.contains(&format!("PreallocateTdzBoxes([{c}])")),
            "C's binding is a pre-allocated box: {body}"
        );
        assert!(
            body.contains(&bare) || holder.contains(&bare),
            "the closure made while Holder is defined reads C's box: {body} {holder}"
        );
    }
    assert!(!holder.contains("ClassRef(\"C\")"), "{holder}");
}

#[test]
fn closure_in_a_computed_key_reads_the_later_class_live() {
    let source = "function main() { let read; \
         const Holder = class { [(read = () => C, \"value\")]() { return C; } }; \
         class C extends Error {} return [read() === C, new Holder().value() === C]; }";
    assert_definition_time_closure_reads_c_live(source);
    let holder = class_text(&lower(source), "Holder");
    assert!(
        holder.contains("ClassEnvGet"),
        "the member body reads C from what Holder holds: {holder}"
    );
}

#[test]
fn closure_in_a_heritage_expression_reads_the_later_class_live() {
    assert_definition_time_closure_reads_c_live(
        "function main() { let read; \
         class Holder extends (read = () => C, Object) { value() { return C; } } \
         class C extends Error {} return [read() === C, new Holder().value() === C]; }",
    );
}

#[test]
fn closure_in_a_static_initializer_reads_the_later_class_live() {
    assert_definition_time_closure_reads_c_live(
        "function main() { let read; \
         class Holder { static seed = (read = () => C, 1); value() { return C; } } \
         class C extends Error {} return [read() === C, new Holder().value() === C]; }",
    );
}

#[test]
fn closure_in_a_class_declarations_computed_key_reads_a_capturing_later_class_live() {
    // `C` captures the parameter `n`, so it is a per-evaluation class value:
    // the closure made while `Holder` is declared must read that value.
    let source = "function main(n) { let read; \
         class Holder { [(read = () => C, \"value\")]() {} } \
         class C { value() { return n; } } return read() === C; } main(1);";
    assert_definition_time_closure_reads_c_live(source);
}

#[test]
fn closure_in_a_class_declarations_computed_key_reads_a_plain_later_class_live() {
    // Whether `C` is evaluated is not predicted: a plain class is registered
    // like any other later binding, and its declaration initializes the box
    // with the template, which is the class itself.
    assert_definition_time_closure_reads_c_live(
        "function main() { let read; \
         class Holder { [(read = () => C, \"value\")]() {} } \
         class C {} return read() === C; }",
    );
}

#[test]
fn subclass_of_a_capturing_class_read_by_an_earlier_closure_is_registered() {
    // `Base` captures `n`, which makes `Base`, and with it `Derived`, a
    // per-evaluation class value. `Derived` has no member naming it and no
    // syntax of its own that says so.
    let module = lower(
        "function main(n) { const read = () => Derived; \
         class Base { value() { return n; } } class Derived extends Base {} \
         return read() === Derived; } main(7);",
    );
    let body = main_body(&module);
    let derived = local_id(&body, "Derived");
    assert!(
        body.contains(&format!("PreallocateTdzBoxes([{derived}])")),
        "Derived's binding is a pre-allocated box the closure reads: {body}"
    );
    assert!(
        body.contains(&format!(
            "body:[Return(Some(LocalGet({derived})))],captures:[{derived}]"
        )),
        "the earlier closure reads Derived's box: {body}"
    );
}

#[test]
fn plain_later_class_read_by_an_earlier_closure_is_registered() {
    let module = lower("function main() { const read = () => C; class C {} return read() === C; }");
    let body = main_body(&module);
    let c = local_id(&body, "C");
    assert!(
        body.contains(&format!("PreallocateTdzBoxes([{c}])"))
            && body.contains(&format!(
                "body:[Return(Some(LocalGet({c})))],captures:[{c}]"
            )),
        "the closure reads C's box: {body}"
    );
}

#[test]
fn later_class_read_only_by_a_member_body_is_not_registered() {
    // A member names the later class statically (it is hidden while the
    // member lowers), so nothing reads a binding and there is nothing to
    // box.
    let module = lower(
        "function main() { class Holder { value() { return C; } } class C {} \
         return new Holder().value() === C; }",
    );
    let body = main_body(&module);
    assert!(!body.contains("PreallocateTdzBoxes"), "{body}");
}

#[test]
fn closure_escaping_a_member_body_reads_the_later_class_through_its_cell() {
    assert_holder_reads_c_through_its_cell(
        "function main() { for (let i = 0; i < 1; i++) { \
         const read = () => C; \
         class Holder { make() { return () => C; } } \
         class C {} return [new Holder().make()(), read()]; } }",
    );
}

#[test]
fn class_in_a_catch_clause_reads_the_later_class_through_its_cell() {
    // A catch clause is a scope of the same function: it must not make the
    // class look like it belongs to another function than `C`'s.
    assert_holder_reads_c_through_its_cell(
        "function main() { for (let i = 0; i < 1; i++) { try { throw 0; } catch (e) { \
         const read = () => C; class Holder { value() { return C; } } class C {} \
         return [new Holder().value() === C, read() === C]; } } }",
    );
}

#[test]
fn class_in_a_nested_catch_clause_reads_the_later_class_through_its_cell() {
    // Same, with the class declared in a block inside the catch clause.
    assert_holder_reads_c_through_its_cell(
        "function main() { for (let i = 0; i < 1; i++) { try { throw 0; } catch (e) { { \
         const read = () => C; class Holder { value() { return C; } } class C {} \
         return [new Holder().value() === C, read() === C]; } } } }",
    );
}

#[test]
fn shadowed_pending_class_resolves_to_the_inner_class() {
    // Two pending bindings named `C`: Holder belongs to the inner block, so
    // it holds the inner class's cell, and not the outer binding.
    let module = lower(
        "class C {} function main() { for (let i = 0; i < 1; i++) { \
         const outerRead = () => C; \
         { const innerRead = () => C; class Holder { value() { return C; } } class C {} \
         return [new Holder().value() === C, innerRead() === C]; } \
         class C {} return outerRead() === C; } }",
    );
    let body = main_body(&module);
    let holder = class_text(&module, "Holder");
    let outer = returned_local(&body, "outerRead");
    let registered = registered_captures(&body, "Holder");
    let inner = registered
        .first()
        .and_then(|r| r.strip_prefix("LocalGet("))
        .and_then(|r| r.strip_suffix(')'))
        .unwrap_or_else(|| panic!("Holder holds one binding: {registered:?} {body}"));
    assert_ne!(inner, outer, "Holder holds the inner C: {body}");
    assert_cell(&body, inner, "C");
    assert!(
        holder.contains("ClassEnvGet") && !holder.contains("ClassRef(\"C"),
        "Holder reads C from what it holds: {holder}"
    );
    assert!(
        body.contains(&format!("captures:[{inner}]")),
        "innerRead captures the same cell: {body}"
    );
    assert!(
        body.contains(&format!("PreallocateTdzBoxes([{outer}])")),
        "the C that outerRead reads stays a box made before it: {body}"
    );
}

#[test]
fn pending_class_of_an_enclosing_function_with_the_same_name_is_not_exposed() {
    // `make` is its own function: its `C` is pending there while the outer
    // function's `C` is pending too. The class in `make` reads its own.
    let module = lower(
        "function main() { const outerRead = () => C; \
         const make = () => { const innerRead = () => C; \
         class Holder { value() { return C; } } class C {} return [Holder, innerRead]; }; \
         class C {} return [make(), outerRead()]; }",
    );
    let body = main_body(&module);
    let holder = class_text(&module, "Holder");
    let outer = returned_local(&body, "outerRead");
    let registered = registered_captures(&body, "Holder");
    assert!(
        holder.contains("ClassEnvGet") && !holder.contains("ClassRef(\"C"),
        "Holder reads C from what it holds: {holder}"
    );
    assert!(
        !registered.is_empty()
            && registered
                .iter()
                .all(|r| *r != format!("LocalGet({outer})")),
        "Holder holds the C of its own function: {body}"
    );
}

#[test]
fn closure_with_a_constant_direct_eval_reads_a_later_class_live() {
    // The scan cannot read the string, and the constant source lowers into a
    // real read of `C` later: a direct eval in a closure counts as a read of
    // every later class of the scope.
    let module = lower(
        "function main() { const read = () => eval(\"C\"); class C extends Error {} \
         return read() === C; }",
    );
    let body = main_body(&module);
    let c = local_id(&body, "C");
    assert!(
        body.contains(&format!("PreallocateTdzBoxes([{c}])")),
        "C's binding is a pre-allocated box the eval's read uses: {body}"
    );
    assert!(
        !body.contains("ClassRef(\"C\")"),
        "the closure does not read the template: {body}"
    );
}

#[test]
fn direct_eval_of_a_runtime_string_in_a_closure_registers_a_later_class() {
    let module = lower(
        "function main() { const read = (source) => eval(source); class C extends Error {} \
         return read(\"C\") === C; }",
    );
    let body = main_body(&module);
    let c = local_id(&body, "C");
    assert!(
        body.contains(&format!("PreallocateTdzBoxes([{c}])")),
        "C's binding is a pre-allocated box the eval's bindings read: {body}"
    );
}

#[test]
fn direct_eval_in_a_member_body_lowers_next_to_a_pending_class() {
    let module = lower(
        "function main() { const read = () => C; \
         class Holder { static evaluate(source) { return eval(source); } } class C {} \
         return [Holder.evaluate(\"1\"), read() === C]; }",
    );
    let body = main_body(&module);
    let c = local_id(&body, "C");
    assert!(
        body.contains(&format!("captures:[{c}]")),
        "the earlier closure reads C's binding: {body}"
    );
}

#[test]
fn direct_eval_in_the_function_body_registers_a_later_class() {
    // Nothing in the scope is a closure yet, but the eval creates one that
    // outlives the call: it reads the later class through the binding.
    let module = lower(
        "function main() { const read = eval(\"() => C\"); class C extends Error {} \
         return read() === C; }",
    );
    let body = main_body(&module);
    let c = local_id(&body, "C");
    assert!(
        body.contains(&format!("PreallocateTdzBoxes([{c}])")),
        "C's binding is a pre-allocated box the eval's closure reads: {body}"
    );
    assert!(
        !body.contains("ClassRef(\"C\")"),
        "the closure does not read the template: {body}"
    );
}

#[test]
fn direct_eval_in_the_function_body_registers_only_the_classes_after_it() {
    // A class declared before the eval is initialized by then: no earlier
    // closure can read it, so it stays an ordinary class.
    let module = lower("function main() { class C {} return eval(\"C\") === C; }");
    let body = main_body(&module);
    assert!(
        !body.contains("PreallocateTdzBoxes"),
        "a class declared before the eval is not pre-registered: {body}"
    );
}
