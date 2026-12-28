//! `a[i] = v`: the head a growing store reports goes back to the variable, but
//! only while that still holds the array the store went to where `i` or `v` may
//! have assigned it. Any other store keeps its write-back without a test.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsArrRep, FactsElemRep, FactsRep, ProgramFactsView};
use crate::{CompileOptions, compile_module};

const SRC: &str = "let g: number[] = [], n = 1;\n\
    export function setG(): number { g = [1]; return 5; }\n\
    export function setN(m: number): void { n = m; }\n\
    export function valueAssigns(a: any, b: any, i: number): number[] { a[i] = (a = b, 5); return a; }\n\
    export function indexAssigns(a: any, b: any, i: number): number[] { a[(a = b, i)] = 5; return a; }\n\
    export function constantIndex(a: any, b: any): number[] { a[60] = (a = b, 5); return a; }\n\
    export function globalCall(i: number): void { g[i] = setG(); }\n\
    export function globalConstantIndex(): void { g[60] = setG(); }\n\
    export function captured(a: any, b: any, i: number): number[] { const f = () => { a = b; return 5; }; a[i] = f(); return a; }\n\
    export function plain(i: number): number[] { const a: number[] = []; a[i] = i; return a; }\n\
    export function otherAssigned(i: number): number[] { const a: number[] = []; let b: number[] = [1]; a[i] = (b = a, i); return b; }\n\
    export function plainConstantIndex(i: number): number[] { const a: number[] = []; a[60] = i; return a; }\n\
    export function globalPlain(i: number): void { g[i] = i; }\n\
    export function globalFromGlobal(i: number): void { g[i] = n; }\n\
    export function appendAssigns(a: any, b: any): number[] { a[a.length] = (a = b, 5); return a; }\n\
    export function append(): number[] { const a: number[] = []; let b: number[] = [1]; a[a.length] = (b = a, 5); return b; }\n";

const ARRAY: FactsArrRep = FactsArrRep {
    elem: FactsElemRep::F64,
    floor: 0,
    dense: false,
    fixed: false,
    im: false,
    at_rest: false,
    noptr: false,
};

/// The IR of `SRC`, with every parameter `a` and `b` known to be an array.
fn ir() -> String {
    let module = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(SRC, "head.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "head", "head.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let mut elision = ElisionFacts::default();
    for param in module.functions.iter().flat_map(|f| &f.params) {
        if matches!(param.name.as_str(), "a" | "b") {
            elision.local_reps.insert(param.id, FactsRep::Arr(ARRAY));
        }
    }
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("compiles")).unwrap();
    let llvm = inkwell::context::Context::create();
    let parsed = crate::inprocess::parse_ir_text(&llvm, &ir, "head")
        .unwrap_or_else(|e| panic!("parses: {e:#}\n{ir}"));
    parsed
        .verify()
        .unwrap_or_else(|e| panic!("LLVM verifier: {}\n{ir}", e.to_string()));
    ir
}

/// The text of every form of function `name`.
fn body(ir: &str, name: &str) -> String {
    let (plain, form) = (format!("__{name}("), format!("__{name}$"));
    let mut out = String::new();
    let mut inside = false;
    for line in ir.lines() {
        if line.starts_with("define ") {
            inside = line.contains(&plain) || line.contains(&form);
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    assert!(!out.is_empty(), "{name} is defined");
    out
}

/// The calls that can report a new head.
const STORES: [&str; 4] = [
    "@js_typed_feedback_array_set_index_or_string(",
    "@js_typed_feedback_array_index_set_fallback_boxed(",
    "@js_typed_feedback_array_set_f64_extend(",
    "@js_array_set_f64_extend_strict(",
];

fn count(body: &str, what: &str) -> usize {
    body.matches(what).count()
}

/// Branches on "the variable still holds the array", after a runtime store and
/// after an inline grow.
fn tests_of(body: &str) -> (usize, usize) {
    (
        count(body, ", label %fill.writeback."),
        count(body, ", label %idxset.head.write."),
    )
}

#[test]
fn a_store_whose_operands_may_assign_the_variable_tests_it() {
    let ir = ir();
    for name in [
        "valueAssigns",
        "indexAssigns",
        "constantIndex",
        "globalCall",
        "globalConstantIndex",
        "captured",
    ] {
        let body = &body(&ir, name);
        let grows = count(body, "@js_array_grow_for_push(");
        let global = name.starts_with("global");
        assert_eq!(grows > 0, global, "{name} grows inline:\n{body}");
        let (after_store, after_grow) = tests_of(body);
        assert!(after_store > 0, "{name} stores:\n{body}");
        assert_eq!(after_grow, grows, "{name}:\n{body}");
    }
}

/// The test after a runtime store reads the variable and the array from where
/// they are held after that call.
#[test]
fn the_test_reads_both_after_the_store() {
    let ir = ir();
    let body = &body(&ir, "valueAssigns");
    let call = STORES
        .iter()
        .find_map(|call| body.find(call))
        .expect("a runtime store");
    let after = &body[call..];
    let arm = &after[..after.find("label %fill.writeback.").expect("the test")];
    assert_eq!(count(arm, "icmp eq i64"), 1, "one compare:\n{arm}");
    let loads = arm.lines().filter(|line| line.contains(" = load ")).count();
    assert!(loads >= 2, "both are loaded after the call:\n{arm}");
}

#[test]
fn a_store_whose_operands_cannot_assign_the_variable_has_no_test() {
    let ir = ir();
    for name in [
        "plain",
        "otherAssigned",
        "plainConstantIndex",
        "globalPlain",
        "globalFromGlobal",
    ] {
        let body = &body(&ir, name);
        let grows = count(body, "@js_array_grow_for_push(");
        assert!(grows > 0, "{name} grows:\n{body}");
        assert_eq!(tests_of(body), (0, 0), "{name}:\n{body}");
    }
}

/// `a[a.length] = v` has a grow of its own (`array_append`): the block that
/// takes the grown head stores the variable's own value back when the variable
/// no longer holds the array.
#[test]
fn an_append_whose_value_may_assign_the_variable_tests_its_grow() {
    let ir = ir();
    for (name, tests) in [("appendAssigns", 1), ("append", 0)] {
        let body = &body(&ir, name);
        let grown = body
            .split("\n\n")
            .find(|block| block.trim_start().starts_with("append.grown."))
            .unwrap_or_else(|| panic!("{name} grows:\n{body}"));
        assert_eq!(count(grown, " = select i1 "), tests, "{name}:\n{grown}");
    }
}
