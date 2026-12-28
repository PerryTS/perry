//! The compiler uses the value of a `const` without a read of it only behind
//! its declaration. Behind it there is no read, also of a `const` that an
//! earlier closure reads; another `case` of the `switch` reads the variable.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::{CompileOptions, compile_module};

/// The dead-zone tests in `test`, where every array `SIZES` holds 10 and 20.
fn dead_zone_tests(statements: &str) -> usize {
    let src = format!(
        "function add(a: any, b: any) {{ return a; }}\n\
         export function test(op: number, o: any, list: any): any {{ {statements} }}\n"
    );
    let module = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "kv.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "kv", "kv.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let mut elision = ElisionFacts::default();
    perry_hir::tdz_check::for_each_module_stmt_list(&module, &mut |list| {
        for stmt in list {
            match stmt {
                perry_hir::Stmt::Let { id, name, .. } if name == "SIZES" => {
                    let numbers = [10.0f64, 20.0].map(f64::to_bits).to_vec();
                    elision.const_arrays.insert(*id, numbers);
                }
                _ => {}
            }
        }
    });
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("fixture compiles"))
        .expect("UTF-8 IR");
    // `test` has a wrapper beside its body.
    let mut inside = false;
    let mut tests = 0;
    for line in ir.lines() {
        if line.starts_with("define") {
            inside = line.contains("__test");
        }
        if inside && line.contains("icmp") && line.ends_with(crate::nanbox::TAG_TDZ_I64) {
            tests += 1;
        }
    }
    tests
}

/// (the declaration, a use of its value)
const USES: [(&str, &str); 5] = [
    ("const KEY = 'name';", "o[KEY] = 1;"),
    ("const KEY = 'name';", "for (o[KEY] of [1, 2]);"),
    ("const f: any = add;", "return f(1, 2);"),
    ("const f: any = add;", "return f(...list);"),
    ("const SIZES = [10, 20];", "return SIZES[1];"),
];

#[test]
fn an_option_literal_in_another_case_is_read() {
    let statements = "switch (op) { case 0: const INIT = { a: 'b' }; break; \
                      default: return new Headers(INIT); }";
    assert!(dead_zone_tests(statements) > 0);
}

#[test]
fn a_known_value_behind_its_declaration_is_not_read() {
    for (declaration, used) in USES {
        let name = declaration["const ".len()..]
            .split([' ', ':'])
            .next()
            .expect("a name");
        let statements = format!("o.early = () => {name}; {declaration} {used}");
        assert_eq!(dead_zone_tests(&statements), 0, "{used}");
    }
}
