//! Tests for pruned `rt.*` WASM imports and on-demand bridge string interning.

use super::{run_web_source_then, run_web_ui_source_then};
use perry_base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};

fn compile_ts_to_wasm(source: &str) -> Vec<u8> {
    let path = "prune_test.ts";
    let ast = perry_parser::parse_typescript(source, path).unwrap();
    let mut module = perry_hir::lower::lower_module(&ast, "prune_test", path).unwrap();
    perry_transform::inline_finally_into_returns(&mut module);
    perry_transform::transform_generators_without_private_frames(&mut module);
    crate::compile_modules_to_wasm(&[(path.to_string(), module)]).unwrap()
}

fn read_uleb128(bytes: &[u8], cursor: &mut usize) -> usize {
    let mut result: usize = 0;
    let mut shift: u32 = 0;
    loop {
        let byte = bytes[*cursor];
        *cursor += 1;
        result |= usize::from(byte & 0x7F) << shift;
        if (byte & 0x80) == 0 {
            return result;
        }
        shift += 7;
    }
}

fn read_wasm_name(bytes: &[u8], cursor: &mut usize) -> String {
    let len = read_uleb128(bytes, cursor);
    let slice = &bytes[*cursor..*cursor + len];
    *cursor += len;
    String::from_utf8(slice.to_vec()).unwrap()
}

fn skip_limits(bytes: &[u8], cursor: &mut usize) {
    let flags = bytes[*cursor];
    *cursor += 1;
    let _min = read_uleb128(bytes, cursor);
    if (flags & 0x01) != 0 {
        let _max = read_uleb128(bytes, cursor);
    }
}

