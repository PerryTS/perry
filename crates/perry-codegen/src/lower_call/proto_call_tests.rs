//! R-PROTO-CALL's codegen consumer (`proto_call.rs`): a call whose method is one
//! function expression on a prototype object is a direct call of its body, with
//! no lookup left; a body that needs its function object keeps the site.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsBody, ProgramFactsView};
use crate::{CompileOptions, compile_module};
use perry_hir::{Expr, Module};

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

/// The IR of function `go`, which holds the one call `o.m(..)`; the facts name
/// the body of the function expression `method` for it.
fn go(method: &str, call: &str, nullable: bool) -> (String, String) {
    let m = lower(&format!(
        "let seen = [0];\nfunction P() {{}}\nfunction outer(k) {{\n  P.prototype.m = {method};\n}}\n\
         outer(1);\nfunction go(o, x) {{ return {call} }}\nconsole.log(go(new P(), 1), seen);"
    ));
    let (mut at, mut body) = (None, None);
    perry_hir::tdz_check::for_each_module_expr(&m, &mut |e| match e {
        Expr::Call { callee, .. } => {
            if let Expr::PropertyGet {
                property,
                byte_offset,
                ..
            } = callee.as_ref()
                && property == "m"
            {
                at = Some((*byte_offset, property.clone()));
            }
        }
        Expr::Closure {
            func_id, params, ..
        } => {
            body.get_or_insert(FactsBody {
                func_id: *func_id,
                params: params.len() as u32,
                closure: true,
            });
        }
        _ => {}
    });
    let body = body.expect("the method");
    let mut elision = ElisionFacts::default();
    elision
        .proto_calls
        .rows_mut()
        .insert(at.expect("the call"), (body.clone(), nullable));
    let opts = CompileOptions {
        target: Some("x86_64-unknown-linux-gnu".into()),
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&m, opts).expect("compiles")).expect("UTF-8 IR");
    let start = ir
        .find("__go(")
        .and_then(|i| ir[..i].rfind("define "))
        .unwrap_or_else(|| panic!("no go in\n{ir}"));
    let end = ir[start..].find("\n}\n").map_or(ir.len(), |e| start + e);
    let symbol = crate::module_names::ModuleNames::of(&m).closure(body.func_id);
    (ir[start..end].to_string(), format!("{symbol}("))
}

/// The arguments of the direct call in `go`, or `None`.
fn direct(method: &str, call: &str) -> Option<String> {
    let (f, sym) = go(method, call, false);
    let line = f
        .lines()
        .find(|l| l.contains("call ") && l.contains("perry_closure") && l.contains(&sym));
    if line.is_some() {
        assert!(
            !f.contains("js_method_call") && !f.contains("js_native_call_method"),
            "{f}"
        );
    }
    line.map(|l| l[l.find(&sym).unwrap() + sym.len()..].to_string())
}

#[test]
fn the_body_is_called_with_the_receiver() {
    let args = direct("function (a, b) { return this.n + a + b }", "o.m(x)").expect("direct");
    assert!(args.starts_with("i64 0, i64 %"), "{args}");
    // Two parameters: `x` and `undefined`.
    assert_eq!(args.matches("double").count(), 2, "{args}");
    let args = direct("function () { return 1 }", "o.m(x, x)").expect("direct");
    assert_eq!(args.matches("double").count(), 0, "{args}");
    assert!(direct("(a) => a", "o.m(x)").is_some());
    assert!(direct("function () { return seen }", "o.m()").is_some());
    assert!(direct("async function (a) { await a; return this.n }", "o.m(x)").is_some());
}

/// The test of a receiver that may be `undefined` / `null` is the member read
/// that throws; no call by name comes back with it.
#[test]
fn a_nullish_receiver_throws() {
    let (f, sym) = go("function () { return 1 }", "o.m(x)", true);
    let (g, _) = go("function () { return 1 }", "o.m(x)", false);
    assert!(
        f.contains(&sym) && f.matches("br i1").count() > g.matches("br i1").count(),
        "{f}"
    );
    assert!(
        !f.contains("js_method_call") && !f.contains("js_native_call_method"),
        "{f}"
    );
}

#[test]
fn a_body_that_reads_its_function_object_keeps_the_site() {
    for f in [
        "function () { return k }",
        "function () { return new.target }",
        "function* () { yield 1 }",
    ] {
        assert_eq!(direct(f, "o.m(x)"), None, "{f}");
    }
}
