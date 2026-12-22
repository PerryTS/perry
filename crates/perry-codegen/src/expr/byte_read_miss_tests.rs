//! A byte READ on a receiver that only a declaration names (a `Uint8Array`
//! or `Buffer` parameter, a reassigned binding) keeps its guarded inline load
//! and hoisted proof; its miss hands the boxed receiver to the complete
//! `[[Get]]`, so a `null` or `undefined` receiver throws instead of reading
//! `undefined` / `0` through an untagged handle.
use crate::expr::class_field_barrier_tests::ir_opts;

fn ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "main.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "main.ts", "main.ts").unwrap();
    String::from_utf8(crate::compile_module(&m, ir_opts()).unwrap())
        .expect("LLVM IR should be UTF-8")
}

/// `(label, body)` of each block of the function whose name contains `name`.
fn blocks(ir: &str, name: &str) -> Vec<(String, String)> {
    let func = ir
        .split("\ndefine ")
        .find(|f| f.lines().next().is_some_and(|l| l.contains(name)))
        .unwrap_or_else(|| panic!("no function `{name}`:\n{ir}"));
    let mut out: Vec<(String, String)> = Vec::new();
    for line in func.lines() {
        if !line.starts_with(char::is_whitespace) && line.ends_with(':') {
            out.push((line.trim_end_matches(':').to_string(), String::new()));
        } else if let Some((_, body)) = out.last_mut() {
            body.push_str(line.trim());
            body.push('\n');
        }
    }
    out
}

fn miss_keeps_tag(blocks: &[(String, String)], miss: &str, helper: &str) {
    assert!(
        blocks.iter().any(|(label, body)| {
            label.starts_with(miss) && body.contains("@js_dyn_index_get(double ")
        }),
        "the `{miss}` miss must take the boxed [[Get]]: {blocks:?}"
    );
    assert!(
        blocks.iter().all(|(_, body)| !body.contains(helper)),
        "no miss may pass the untagged handle to `{helper}`: {blocks:?}"
    );
}

#[test]
fn an_unproven_receiver_keeps_its_tag_on_the_byte_read_miss() {
    let ir = ir(r#"
function sumI32(b: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + (b[i] | 0)) | 0;
  return s;
}
const receivers: any[] = [new Uint8Array(4), undefined, null];
for (const b of receivers) sumI32(b, 4);
"#);
    miss_keeps_tag(
        &blocks(&ir, "__sumI32"),
        "u8c.get.slow",
        "@js_uint8array_get(",
    );
}

#[test]
fn an_unproven_buffer_keeps_its_tag_on_the_byte_read_miss() {
    let ir = ir(r#"
function sumI32(b: Buffer, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + (b[i] | 0)) | 0;
  return s;
}
const receivers: any[] = [Buffer.alloc(4), undefined, null];
for (const b of receivers) sumI32(b, 4);
"#);
    miss_keeps_tag(&blocks(&ir, "__sumI32"), "u8c.get.slow", "@js_buffer_get(");
}

#[test]
fn a_reassigned_receiver_keeps_its_tag_on_the_byte_value_read_miss() {
    let ir = ir(r#"
function sum(b: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { s += b[i]; if (i === 1) b = null as any; }
  return s;
}
console.log(sum(new Uint8Array(4), 4));
"#);
    miss_keeps_tag(
        &blocks(&ir, "__sum"),
        "u8c.getv.fallback",
        "@js_uint8array_index_get_value(",
    );
}