fn parse_wasm_imports_and_data(wasm: &[u8]) -> (Vec<(String, String)>, Vec<u8>) {
    assert_eq!(&wasm[0..4], b"\0asm");
    let mut cursor = 8;
    let mut imports = Vec::new();
    let mut data_bytes = Vec::new();

    while cursor < wasm.len() {
        let section_id = wasm[cursor];
        cursor += 1;
        let section_len = read_uleb128(wasm, &mut cursor);
        let payload = &wasm[cursor..cursor + section_len];
        cursor += section_len;

        if section_id == 2 {
            let mut pos = 0;
            let count = read_uleb128(payload, &mut pos);
            for _ in 0..count {
                let module_name = read_wasm_name(payload, &mut pos);
                let field_name = read_wasm_name(payload, &mut pos);
                let kind = payload[pos];
                pos += 1;
                match kind {
                    0x00 => {
                        let _type_idx = read_uleb128(payload, &mut pos);
                    }
                    0x01 => {
                        pos += 1;
                        skip_limits(payload, &mut pos);
                    }
                    0x02 => {
                        skip_limits(payload, &mut pos);
                    }
                    0x03 => {
                        pos += 2;
                    }
                    other => panic!("unexpected WASM import kind: {other}"),
                }
                imports.push((module_name, field_name));
            }
        } else if section_id == 11 {
            data_bytes.extend_from_slice(payload);
        }
    }

    (imports, data_bytes)
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn minimal_module_imports_only_active_rt_functions() {
    let source = "const answer = 40 + 2;";
    let wasm = compile_ts_to_wasm(source);
    let (imports, _data) = parse_wasm_imports_and_data(&wasm);

    let expected = vec![
        ("rt".to_string(), "string_new".to_string()),
        ("rt".to_string(), "try_end".to_string()),
        ("rt".to_string(), "has_exception".to_string()),
        ("rt".to_string(), "mem_call".to_string()),
        ("rt".to_string(), "mem_call_i32".to_string()),
    ];
    assert_eq!(imports, expected);

    for dead in [
        "console_log",
        "fetch",
        "fetch_url",
        "array_push",
        "object_new",
        "sqlite_open",
        "is_truthy",
        "class_set_parent",
    ] {
        assert!(
            !imports
                .iter()
                .any(|(module_name, field_name)| module_name == "rt" && field_name == dead),
            "dead import rt.{dead} should not appear in ImportSection"
        );
    }

    let encoded = BASE64.encode(&wasm);
    let after_boot = format!(
        r#"
const raw = Buffer.from("{encoded}", "base64");
const mod = new WebAssembly.Module(raw);
const names = WebAssembly.Module.imports(mod).map(imp => `${{imp.module}}.${{imp.name}}:${{imp.kind}}`);
console.log(names.join(","));
"#
    );
    let output = run_web_source_then(source, &after_boot);
    assert_eq!(
        output,
        "rt.string_new:function,rt.try_end:function,rt.has_exception:function,rt.mem_call:function,rt.mem_call_i32:function"
    );
}

#[test]
fn unused_bridge_names_absent_from_data_section_and_string_table() {
    let source = r#"
const value = 10 + 32;
console.log(value);
"#;
    let wasm = compile_ts_to_wasm(source);
    let (_imports, data_section) = parse_wasm_imports_and_data(&wasm);

    let unused_names = [
        "perry_ui_widget_set_max_width",
        "crypto_sha256",
        "zlib_gzip_sync",
        "sqlite_open",
        "Authorization",
        "POST",
        "GET",
        "class_set_parent",
        "array_push",
        "object_new",
        "Int32Array",
        "rt_iteratorStep",
    ];

    for name in unused_names {
        assert!(
            !contains_bytes(&data_section, name.as_bytes()),
            "unused bridge string `{name}` should be absent from Wasm DataSection"
        );
    }
    assert!(
        contains_bytes(&data_section, b"console_log"),
        "used bridge string `console_log` should be interned into Wasm DataSection"
    );

    let output = run_web_source_then(
        source,
        r#"
const forbidden = [
  "perry_ui_widget_set_max_width",
  "crypto_sha256",
  "zlib_gzip_sync",
  "sqlite_open",
  "Authorization",
  "POST",
  "GET",
  "class_set_parent",
  "array_push",
  "object_new",
  "Int32Array",
  "rt_iteratorStep",
];
const leaked = forbidden.filter(name => stringTable.includes(name));
console.log(JSON.stringify({ zero: stringTable[0], leaked, hasLog: stringTable.includes("console_log") }));
"#,
    );
    assert_eq!(output, "42\n{\"zero\":\"\",\"leaked\":[],\"hasLog\":true}");
}

#[test]
fn string_table_zero_is_always_empty_string() {
    let minimal_wasm = compile_ts_to_wasm("const count = 7;");
    let (_imports, minimal_data) = parse_wasm_imports_and_data(&minimal_wasm);
    assert!(
        minimal_data.is_empty(),
        "minimal module with no string literals or bridge calls should emit no DataSection"
    );

    let minimal_out = run_web_source_then(
        "const count = 7;",
        r#"console.log(JSON.stringify({ len: stringTable.length, zero: stringTable[0] }));"#,
    );
    assert_eq!(minimal_out, "{\"len\":1,\"zero\":\"\"}");

    let closure_out = run_web_source_then(
        r#"
const fnVal = () => Object.keys({ a: 1 }).join(",");
console.log(fnVal());
"#,
        r#"
const keysId = stringTable.indexOf("object_keys");
console.log(JSON.stringify({ zero: stringTable[0], internedInClosure: keysId > 0 && stringTable[keysId] === "object_keys" }));
"#,
    );
    assert_eq!(closure_out, "a\n{\"zero\":\"\",\"internedInClosure\":true}");
}

#[test]
fn used_bridge_operations_interned_on_demand_and_execute() {
    let source = r#"
class Animal {
  name: string;
  constructor(name: string) {
    this.name = name;
  }
  speak(): string {
    return this.name;
  }
}

class Dog extends Animal {
  speak(): string {
    return super.speak() + ":woof";
  }
}

const obj: any = { label: "ok", count: 1 };
obj.count = 2;
const merged: any = { ...obj, extra: 3 };
const keys = Object.keys(merged).join(",");

const nums = [1, 2];
nums.push(3);
const joined = nums.join();

let caught = "";
try {
  throw new Error("boom");
} catch (err: any) {
  caught = err.message;
}

const dog = new Dog("Rex");
console.log(merged.label, merged.count, keys, joined, caught, dog.speak());
"#;
    let output = run_web_source_then(
        source,
        r#"
const required = [
  "object_new",
  "object_set",
  "object_assign",
  "object_keys",
  "array_new",
  "array_push",
  "array_join",
  "try_start",
  "throw_value",
  "class_set_method",
  "class_set_parent",
  "console_log",
];
const missing = required.filter(name => !stringTable.includes(name));
const forbidden = [
  "perry_ui_widget_set_max_width",
  "crypto_sha256",
  "zlib_gzip_sync",
  "sqlite_open",
  "Authorization",
];
const leaked = forbidden.filter(name => stringTable.includes(name));
console.log(JSON.stringify({ zero: stringTable[0], missing, leaked }));
"#,
    );
    assert_eq!(
        output,
        "ok 2 label,count,extra 1,2,3 boom Rex:woof\n{\"zero\":\"\",\"missing\":[],\"leaked\":[]}"
    );
}

#[test]
fn perry_ui_widget_set_max_width_interned_on_demand_and_executes() {
    let source = r#"
import { Text, widgetSetMaxWidth } from "perry/ui";
const label = Text("capped");
widgetSetMaxWidth(label, 640);
"#;
    let wasm = compile_ts_to_wasm(source);
    let (_imports, data_section) = parse_wasm_imports_and_data(&wasm);
    assert!(contains_bytes(
        &data_section,
        b"perry_ui_widget_set_max_width"
    ));
    assert!(!contains_bytes(&data_section, b"crypto_sha256"));
    assert!(!contains_bytes(&data_section, b"Authorization"));

    let output = run_web_ui_source_then(
        source,
        r#"
const el = [...uiHandles.values()].find(node => node && node.textContent === "capped");
console.log(JSON.stringify({
  zero: stringTable[0],
  maxWidth: el.style.maxWidth,
  hasBridge: stringTable.includes("perry_ui_widget_set_max_width"),
  hasUnused: stringTable.includes("crypto_sha256") || stringTable.includes("class_set_parent"),
}));
"#,
    );
    assert_eq!(
        output,
        "{\"zero\":\"\",\"maxWidth\":\"640px\",\"hasBridge\":true,\"hasUnused\":false}"
    );
}
