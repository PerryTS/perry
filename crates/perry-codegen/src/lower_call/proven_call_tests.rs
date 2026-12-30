//! FVA's codegen consumer (`proven_call.rs`): a call through a value whose
//! callee set the facts prove makes no runtime dispatch. One body is a
//! direct call; two to four bodies are one load of the callee's info word
//! and a direct call of the body it names (one compare per body but the
//! last, no other arm); more are one load of the info word, one of its code
//! word and an indirect call. Without the facts each site
//! keeps the dispatcher, so every test here can fail. (The class method
//! tower's proven arm and calls through a field need the program's layouts
//! and prototype census: `crates/perry/tests/proven_calls.rs`.)

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsBody, ProgramFactsView};
use crate::{CompileOptions, compile_module};
use perry_hir::{Expr, Module, Stmt};

fn lower(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "pc.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "pc", "pc.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

fn ir(module: &Module, elision: ElisionFacts) -> String {
    let opts = CompileOptions {
        // Apple aarch64's inline stack guard leaves `unreachable` blocks behind.
        target: Some("x86_64-unknown-linux-gnu".into()),
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(module, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

/// The body of the function whose symbol ends with `__<name>(`.
fn body<'a>(ir: &'a str, name: &str) -> &'a str {
    let at = ir
        .find(&format!("__{name}("))
        .and_then(|i| ir[..i].rfind("define "))
        .unwrap_or_else(|| panic!("no function {name} in\n{ir}"));
    let end = ir[at..].find("\n}\n").map_or(ir.len(), |e| at + e);
    &ir[at..end]
}

fn param_id(m: &Module, func: &str, i: usize) -> u32 {
    m.functions
        .iter()
        .find(|f| f.name == func)
        .unwrap_or_else(|| panic!("function {func}"))
        .params[i]
        .id
}

fn func_id(m: &Module, func: &str) -> u32 {
    m.functions
        .iter()
        .find(|f| f.name == func)
        .expect("function")
        .id
}

/// The closure bound by `const <name> = (...) => ...` at module level.
fn closure_id(m: &Module, name: &str) -> u32 {
    m.init
        .iter()
        .find_map(|s| match s {
            Stmt::Let {
                name: n,
                init: Some(Expr::Closure { func_id, .. }),
                ..
            } if n == name => Some(*func_id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("closure {name}"))
}

/// The symbol of the body of closure `id`.
fn symbol(m: &Module, id: u32) -> String {
    crate::module_names::ModuleNames::of(m).closure(id)
}

fn facts_for(local: u32, bodies: Vec<FactsBody>) -> ElisionFacts {
    ElisionFacts {
        local_bodies: [(local, bodies)].into(),
        ..Default::default()
    }
}

const VALUE: &str = r#"
    const inc = (x: number) => x + 1;
    const dec = (x: number) => x - 1;
    function twice(g: (x: number) => number, x: number) { return g(g(x)); }
    console.log(twice(inc, 1), twice(dec, 1));
"#;

#[test]
fn a_proven_one_body_value_call_is_a_direct_call() {
    let m = lower(VALUE);
    let g = param_id(&m, "twice", 0);
    let inc = closure_id(&m, "inc");
    let without = ir(&m, ElisionFacts::default());
    assert!(
        body(&without, "twice").contains("@js_closure_call1("),
        "without facts the call goes through the dispatcher:\n{}",
        body(&without, "twice")
    );
    let with = ir(
        &m,
        facts_for(
            g,
            vec![FactsBody {
                func_id: inc,
                params: 1,
                closure: true,
            }],
        ),
    );
    let twice = body(&with, "twice");
    assert!(!twice.contains("js_closure_call"), "{twice}");
    // A known body is called through its typed entry (the entry contract
    // inline, the generic body on a miss), as the closure-typed local's
    // direct arm calls it.
    let typed = format!("@{}$typed_f64(", symbol(&m, inc));
    assert_eq!(
        twice.matches(&typed).count(),
        2,
        "both calls are direct calls of the body's typed entry:\n{twice}"
    );
}

const FIVE: &str = r#"
    const b0 = (x: number) => x + 1;
    const b1 = (x: number) => x - 1;
    const b2 = (x: number) => x * 2;
    const b3 = (x: number, y: number) => x * 3 + (y === undefined ? 0 : y);
    const b4 = (x: number) => x * 4;
    function once(g: (x: number) => number, x: number) { return g(x); }
    console.log(once(b0, 1), once(b1, 1), once(b2, 1), once(b3, 1), once(b4, 1));
"#;

/// `once` with the facts of `n` bodies, and the symbols of the bodies.
fn once_with(n: usize) -> (String, Vec<String>) {
    let m = lower(FIVE);
    let g = param_id(&m, "once", 0);
    let ids: Vec<u32> = (0..n).map(|i| closure_id(&m, &format!("b{i}"))).collect();
    let bodies = ids
        .iter()
        .map(|&func_id| FactsBody {
            func_id,
            params: if Some(&func_id) == ids.get(3) { 2 } else { 1 },
            closure: true,
        })
        .collect();
    let with = ir(&m, facts_for(g, bodies));
    let symbols = ids.iter().map(|&id| symbol(&m, id)).collect();
    (body(&with, "once").to_string(), symbols)
}

fn indirect_calls(f: &str) -> usize {
    f.lines()
        .filter(|l| l.contains("call double %") || l.contains("call fastcc double %"))
        .count()
}

#[test]
fn a_proven_set_of_up_to_four_bodies_calls_the_body_its_info_names() {
    for n in 2..=4 {
        let (once, ids) = once_with(n);
        assert!(!once.contains("js_closure_call"), "{once}");
        assert_eq!(
            indirect_calls(&once),
            0,
            "no indirect call (n={n}):\n{once}"
        );
        // One info load, no code-word load: the arms are direct calls.
        let compares: Vec<&str> = once
            .lines()
            .filter(|l| l.contains("icmp eq ptr") && l.contains("$info"))
            .collect();
        assert_eq!(
            compares.len(),
            n - 1,
            "one info compare per body but the last (n={n}):\n{once}"
        );
        for (i, id) in ids.iter().enumerate() {
            // The body's typed entry, or its public entry where the call
            // has no typed entry (b3: one argument for two parameters).
            let sym = format!("@{id}(");
            let typed = format!("@{id}$typed_f64(");
            let calls: Vec<&str> = once
                .lines()
                .filter(|l| l.contains("call ") && (l.contains(&sym) || l.contains(&typed)))
                .collect();
            assert_eq!(
                calls.len(),
                1,
                "one direct call of body {i} (n={n}):\n{once}"
            );
            // Each arm passes its own body's parameters: b3 declares two,
            // the call passes one, so its arm pads with undefined.
            let doubles = calls[0].matches("double ").count();
            let want = if i == 3 { 3 } else { 2 };
            assert_eq!(doubles, want, "body {i}'s arguments (n={n}): {}", calls[0]);
            if i + 1 < n {
                assert!(
                    compares.iter().any(|c| c.contains(&format!("@{id}$info"))),
                    "body {i} is compared (n={n}):\n{once}"
                );
            } else {
                assert!(
                    !compares.iter().any(|c| c.contains(&format!("@{id}$info"))),
                    "the last body is the arm no compare matched (n={n}):\n{once}"
                );
            }
        }
        // The set is complete: no arm reaches a dispatcher or a trap.
        for gone in ["switch ", "unreachable", "js_closure_call", "js_throw"] {
            assert!(!once.contains(gone), "{gone} (n={n}):\n{once}");
        }
    }
}

#[test]
fn a_proven_set_of_five_bodies_is_one_load_and_an_indirect_call() {
    let (once, ids) = once_with(5);
    assert!(!once.contains("js_closure_call"), "{once}");
    assert!(!once.contains("switch "), "{once}");
    assert_eq!(indirect_calls(&once), 1, "one indirect call:\n{once}");
    assert!(!once.contains("icmp eq ptr"), "no info compare:\n{once}");
    for id in ids {
        assert!(
            !once.contains(&format!("@{id}(")),
            "no direct call:\n{once}"
        );
    }
}

#[test]
fn a_proven_declaration_is_called_through_its_value_wrapper() {
    let m = lower(
        r#"
        function add(a: number, b: number) { return a + b; }
        function apply1(g: (a: number, b: number) => number) { return g(7); }
        console.log(apply1(add));
    "#,
    );
    let g = param_id(&m, "apply1", 0);
    let add = func_id(&m, "add");
    let with = ir(
        &m,
        facts_for(
            g,
            vec![FactsBody {
                func_id: add,
                params: 2,
                closure: false,
            }],
        ),
    );
    let apply1 = body(&with, "apply1");
    assert!(!apply1.contains("js_closure_call"), "{apply1}");
    let call = apply1
        .lines()
        .find(|l| l.contains("@__perry_wrap_") && l.contains("__add("))
        .unwrap_or_else(|| panic!("a direct call of add's wrapper:\n{apply1}"));
    // The missing parameter is padded with undefined.
    assert_eq!(call.matches("double ").count(), 3, "{call}");
}

/// The body of the function whose `define` line names `sym` followed by `(`.
fn defined<'a>(ir: &'a str, sym: &str) -> &'a str {
    let pat = format!("{sym}(");
    let at = ir
        .match_indices("define ")
        .map(|(i, _)| i)
        .find(|&i| ir[i..].lines().next().is_some_and(|l| l.contains(&pat)))
        .unwrap_or_else(|| panic!("no definition of {sym} in\n{ir}"));
    let end = ir[at..].find("\n}\n").map_or(ir.len(), |e| at + e);
    &ir[at..end]
}

#[test]
fn a_proven_call_of_a_captured_closure_with_fewer_arguments_is_direct() {
    // `add` is bound once and captured: the closure arm calls `add(n, 2)`
    // straight through its body with no test, but `add(n)` passes fewer
    // arguments than `add` declares, which that arm dispatches. The facts
    // prove the body, so that call is a direct call of it too.
    let m = lower(
        r#"
        function make() {
            const add = (a: number, b: number) => a + (b === undefined ? 10 : b);
            return (n: number) => add(n) + add(n, 2);
        }
        console.log(make()(1));
    "#,
    );
    let make = m
        .functions
        .iter()
        .find(|f| f.name == "make")
        .expect("function make");
    let (local, add) = make
        .body
        .iter()
        .find_map(|s| match s {
            Stmt::Let {
                id,
                name,
                init: Some(Expr::Closure { func_id, .. }),
                ..
            } if name == "add" => Some((*id, *func_id)),
            _ => None,
        })
        .expect("closure add");
    let inner = make
        .body
        .iter()
        .find_map(|s| match s {
            Stmt::Return(Some(Expr::Closure { func_id, .. }), _) => Some(*func_id),
            _ => None,
        })
        .expect("returned closure");
    let inner_sym = symbol(&m, inner);
    let add_call = format!("@{}(", symbol(&m, add));
    let without = ir(&m, ElisionFacts::default());
    assert!(
        defined(&without, &inner_sym).contains("@js_closure_call1("),
        "without facts the one-argument call dispatches:\n{}",
        defined(&without, &inner_sym)
    );
    let with = ir(
        &m,
        facts_for(
            local,
            vec![FactsBody {
                func_id: add,
                params: 2,
                closure: true,
            }],
        ),
    );
    let body = defined(&with, &inner_sym);
    assert!(!body.contains("@js_closure_call1("), "{body}");
    let direct = body
        .lines()
        .filter(|l| l.contains("call ") && l.contains(&add_call))
        .count();
    assert!(
        direct >= 2,
        "both calls are direct calls of add's body (the short one padded):\n{body}"
    );
}

/// `PERRY_VERIFY_FACTS` unset: a proven call carries no witness (no check
/// call, no declaration use, no site string); the default build is the
/// build without the verification mode. Set (`PERRY_VERIFY_FACTS=1 cargo
/// test`), the same site asks `perry_wpfacts_check_call` and names its
/// source position.
#[test]
fn the_facts_witness_is_emitted_only_by_the_verification_build() {
    let m = lower(VALUE);
    let g = param_id(&m, "twice", 0);
    let inc = closure_id(&m, "inc");
    let with = ir(
        &m,
        facts_for(
            g,
            vec![FactsBody {
                func_id: inc,
                params: 1,
                closure: true,
            }],
        ),
    );
    let twice = body(&with, "twice");
    if crate::verify_facts::witnesses() {
        assert_eq!(
            twice.matches("@perry_wpfacts_check_call(").count(),
            2,
            "each proven call is checked:\n{twice}"
        );
        assert!(
            with.contains("pc:?") || with.contains("pc:@"),
            "site names:\n{with}"
        );
    } else {
        assert!(!twice.contains("perry_wpfacts_check"), "{twice}");
        assert!(
            !with.contains("proven call bodies="),
            "no site string:\n{with}"
        );
    }
}

const SPREAD_ORDER: &str = r#"
    function two(a: any, b: any) { return a; }
    function plain(list: any, value: any) { return two(...list, value); }
    function counted(list: any) {
        let i = 0;
        const first = two(...list, i++);
        return [first, i];
    }
    console.log(plain([1], 2), counted([1]));
"#;

/// `i++` keeps the direct read of the parameters. It runs below the test that
/// admits the source, or below the drain of a refused one, and not again on
/// the vector route of an admitted source.
#[test]
fn an_operand_with_an_effect_stays_below_the_iteration() {
    let ir = ir(&lower(SPREAD_ORDER), ElisionFacts::default());
    let plain = body(&ir, "plain");
    assert!(plain.contains("\nsdispatch.stack."), "{plain}");
    assert!(!plain.contains("sdispatch.refused"), "{plain}");

    let counted = body(&ir, "counted");
    let block = |label: &str| {
        let at = counted
            .find(&format!("\n{label}."))
            .unwrap_or_else(|| panic!("no block {label} in\n{counted}"));
        let rest = &counted[at + 1..];
        &rest[..rest.find("\n\n").unwrap_or(rest.len())]
    };
    let step = |text: &str| {
        text.lines().position(|line| {
            line.contains("fadd ") && line.ends_with(", 1.0")
                || line.contains(" add i32 ") && line.ends_with(", 1")
        })
    };
    let entry = &counted[..counted.find("\nsdispatch.stack.").expect("a direct read")];
    assert_eq!(step(entry), None, "{counted}");
    assert!(step(block("sdispatch.stack")).is_some(), "{counted}");
    assert_eq!(step(block("sdispatch.vector")), None, "{counted}");
    let refused = block("sdispatch.refused");
    let drain = refused
        .lines()
        .position(|line| line.contains("@js_array_spread_append("));
    assert!(drain.is_some() && step(refused) > drain, "{counted}");
}

const SPREAD_TESTS: &str = r#"
    function two(a: any, b: any) { return a; }
    function counted(list: any) { let i = 0; return two(...list, i++); }
    function own(list: any) { return two(...list, this); }
    function made(list: any) { let i = 0; return two(...list, [i++]); }
    console.log(counted([1]), own([1]), made([1]));
"#;

/// Where the program can write an iterator, the test of the source is a
/// runtime call. Only an operand that can move the array repeats it.
#[test]
fn a_source_is_tested_again_only_after_an_operand_that_can_collect() {
    let writable = perry_hir::patched_builtins::ARRAY_ITERATOR_WRITABLE;
    crate::set_program_patched_proto_methods(vec![writable.to_string()]);
    let ir = ir(&lower(SPREAD_TESTS), ElisionFacts::default());
    let tests = |name: &str| {
        let function = ir
            .split("\ndefine ")
            .find(|f| f.lines().next().is_some_and(|l| l.contains(name)))
            .unwrap_or_else(|| panic!("no function {name} in\n{ir}"));
        function
            .matches("@js_array_destructure_needs_iterator(")
            .count()
    };
    assert_eq!(tests("__counted("), 1, "{ir}");
    assert_eq!(tests("__own$this("), 1, "{ir}");
    assert_eq!(tests("__made("), 2, "{ir}");
}

const SPREAD: &str = r#"
    const add = (x: number, y: number) => x + y;
    function call(g: (x: number, y: number) => number, list: any) { return g(...list); }
    function counted(g: (x: number, y: number) => number, list: any) {
        let i = 0;
        try { return g(...list, i++); } catch { return i; }
    }
    console.log(call(add, [1, 2]), counted(add, 5));
"#;

#[test]
fn a_proven_one_body_spread_call_is_a_direct_call() {
    let m = lower(SPREAD);
    let add = FactsBody {
        func_id: closure_id(&m, "add"),
        closure: true,
        params: 2,
    };
    for name in ["call", "counted"] {
        let without = ir(&m, ElisionFacts::default());
        assert!(
            body(&without, name).contains("@js_closure_call_apply_with_spread"),
            "{without}"
        );
        let with = ir(&m, facts_for(param_id(&m, name, 0), vec![add.clone()]));
        let with = body(&with, name);
        // Inside a `try` the call is an `invoke`.
        assert!(with.contains(" double @perry_closure_"), "{with}");
        assert!(with.contains("\nsdispatch.stack."), "{with}");
        // A refused source that is the last operand is read in place by the
        // call of the function object. `i++` waits for the iteration of a
        // refused source, in the vector form.
        let waits = name == "counted";
        let apply = "@js_closure_call_apply_with_spread";
        assert_eq!(with.contains("\nsdispatch.refused."), waits, "{with}");
        assert_eq!(with.contains("@js_array_spread_append("), waits, "{with}");
        assert_eq!(with.matches(apply).count(), usize::from(!waits), "{with}");
    }
}

const SPREAD_ALIAS: &str = r#"
    function two(a: any, b: any) { return a; }
    function plain(list: any, value: any) { const h = two; return h(...list, value); }
    console.log(plain([1], 2));
"#;

#[test]
fn a_spread_call_of_a_local_bound_to_a_function_is_the_call_of_the_function() {
    let ir = ir(&lower(SPREAD_ALIAS), ElisionFacts::default());
    let body = body(&ir, "plain");
    assert!(
        !body.contains("@js_closure_call_apply_with_spread"),
        "{body}"
    );
    assert!(body.contains("sdispatch.stack"), "{body}");
}

/// The reads of a variable that throw while its declaration has not run.
fn throwing_reads(statements: &str) -> usize {
    let src = format!(
        "function add(a: any, b: any) {{ return a; }}\n\
         function test(op: number, list: any) {{ {statements} }}\n\
         console.log(test(1, [1, 2]));\n"
    );
    ir(&lower(&src), ElisionFacts::default())
        .lines()
        .filter(|l| l.contains(" call ") && l.contains("@js_throw_reference_error_tdz("))
        .count()
}

#[test]
fn a_call_of_a_function_alias_reads_it_only_where_the_read_can_throw() {
    for call in ["f(1, 2)", "f(...list)", "f`a${1}`"] {
        let skipped = format!(
            "switch (op) {{ case 0: const f: any = add; return 0; default: return {call}; }}"
        );
        assert!(throwing_reads(&skipped) > 0, "{call}");
        let declared = format!("const f: any = add; return {call};");
        assert_eq!(throwing_reads(&declared), 0, "{call}");
    }
}
