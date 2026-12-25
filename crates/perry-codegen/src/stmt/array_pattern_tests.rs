//! `const [x, y] = a` (`array_pattern.rs`): which patterns check the array
//! once, and which keep the iterator steps.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsArrRep, FactsElemRep, FactsRep, ProgramFactsView};
use crate::{compile_module, CompileOptions};
use perry_hir::{Expr, Stmt};

/// IR of `src`, in a program that can (`closes`) or cannot give the array
/// iterator a `return`.
fn ir(src: &str, closes: bool) -> String {
    ir_with_floor(src, closes, None)
}

/// The same, where the first source is proven an Array of `floor` Numbers.
fn ir_with_floor(src: &str, closes: bool, floor: Option<u32>) -> String {
    let src = src.to_string();
    let module = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "ap.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "ap", "ap.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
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
    String::from_utf8(compile_module(&module, opts).expect("compiles")).expect("UTF-8 IR")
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
        "const [x = g(), y] = a; return x + y;",
        "const [x, ...y] = a; return x + y.length;",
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
