//! Emission pins: which accessor calls reach the direct runtime entries.

use crate::{CompileOptions, compile_module};

fn module_ir(source: &str) -> String {
    let source = source.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&source, "accessors.ts", &mut cache)
                    .unwrap();
            let m = perry_hir::lower_module(&parsed.module, "accessors", "accessors.ts").unwrap();
            let opts = CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            };
            String::from_utf8(compile_module(&m, opts).unwrap()).unwrap()
        })
        .unwrap()
        .join()
        .unwrap()
}

fn calls(ir: &str, name: &str) -> usize {
    ir.lines()
        .filter(|l| l.contains(" call ") && l.contains(&format!("@{name}(")))
        .count()
}

#[test]
fn an_accessor_with_plain_arguments_calls_the_entry_first() {
    let read = module_ir("export function f(b: any, i: any) { return b.readUInt32BE(i); }");
    assert!(calls(&read, "js_buffer_read_direct") > 0, "{read}");
    assert_eq!(calls(&read, "js_buffer_numeric_plain"), 0);
    let write = module_ir("export function f(b: any, i: any) { return b.writeInt16LE(i, 2); }");
    assert!(calls(&write, "js_buffer_write_direct") > 0, "{write}");
}

#[test]
fn an_argument_that_may_see_the_member_read_comes_after_the_question() {
    let ir = module_ir("export function f(b: any, o: any) { return b.readInt8(o.at); }");
    let at = |name: &str| {
        ir.find(&format!("@{name}("))
            .unwrap_or_else(|| panic!("no {name}: {ir}"))
    };
    assert!(at("js_buffer_numeric_plain") < at("js_buffer_read_direct"));
    assert!(calls(&ir, "js_buffer_numeric_builtin") > 0);
}

#[test]
fn other_members_and_argument_counts_keep_the_ordinary_call() {
    let ir = module_ir(
        "export function f(b: any) { b.readBigInt64BE(0); b.readUIntBE(0, 3); \
         b.readInt8(0, 1); b.writeInt8(); b.readInt9(0); return b.readInt8?.(0); }",
    );
    for name in ["js_buffer_read_direct", "js_buffer_write_direct"] {
        assert_eq!(calls(&ir, name), 0, "{name}");
    }
}
