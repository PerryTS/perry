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
    ir.lines().filter(|l| is_call(l, name)).count()
}
fn is_call(line: &str, name: &str) -> bool {
    line.contains(" call ") && line.contains(&format!("@{name}("))
}
fn first_call(ir: &str, name: &str) -> usize {
    ir.lines().position(|l| is_call(l, name)).unwrap()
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
fn big_integers_and_a_literal_byte_length_are_accessors() {
    let ir = module_ir(
        "export function f(b: any) { b.readBigInt64BE(0); b.readUIntLE(0, 3); \
         b.writeBigUint64LE(1n, 0); return b.writeIntBE(1, 0, 6); }",
    );
    for name in [
        "js_buffer_read_direct",
        "js_buffer_read_big_direct",
        "js_buffer_write_direct",
        "js_buffer_write_big_direct",
    ] {
        assert_eq!(calls(&ir, name), 1, "{name}: {ir}");
    }
}

#[test]
fn a_decode_of_a_range_and_a_subarray_call_their_entry() {
    let ir = module_ir(
        "export function f(b: any, i: any) { b.toString('utf8', i); b.toString(i, 1, 2); \
         b.latin1Slice(i, 4); return b.subarray(i); }",
    );
    assert_eq!(calls(&ir, "js_buffer_text_direct"), 3, "{ir}");
    assert_eq!(calls(&ir, "js_buffer_view_direct"), 1, "{ir}");
    let split =
        module_ir("export function f(b: any, o: any) { return b.toString(o.e, o.a, o.b); }");
    let at = |name: &str| first_call(&split, name);
    // The question comes before the first argument is read.
    assert!(at("js_buffer_numeric_plain") < at("js_object_get_field_value"));
    assert!(at("js_object_get_field_value") < at("js_buffer_text_direct"));
    assert!(calls(&split, "js_buffer_member_builtin") > 0);
}

/// A class of the module that names the member keeps its own arm; a Buffer
/// still takes the direct entry.
#[test]
fn a_class_with_the_member_leaves_the_entry_in_place() {
    let ir = module_ir(
        "class C { toString(a: any, b: any, c: any) { return a; } } \
         export function f(b: any) { return b.toString('utf8', 1, 2); } \
         export function g(b: any, o: any) { new C(); return b.toString(o.e, o.a(), o.b); }",
    );
    assert_eq!(calls(&ir, "js_buffer_text_direct"), 2, "{ir}");
    assert_eq!(calls(&ir, "js_buffer_numeric_plain"), 1, "{ir}");
}

#[test]
fn other_members_and_argument_counts_keep_the_ordinary_call() {
    let ir = module_ir(
        "export function f(b: any, n: any) { b.readUIntBE(0, n); b.readUIntBE(0, 7); \
         b.readUIntBE(0); b.readBigInt64BE(0, 1); b.toString(); b.toString(n); b.slice(1, 2); \
         b.readInt8(0, 1); b.writeInt8(); b.readInt9(0); return b.readInt8?.(0); }",
    );
    for name in [
        "js_buffer_read_direct",
        "js_buffer_write_direct",
        "js_buffer_text_direct",
        "js_buffer_view_direct",
    ] {
        assert_eq!(calls(&ir, name), 0, "{name}");
    }
}
