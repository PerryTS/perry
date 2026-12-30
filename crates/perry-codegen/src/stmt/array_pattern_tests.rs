//! `const [x, y] = a` and `[x, y] = a` (`array_pattern.rs`): which patterns
//! check the array once, and which keep the iterator steps.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsArrRep, FactsElemRep, FactsRep, ProgramFactsView};
use crate::{CompileOptions, compile_module};
use perry_hir::{Expr, Module, Stmt};

/// IR of `src`, in a program that can (`closes`) or cannot give the array
/// iterator a `return`.
fn ir(src: &str, closes: bool) -> String {
    ir_with_floor(src, closes, None)
}

/// The same, where the first source is proven an Array of `floor` Numbers.
fn ir_with_floor(src: &str, closes: bool, floor: Option<u32>) -> String {
    ir_of(&lowered(src), closes, floor)
}

fn lowered(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "ap.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "ap", "ap.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

fn ir_of(module: &Module, closes: bool, floor: Option<u32>) -> String {
    ir_held(module, closes, floor, None)
}

/// `held`: unknown code may hold arrays, and whether it may hold this one.
fn ir_held(module: &Module, closes: bool, floor: Option<u32>, held: Option<bool>) -> String {
    let mut elision = ElisionFacts {
        array_iteration_unwritten: true.into(),
        array_iterator_close_unwritten: (!closes).into(),
        ..Default::default()
    };
    let sources = module.functions[0].body.iter().filter_map(|s| match s {
        Stmt::Let {
            id,
            name,
            init: Some(Expr::LocalGet(_)),
            ..
        } if name.starts_with("__iterator_record_") => Some(*id),
        _ => None,
    });
    if let Some(held) = held {
        elision.arrays_may_be_held = true.into();
        if !held {
            elision.unheld_array_locals.extend(sources.clone());
        }
    }
    for (source, floor) in sources.zip(floor) {
        let rep = FactsArrRep {
            elem: FactsElemRep::F64,
            floor,
            dense: true,
            fixed: true,
            im: true,
            at_rest: false,
            noptr: true,
        };
        elision.local_reps.insert(source, FactsRep::Arr(rep));
    }
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(module, opts).expect("compiles")).expect("UTF-8 IR")
}

/// How many times `ir` checks an array before it reads elements directly.
fn tests(ir: &str) -> usize {
    ir.lines()
        .filter(|l| l.starts_with("aprefix.prefix") && l.trim_end().ends_with(':'))
        .count()
}

fn has_arm(ir: &str) -> bool {
    ir.lines().any(|l| l.starts_with("apattern.miss"))
}

#[test]
fn plain_names_share_one_test_of_the_array() {
    for pattern in ["const [x, y, z]", "let [x, , z, y]"] {
        let f = ir(
            &format!("export function f(a: any): any {{ {pattern} = a; return x + y + z; }}\n"),
            false,
        );
        assert!(has_arm(&f), "{pattern}\n{f}");
        assert_eq!(tests(&f), 1, "{pattern}\n{f}");
        // Every other source still takes the iterator steps.
        assert!(f.contains("@js_iterator_step("), "{pattern}\n{f}");
    }
}

#[test]
fn a_parameter_pattern_has_the_arm() {
    let f = ir(
        "export function f([x, y]: any): any { return x + y; }\n",
        false,
    );
    assert!(has_arm(&f), "{f}");
}

#[test]
fn user_code_between_two_pulls_declines() {
    for body in [
        "const [x, ...y] = a; return x + y.length;",
        "let x; const o = g(); [x, o.y] = a; return x;",
    ] {
        let f = ir(
            &format!("declare function g(): any;\nexport function f(a: any): any {{ {body} }}\n"),
            false,
        );
        assert!(!has_arm(&f), "{body}\n{f}");
    }
}

#[test]
fn a_name_that_a_closure_reads_before_the_pattern_declines() {
    let f = ir(
        "export function f(a: any): any { const g = () => x; const [x, y] = a; return g() + y; }\n",
        false,
    );
    assert!(!has_arm(&f), "{f}");
}

#[test]
fn an_observable_close_declines() {
    let f = ir(
        "export function f(a: any): any { const [x, y] = a; return x + y; }\n",
        true,
    );
    assert!(!has_arm(&f), "{f}");
}

#[test]
fn a_proven_array_is_read_without_a_test() {
    let src = "export function f(a: any): any { const [x, y, z] = a; return x + y + z; }\n";
    let f = ir_with_floor(src, false, Some(3));
    assert_eq!(tests(&f), 0, "{f}");
    assert!(!f.contains("call i32 @js_iterator_step("), "{f}");
    // A proven length below the pattern's says nothing about its last element.
    let short = ir_with_floor(src, false, Some(2));
    assert_eq!(tests(&short), 1, "{short}");
}

#[test]
fn assignments_share_one_test_of_the_array() {
    for body in [
        "let x, y; [x, y] = a; return x + y;",
        "let x, y; [x, , y = 1] = a; return x + y;",
        // A target that a closure reads: the arms store in the same order.
        "let x: any, y: any; const g = () => x; [x, y] = a; return g() + y;",
    ] {
        let f = ir(
            &format!("export function f(a: any): any {{ {body} }}\n"),
            false,
        );
        assert!(has_arm(&f), "{body}\n{f}");
        assert_eq!(tests(&f), 1, "{body}\n{f}");
        assert!(f.contains("@js_iterator_step("), "{body}\n{f}");
    }
}

