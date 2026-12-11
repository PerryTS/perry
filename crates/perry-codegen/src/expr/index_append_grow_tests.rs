//! R-APPEND-GROW: an index append (`a[i] = v` with `i == length`, or
//! `a[a.length] = v`) into a FULL array asks push's `js_array_grow_for_push`
//! for room and stores into the grown head inline; a declined grow (null) and
//! every other store still reach the exact store. Each test reads the
//! emitted IR, and the module must pass the LLVM verifier.

use crate::{compile_module, CompileOptions};

const SRC: &str = "\
export function storeAny(a: any[], i: number, v: any): void { a[i] = v; }\n\
class Holder { items: any[] = []; }\n\
export function storeField(h: Holder, i: number, v: any): void { h.items[i] = v; }\n\
interface Cap { start: number; end: number; length: number; }\n\
export function captures(count: number, base: number): Cap[] {\n\
  const captureIndices: Cap[] = [];\n\
  for (let i = 0; i < count; i++) {\n\
    const start = base + i, end = start + 3;\n\
    captureIndices[i] = { start: start, end: end, length: end - start };\n\
  }\n\
  return captureIndices;\n\
}\n\
export function appendLen(n: number): any[] {\n\
  const out: any[] = [];\n\
  for (let i = 0; i < n; i++) out[out.length] = { i: i };\n\
  return out;\n\
}\n";

fn ir() -> String {
    let src = SRC.to_string();
    let m = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "ag.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "ag", "ag.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let opts = CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).unwrap();
    let llvm = inkwell::context::Context::create();
    let parsed = crate::inprocess::parse_ir_text(&llvm, &ir, "ag")
        .unwrap_or_else(|e| panic!("parses: {e:#}\n{ir}"));
    parsed
        .verify()
        .unwrap_or_else(|e| panic!("LLVM verifier: {}\n{ir}", e.to_string()));
    ir
}

/// The text of the function whose symbol contains `name`.
fn body(ir: &str, name: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in ir.lines() {
        if l.starts_with("define") {
            inside = l.contains(name);
        }
        if inside {
            out.push_str(l);
            out.push('\n');
        }
    }
    assert!(!out.is_empty(), "{name} defined\n{ir}");
    out
}

/// The lines of every block whose label is `label` plus a `.<n>` suffix.
fn block(f: &str, label: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in f.lines() {
        if !l.starts_with(' ') && l.trim_end().ends_with(':') {
            let rest = l.trim_end().trim_end_matches(':');
            inside = rest
                .strip_prefix(label)
                .and_then(|r| r.strip_prefix('.'))
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
            continue;
        }
        if inside {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

const GROW_CALL: &str = "@js_array_grow_for_push(";

#[test]
fn a_guarded_append_at_capacity_grows_and_heals_the_local() {
    let f = body(&ir(), "storeAny");
    // The capacity miss tests `idx == length` and the default chain first.
    let grow = block(&f, "idxset.runtime_key.grow");
    assert!(grow.contains("icmp eq i32"), "{grow}");
    assert!(!grow.contains(" call "), "{grow}");
    let call = block(&f, "idxset.runtime_key.grow.call");
    assert!(call.contains(GROW_CALL), "{call}");
    // The grown head is written back to `a` and re-enters the live head.
    let grown = block(&f, "idxset.runtime_key.grown");
    assert!(grown.contains("store "), "write-back\n{grown}");
    assert!(grown.contains("idxset.runtime_key.deref.live"), "{grown}");
    let live = block(&f, "idxset.runtime_key.deref.live");
    assert!(
        live.lines()
            .next()
            .is_some_and(|l| l.contains("phi i64") && l.matches('[').count() == 3),
        "the head phi has the grown incoming\n{live}"
    );
    // A declined grow and every other miss keep the exact store.
    assert!(
        f.contains("@js_typed_feedback_array_set_index_or_string("),
        "{f}"
    );
}

#[test]
fn a_property_receiver_grows_without_a_write_back() {
    let f = body(&ir(), "storeField");
    assert!(f.contains(GROW_CALL), "{f}");
    // `h.items` has no binding to heal (the exact store has none either):
    // the grown block only branches back.
    // Every `<prefix>.grown.<n>` block of the function.
    let grown: String = f
        .lines()
        .filter(|l| !l.starts_with(' ') && l.trim_end().ends_with(':'))
        .filter_map(|l| {
            let label = l.trim_end().trim_end_matches(':');
            let (stem, n) = label.rsplit_once('.')?;
            (stem.ends_with(".grown") && n.chars().all(|c| c.is_ascii_digit()))
                .then(|| block(&f, stem))
        })
        .collect();
    assert!(!grown.is_empty(), "a grown block\n{f}");
    assert!(!grown.contains("store"), "{grown}");
}

#[test]
fn the_capture_list_shape_grows_inline() {
    // `captureIndices[i] = {...}` from `[]`: the first store meets capacity
    // 0. Whichever tier takes the site, its full case asks for room. (The
    // slot-local fast store's own arm is covered by
    // `computed_store_rooting_tests::a_full_dense_append_grows_into_extend_inline`.)
    let f = body(&ir(), "captures");
    assert!(f.contains(GROW_CALL), "{f}");
}

#[test]
fn an_append_by_length_grows_and_reenters_the_header() {
    let f = body(&ir(), "appendLen");
    let call = block(&f, "append.grow");
    assert!(call.contains(GROW_CALL), "{call}");
    let grown = block(&f, "append.grown");
    assert!(grown.contains("store "), "home write-back\n{grown}");
    let header = block(&f, "append.header");
    let phis = header.lines().take_while(|l| l.contains(" phi ")).count();
    assert_eq!(phis, 2, "head and box phis\n{header}");
    assert!(f.contains("@js_array_append_set("), "{f}");
}

#[test]
fn the_in_capacity_store_has_no_grow_call() {
    let f = body(&ir(), "storeAny");
    // The grow call sits only in its own block: the in-capacity arms are
    // call-free as before.
    for label in [
        "idxset.runtime_key.probe",
        "idxset.runtime_key.append",
        "idxset.runtime_key.deref.live",
    ] {
        let b = block(&f, label);
        assert!(!b.contains(GROW_CALL), "{label}\n{b}");
    }
}
