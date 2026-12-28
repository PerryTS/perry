//! A store whose key is a `const` string is a store by name. Where the
//! declaration may not have run, the store reads the key.

use crate::{CompileOptions, compile_module};

/// The reads of a variable that throw while its declaration has not run.
fn throwing_reads(statements: &str) -> usize {
    let src = format!("export function test(op: number, o: any) {{ {statements} }}\n");
    let module = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "ck.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "ck", "ck.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let opts = CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, opts).expect("fixture compiles"))
        .expect("UTF-8 IR")
        .lines()
        .filter(|l| l.contains("@js_throw_reference_error_tdz("))
        // Inside a loop over an iterator the throw is an `invoke`.
        .filter(|l| !l.starts_with("declare"))
        .count()
}

fn assert_read_only_where_it_can_throw(store: &str) {
    let skipped = format!("switch (op) {{ case 0: const KEY = 'name'; break; default: {store} }}");
    assert!(throwing_reads(&skipped) > 0, "{store}");
    let declared = format!("const KEY = 'name'; {store}");
    assert_eq!(throwing_reads(&declared), 0, "{store}");
}

#[test]
fn an_assignment_by_a_constant_key_reads_it_only_where_the_read_can_throw() {
    assert_read_only_where_it_can_throw("o[KEY] = 1;");
}

#[test]
fn a_loop_head_with_a_constant_key_reads_it_only_where_the_read_can_throw() {
    assert_read_only_where_it_can_throw("for (o[KEY] of [1, 2]);");
}