#[test]
fn a_step_with_another_write_declines() {
    let src = "export function f(a: any): any { let x, y; [x, y] = a; return x + y; }\n";
    let mut module = lowered(src);
    assert!(has_arm(&ir_of(&module, false, None)));
    let body = module.functions[0].body.iter_mut();
    let pulls = body.filter_map(|s| match s {
        Stmt::Try { body, .. } => Some(body),
        _ => None,
    });
    let marks = pulls.flatten().filter_map(|s| match s {
        Stmt::If {
            else_branch: Some(step),
            ..
        } => match step.first_mut() {
            Some(Stmt::Expr(Expr::LocalSet(_, mark))) => Some(mark),
            _ => None,
        },
        _ => None,
    });
    let mut changed = 0;
    for mark in marks.take(1) {
        **mark = Expr::Bool(false);
        changed += 1;
    }
    assert_eq!(changed, 1, "the pull marks the iterator done");
    assert!(!has_arm(&ir_of(&module, false, None)));
}

#[test]
fn an_element_is_tested_when_its_default_runs_code() {
    let f = ir(
        "declare function g(): any;\n\
         export function f(a: any): any { const [x = g(), y = 1, z = []] = a; return [x, y, z]; }\n",
        false,
    );
    assert!(has_arm(&f), "{f}");
    let present = f.lines().filter(|l| l.starts_with("apattern.present"));
    assert_eq!(present.count(), 1, "one default runs code\n{f}");
}

#[test]
fn a_proven_number_takes_no_default() {
    let src = "export function f(a: any): any { const [x = 1, y = 2] = a; return x + y; }\n";
    let f = ir_with_floor(src, false, Some(2));
    assert!(!has_arm(&f), "{f}");
    assert!(!f.contains("call i32 @js_iterator_step("), "{f}");
}

#[test]
fn a_short_array_stays_in_the_arm() {
    let f = ir(
        "export function f(a: any): any { const [x, y = 1] = a; return x + y; }\n",
        false,
    );
    let own = f.lines().filter(|l| l.starts_with("aprefix.own"));
    assert_eq!(own.count(), 2, "each pull has a test of the length\n{f}");
}

/// The `catch` has the shape that inlining a `finally` gives it: an `if` whose
/// branches both throw again. Without one of the throws the `try` stays.
#[test]
fn a_catch_that_does_not_throw_again_keeps_its_try() {
    let src = "export function f(a: any): any { let x, y; [x, y] = a; return x + y; }\n";
    let mut module = lowered(src);
    assert!(has_arm(&ir_of(&module, false, None)));
    let catch = module.functions[0].body.iter_mut().find_map(|s| match s {
        Stmt::Try { catch, .. } => catch.as_mut(),
        _ => None,
    });
    let body = &mut catch.expect("the pattern has a catch").body;
    let otherwise = std::mem::take(body);
    let rethrow = otherwise.last().cloned().expect("the catch throws again");
    assert!(matches!(rethrow, Stmt::Throw(_)));
    body.push(Stmt::If {
        condition: Expr::Bool(false),
        then_branch: vec![rethrow],
        else_branch: Some(otherwise),
    });
    assert!(has_arm(&ir_of(&module, false, None)));
    let catch = module.functions[0].body.iter_mut().find_map(|s| match s {
        Stmt::Try { catch, .. } => catch.as_mut(),
        _ => None,
    });
    let Some(Stmt::If { then_branch, .. }) = catch.unwrap().body.last_mut() else {
        unreachable!()
    };
    then_branch.clear();
    assert!(!has_arm(&ir_of(&module, false, None)));
}

/// A loop over a source that the facts prove an Array has no step of a `Map` or
/// a `Set`, and its pattern no test for an entry.
#[test]
fn a_loop_over_a_proven_array_steps_no_collection() {
    let src = "export function f(a: any): any { let t = 0; for (const [k, v] of a) t += k + v; return t; }\n";
    let has = |f: &str, block: &str| f.lines().any(|l| l.starts_with(block));
    let unproven = ir_with_floor(src, false, None);
    let proven = ir_with_floor(src, false, Some(1));
    for block in ["collection.", "apattern.unread."] {
        assert!(has(&unproven, block), "{block}: {unproven}");
        assert!(!has(&proven, block), "{block}: {proven}");
    }
}

/// An array is tested before the entry of a `Map`, which the test refuses.
#[test]
fn an_array_is_read_without_asking_for_an_entry() {
    let src = "export function f(a: any): any { let t = 0; for (const [k, v] of a) t += k + v; return t; }\n";
    let f = ir_with_floor(src, false, None);
    let mut lines = f.lines().skip_while(|l| !l.starts_with("apattern.unread."));
    let unread = lines.next().expect("a block for an unread source");
    let label = unread.trim_end_matches(':');
    let refused = f.lines().filter(|l| l.contains(&format!("label %{label}")));
    assert!(refused.count() >= 2, "the tag and the header refuse\n{f}");
}

/// Only a walk of an array that unknown code may hold asks the array, and it
/// still reads the elements directly when the array answers.
#[test]
fn an_array_unknown_code_may_hold_answers_for_itself() {
    let module = lowered("export function f(a: any): any { const [x, y] = a; return x + y; }\n");
    let asks = |ir: &str| ir.lines().any(|l| l.starts_with("aprefix.born"));
    let plain = ir_held(&module, false, None, None);
    let own = ir_held(&module, false, None, Some(false));
    let held = ir_held(&module, false, None, Some(true));
    assert_eq!(plain, own);
    assert!(!asks(&own) && asks(&held), "{held}");
    assert!(has_arm(&held) && tests(&held) == 1, "{held}");
    // A proven floor does not answer for an array unknown code may hold.
    assert!(asks(&ir_held(&module, false, Some(2), Some(true))));
}
