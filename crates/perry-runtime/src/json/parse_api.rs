//! Public FFI entry points for JSON parsing.
//!
//! Includes `js_json_parse`, the null-tolerant `js_json_parse_or_null` shim,
//! the tape-mode selector, and the schema-directed `js_json_parse_typed_array`
//! fast path used by `JSON.parse<T[]>(blob)`.

use super::*;
use crate::{JSValue, StringHeader, js_string_from_bytes};

crate::cteval!(pure);
/// ECMA-262 JSON.parse step 1: `JText = ? ToString(text)`. Coerces the
/// argument to a heap string with full ToString semantics (so `null` → "null",
/// `123` → "123", `true` → "true", etc.), but — unlike `String(x)` — throws a
/// TypeError for a Symbol argument, matching `ToString(symbol)`. Used by the
/// `JSON.parse` codegen arm. (#4578)
#[unsafe(no_mangle)]
pub extern "C" fn js_json_text_to_string(value: f64) -> *mut StringHeader {
    if unsafe { crate::symbol::js_is_symbol(value) != 0 } {
        crate::collection_iter::throw_type_error("Cannot convert a Symbol value to a string");
    }
    crate::builtins::js_string_coerce(value)
}

// Anchor so the auto-optimize bitcode rebuild doesn't dead-strip this
// codegen-only `#[unsafe(no_mangle)]` (see KEEP_RAW_JSON in json/raw_json.rs).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JSON_TEXT_TO_STRING: extern "C" fn(f64) -> *mut StringHeader = js_json_text_to_string;

// ─── JSON.parse ───────────────────────────────────────────────────────────────

/// JSON.parse(text) shim that returns `null` for a null input instead
/// of throwing `Unexpected end of JSON input`. Used by codegen dispatch
/// rows whose runtime FFI returns `*mut StringHeader` containing JSON
/// for the success path and a null pointer for the failure path (e.g.
/// `jwt.verify` on a bad signature). User code expects a null-return,
/// not an uncaught exception that aborts the process. Issue #927.
///
/// # Safety
///
/// `text_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_json_parse_or_null(text_ptr: *const StringHeader) -> JSValue {
    if text_ptr.is_null() {
        return JSValue::null();
    }
    js_json_parse(text_ptr)
}

#[cfg(test)]
pub(crate) unsafe fn test_json_parse_direct(text_ptr: *const StringHeader) -> JSValue {
    assert!(!text_ptr.is_null());
    let len = (*text_ptr).byte_len as usize;
    let data_ptr = crate::string::string_data(text_ptr);
    let bytes = std::slice::from_raw_parts(data_ptr, len);

    crate::gc::gc_suppress();
    let text_root = parse_root_push(JSValue::string_ptr(text_ptr as *mut StringHeader));
    let mut parser = DirectParser::new_batched_from_string(bytes, text_ptr);
    let result = parser.parse_value();
    let _ = parser.finish();
    parse_root_push(result);
    crate::gc::gc_unsuppress();
    parse_root_restore(text_root);
    result
}

fn range_error(message: &str) -> crate::error::CoreError {
    let msg_ptr = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::error::CoreError::range_error(msg_ptr)
}

fn throw_syntax_error(message: &str) -> ! {
    let msg_ptr = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::syntax_error(msg_ptr))
}

/// A SyntaxError whose message is WTF-8 (V8 quotes the source, which may hold
/// lone surrogates).
fn syntax_error_bytes(message: &[u8]) -> crate::error::CoreError {
    let msg_ptr = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::error::CoreError::syntax_error(msg_ptr)
}

fn throw_syntax_error_bytes(message: &[u8]) -> ! {
    crate::exception::throw_core(syntax_error_bytes(message))
}

/// The message of a failed `JSON.parse`: V8's (`parse_error`), or the
/// located fallback should the fast parser reject a source V8's grammar takes.
fn parse_failure_message(bytes: &[u8], byte_offset: usize) -> Vec<u8> {
    super::parse_error::v8_parse_error_message(bytes)
        .unwrap_or_else(|| malformed_json_message(bytes, byte_offset).into_bytes())
}

fn throw_range_error(message: &str) -> ! {
    crate::exception::throw_core(range_error(message))
}

/// JSON.parse positions use JavaScript UTF-16 code units, while the direct
/// parser indexes the WTF-8 payload in bytes. This runs only after a syntax
/// failure, so successful parses do not scan their input again.
fn malformed_json_message(bytes: &[u8], byte_offset: usize) -> String {
    let offset = byte_offset.min(bytes.len());
    let position = crate::string::compute_utf16_len_wtf8(&bytes[..offset]);
    let mut line = 1usize;
    let mut line_start = 0usize;
    let mut previous_cr = false;
    for (index, &byte) in bytes[..offset].iter().enumerate() {
        match byte {
            b'\r' => {
                line += 1;
                line_start = index + 1;
                previous_cr = true;
            }
            b'\n' => {
                if !previous_cr {
                    line += 1;
                }
                line_start = index + 1;
                previous_cr = false;
            }
            _ => previous_cr = false,
        }
    }
    let column = crate::string::compute_utf16_len_wtf8(&bytes[line_start..offset]) + 1;
    format!(
        "JSON parse error: malformed input at position {position} (line {line} column {column})"
    )
}

#[test]
fn malformed_json_reports_the_first_utf16_error_location() {
    let cases: &[(&[u8], usize, &str)] = &[
        (
            b"{\n  \"a\": 1,\n  \"b\": 2,,\n}\n",
            21,
            "position 21 (line 3 column 10)",
        ),
        ("{\"🙂\":1}x".as_bytes(), 10, "position 8 (line 1 column 9)"),
        (b"[01]", 2, "position 2 (line 1 column 3)"),
        (b"\"a\\q\"", 3, "position 3 (line 1 column 4)"),
        (b"\"\\u12x4\"", 5, "position 5 (line 1 column 6)"),
        (b"trux", 3, "position 3 (line 1 column 4)"),
        (b"{\r\n\"x\":1,,}", 9, "position 9 (line 2 column 7)"),
    ];
    for &(bytes, expected_offset, location) in cases {
        let _suppress = crate::gc::GcSuppressScope::new();
        let mut parser = DirectParser::new(bytes);
        unsafe { parser.parse_value() };
        assert!(!parser.finish(), "input should be invalid: {bytes:?}");
        assert_eq!(parser.error_offset(), expected_offset, "{bytes:?}");
        assert!(malformed_json_message(bytes, parser.error_offset()).ends_with(location));
    }
}

#[test]
fn malformed_deep_json_reports_the_iterative_scanners_location() {
    let depth = crate::json::parser::MAX_RECURSIVE_NESTING_DEPTH + 1;
    let mut bytes = vec![b'['; depth];
    bytes.extend_from_slice(b"0,\n]");
    bytes.extend(std::iter::repeat_n(b']', depth - 1));
    let offset = crate::json_tape::malformed_offset(&bytes);
    assert_eq!(offset, depth + 3);
    assert!(
        malformed_json_message(&bytes, offset)
            .ends_with(&format!("position {} (line 2 column 1)", depth + 3))
    );
}

/// Whole-document nesting classifier for the cold paths only: a direct parse
/// that failed (malformed, or deeper than the native bound?) and a forced tape
/// above the lazy size ceiling. Valid documents never pay it: `DirectParser`
/// bounds its own recursion (`enter_container`), so the three parse entries
/// (`js_json_parse`, `js_json_parse_result`, the typed-array path) share one
/// decision inside the descent instead of a scan each. The first version of
/// the depth fix guarded only one of the three and appeared to do nothing at
/// all, because the entry point codegen actually calls was one of the others.
fn requires_iterative_parse(bytes: &[u8]) -> bool {
    // Every nesting level requires an opening byte, even in malformed input.
    // A scalar root is parsed and then `finish` rejects any second token, so
    // bytes after it can never recurse. Keep both cheap proofs here so large
    // string roots do not pay a complete nesting scan.
    bytes.len() > crate::json::parser::MAX_RECURSIVE_NESTING_DEPTH
        && bytes
            .iter()
            .copied()
            .find(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
            .is_some_and(|b| matches!(b, b'{' | b'['))
        && crate::json::parser::nesting_depth_exceeds(
            bytes,
            crate::json::parser::MAX_RECURSIVE_NESTING_DEPTH,
        )
}

#[test]
fn json_parse_entry_depth_bound_preserves_the_first_excess_opening() {
    let limit = crate::json::parser::MAX_RECURSIVE_NESTING_DEPTH;
    assert!(!requires_iterative_parse(&vec![b'['; limit]));
    assert!(requires_iterative_parse(&vec![b'['; limit + 1]));
    assert!(!requires_iterative_parse(&vec![b'}'; limit + 1]));
    let quoted = format!("\"{}\"", "[".repeat(limit + 1));
    assert!(!requires_iterative_parse(quoted.as_bytes()));
}

#[cfg(test)]
fn direct_parse_depth_exceeded(input: &[u8], shape_keys: Option<&[u8]>) -> bool {
    let saved_roots = parse_root_save_len();
    let exceeded = {
        let _suppress = crate::gc::GcSuppressScope::new();
        unsafe {
            match shape_keys {
                Some(keys) => {
                    let shape = build_shape_hint(keys.as_ptr(), keys.len() as u32, 1)
                        .expect("one packed key builds a shape hint");
                    let mut parser = DirectParser::with_shape(input, shape);
                    parser.parse_array_typed();
                    let _ = parser.finish();
                    parser.depth_exceeded()
                }
                None => {
                    let mut parser = DirectParser::new(input);
                    parser.parse_value();
                    let _ = parser.finish();
                    parser.depth_exceeded()
                }
            }
        }
    };
    parse_root_restore(saved_roots);
    exceeded
}

/// The descent replaces the whole-document pre-scan, so it must draw the
/// same line: at the bound stays direct, one past it aborts with the flag,
/// and neither closers, quoted openers nor a shallow syntax error count.
///
/// The bound is sized for the release runtime's frames; a debug test build's
/// parser frames are several times larger, so the 1000-level cases run on a
/// roomy worker thread rather than the harness's default stack.
#[test]
fn direct_parser_bounds_nesting_inside_the_descent() {
    std::thread::Builder::new()
        .name("json-depth-bound".into())
        .stack_size(256 * 1024 * 1024)
        .spawn(direct_parser_bounds_nesting_inside_the_descent_body)
        .expect("worker thread starts")
        .join()
        .expect("depth-bound checks do not panic");
}

#[cfg(test)]
fn direct_parser_bounds_nesting_inside_the_descent_body() {
    let limit = crate::json::parser::MAX_RECURSIVE_NESTING_DEPTH;
    let mut at_bound = vec![b'['; limit];
    at_bound.extend(std::iter::repeat_n(b']', limit));
    assert!(!direct_parse_depth_exceeded(&at_bound, None));
    assert!(direct_parse_depth_exceeded(&vec![b'['; limit + 1], None));
    assert!(direct_parse_depth_exceeded(
        &b"{\"a\":".repeat(limit + 1),
        None
    ));
    assert!(!direct_parse_depth_exceeded(&vec![b'}'; limit + 1], None));
    let quoted = format!("\"{}\"", "[".repeat(limit + 1));
    assert!(!direct_parse_depth_exceeded(quoted.as_bytes(), None));
    assert!(!direct_parse_depth_exceeded(b"[?,[[[[", None));

    // The shaped-record path counts the outer array and every record level.
    let typed_records = |records: usize| {
        let mut input = b"[".to_vec();
        input.extend_from_slice(&b"{\"x\":".repeat(records));
        input.push(b'1');
        input.extend(std::iter::repeat_n(b'}', records));
        input.push(b']');
        input
    };
    assert!(direct_parse_depth_exceeded(
        &typed_records(limit),
        Some(b"x\0")
    ));
    assert!(!direct_parse_depth_exceeded(
        &typed_records(limit - 1),
        Some(b"x\0")
    ));
}

fn exceeds_iterative_budget(bytes: &[u8]) -> bool {
    crate::json::parser::nesting_depth_exceeds(
        bytes,
        crate::json::parser::MAX_ITERATIVE_NESTING_DEPTH,
    )
}

fn iterative_budget_message() -> String {
    format!(
        "JSON.parse: input exceeds the {}-level iterative nesting budget",
        crate::json::parser::MAX_ITERATIVE_NESTING_DEPTH
    )
}

/// Parse a deeply nested document through the flat tape representation. Tape
/// construction validates syntax with an explicit heap stack; materialization
/// likewise keeps pending containers on the heap. This path runs only beyond
/// the recursive fast path's safe depth, so ordinary JSON keeps its existing
/// allocation and shape-specialization behavior.
unsafe fn try_parse_deep_iterative(text_ptr: *const StringHeader, len: usize) -> Option<JSValue> {
    let text_root = parse_root_push(JSValue::string_ptr(text_ptr as *mut StringHeader));
    let result = crate::json_tape::with_built_tape_raw(
        crate::string::string_data(text_ptr),
        len,
        |tape_entries| {
            crate::gc::gc_collect_pending_suppressed_parse();
            super::stringify_flat::service_json_output_sweep_boundary();
            crate::gc::gc_check_trigger();
            let gc_allocation = crate::gc::JsonParseAllocation::begin(len);
            crate::gc::gc_suppress();

            let bytes = {
                let moved = parse_root_get(text_root);
                let hdr = moved.as_string_ptr();
                // Canonical payload accessor, not an open-coded header offset.
                std::slice::from_raw_parts(crate::string::string_data(hdr), len)
            };
            let result = crate::json_tape::materialize_iterative(tape_entries, bytes);
            if let Some(value) = result {
                parse_root_push(value);
            }

            crate::gc::gc_unsuppress();
            super::stringify_flat::finish_parse_gc_accounting();
            crate::gc::gc_schedule_parse_boundary_collection_if_pressure();
            gc_allocation.finish();
            result
        },
    )
    .flatten();
    parse_root_restore(text_root);

    super::parse_scalar::clear_oversized_key_cache();

    result
}

/// Non-throwing JSON parse entry for APIs that must reject a Promise rather than
/// synchronously throwing through `JSON.parse`'s FFI boundary.
///
/// # Safety
///
/// `text_ptr` must be null or a Perry-runtime `StringHeader`.
pub unsafe fn js_json_parse_core_result(
    text_ptr: *const StringHeader,
) -> Result<JSValue, crate::error::CoreError> {
    if text_ptr.is_null() {
        return Err(crate::builtin_value_support::syntax_error(
            "Unexpected end of JSON input",
        ));
    }
    let len = (*text_ptr).byte_len as usize;
    let data_ptr = crate::string::string_data(text_ptr);
    if len == 0 {
        return Err(crate::builtin_value_support::syntax_error(
            "Unexpected end of JSON input",
        ));
    }
    if len == 2 && *data_ptr == b'{' && *data_ptr.add(1) == b'}' {
        return Ok(super::parse_empty::allocate_empty_object());
    }
    if matches!(*data_ptr, b'{' | b'[') {
        return parse_result_slow(text_ptr, len);
    }
    parse_result_noncontainer(text_ptr, len)
}

#[inline(never)]
unsafe fn parse_result_noncontainer(
    text_ptr: *const StringHeader,
    len: usize,
) -> Result<JSValue, crate::error::CoreError> {
    let bytes = std::slice::from_raw_parts(crate::string::string_data(text_ptr), len);
    if let Some(value) = super::parse_scalar::try_parse_scalar(bytes) {
        // Decoding has finished. Neither the result nor any remaining local
        // use needs a heap pointer, so pending work can run without a parse
        // root or suppression/rebaseline cycle. Keep the existing debt hook.
        crate::gc::gc_collect_pending_suppressed_parse();
        super::parse_scalar::clear_oversized_key_cache();
        return Ok(value);
    }

    parse_result_slow(text_ptr, len)
}

// Keep the rooted/allocating parser's stack frame out of scalar calls.
#[inline(never)]
unsafe fn parse_result_slow(
    text_ptr: *const StringHeader,
    len: usize,
) -> Result<JSValue, crate::error::CoreError> {
    // Derive the borrow here, rather than passing a shared-reference argument
    // whose function-wide protection would cross the collection points below.
    let data_ptr = (text_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data_ptr, len);
    if let Some(value) = try_reuse_parse_object_template(text_ptr, len) {
        return Ok(value);
    }
    if super::parse_empty::is_empty_object(bytes) {
        return Ok(super::parse_empty::allocate_empty_object());
    }
    if len <= super::parse_inline_object::MAX_BYTES {
        if let Some(field) = super::parse_inline_object::decode_one_field(bytes)
            && let Some(value) = super::parse_inline_object::allocate_one_field(field)
        {
            return Ok(value);
        }
        if let Some(plan) = super::parse_inline_object::decode(bytes)
            && let Some(value) = super::parse_inline_object::allocate(&plan)
        {
            return Ok(value);
        }
    }

    // #7341: root the source string BEFORE the collection points, then
    // re-derive the input slice from the rooted value.
    // Pushing `text_ptr` after a collection would root an address the collector
    // had already moved away from, so re-deriving from that slot would return
    // the same stale pointer. Rooting first means the collector rewrites the
    // slot and the parser receives the post-move payload.
    let text_root = parse_root_push(JSValue::string_ptr(text_ptr as *mut StringHeader));

    crate::gc::gc_collect_pending_suppressed_parse();
    super::stringify_flat::service_json_output_sweep_boundary();
    crate::gc::gc_check_trigger();
    let gc_allocation = crate::gc::JsonParseAllocation::begin(len);
    crate::gc::gc_suppress();

    //
    // `bytes` above was taken before `gc_check_trigger`, which can move the
    // source string. `text_root` keeps the string alive and the collector
    // rewrites that root, so re-reading the header now yields the post-move
    // payload address.
    let bytes = {
        let moved = crate::json::parse_root_get(text_root);
        let hdr = moved.as_string_ptr();
        // Canonical payload accessor, not an open-coded header offset.
        std::slice::from_raw_parts(crate::string::string_data(hdr), len)
    };
    let source = parse_root_get(text_root).as_string_ptr();
    let mut parser = DirectParser::new_batched_from_string(bytes, source);
    let result = parser.parse_value();
    let parse_ok = parser.finish();
    let error_offset = if parse_ok { 0 } else { parser.error_offset() };
    let depth_exceeded = parser.depth_exceeded();
    if parse_ok {
        remember_parse_object_template(source, len, result);
    }
    parse_root_push(result);
    crate::gc::gc_unsuppress();
    super::stringify_flat::finish_parse_gc_accounting();
    crate::gc::gc_schedule_parse_boundary_collection_if_pressure();
    gc_allocation.finish();
    // Re-derive the source from its root before releasing it: a failed parse
    // may still hand the document to the heap-stack parser, which installs
    // its own root, and nothing in between collects.
    let text = parse_root_get(text_root).as_string_ptr();
    parse_root_restore(text_root);

    super::parse_scalar::clear_oversized_key_cache();

    if !parse_ok {
        if failed_direct_parse_is_deep(depth_exceeded, text, len) {
            return parse_deep_or_error(text, len);
        }
        let bytes = std::slice::from_raw_parts(crate::string::string_data(text), len);
        return Err(syntax_error_bytes(&parse_failure_message(
            bytes,
            error_offset,
        )));
    }

    Ok(result)
}

const LAZY_MAX_BLOB_BYTES: usize = 16 * 1024 * 1024;

/// JSON.parse(text) -> any
///
/// Uses a direct recursive-descent parser that constructs Perry JSValues
/// without any intermediate representation.
/// One tape-eligibility gate for BOTH parse entries.
///
/// Both entries share this gate so they cannot drift apart: a typed entry
/// (`js_json_parse_typed_array`) with no gate of its own would run the "schema-directed
/// fast path" slower than the generic tape parser it claims to specialize.
///
/// Tape laziness currently pays off only for top-level arrays: object/scalar
/// roots materialize eagerly after building the tape, so they do two parses'
/// worth of work. Peek the first meaningful byte and keep object-root API
/// payloads on the direct parser. The size window: lazy fires at 1 KB and
/// above (tiny parses don't pay the tape build) and below 16 MB (very large
/// blobs are dominated by the iterate-all idiom, where the direct parser's
/// tree-build is faster end-to-end).
pub(crate) fn tape_route_eligible(len: usize, bytes: &[u8]) -> bool {
    const LAZY_MIN_BLOB_BYTES: usize = 1024;
    match tape_mode_from_env() {
        TapeMode::ForceOn => true,
        TapeMode::ForceOff => false,
        TapeMode::Auto => {
            (LAZY_MIN_BLOB_BYTES..=LAZY_MAX_BLOB_BYTES).contains(&len)
                && bytes
                    .iter()
                    .copied()
                    .find(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
                    == Some(b'[')
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
/// x86-64 Linux: the parse with the collection its caller's garbage asks for run
/// in front of it (rule R-ENTRY-ORIGIN, `pheap::scan::from_compiled`). Reached
/// only by the tail call in [`js_json_parse`], whose frame is gone: the stack
/// pointer and the callee-saved registers are the caller's. They are recorded
/// before any frame of the runtime exists, so the collection reads the caller
/// and not what earlier calls left below it. The record is popped before the
/// parse runs.
#[unsafe(naked)]
unsafe extern "C" fn parse_after_collection(text_ptr: *const StringHeader) -> JSValue {
    core::arch::naked_asm!(
        ".cfi_startproc",
        // `ScanOrigin`: rsp, then rbx, rbp, r12..r15.
        "push r15",
        ".cfi_adjust_cfa_offset 8",
        "push r14",
        ".cfi_adjust_cfa_offset 8",
        "push r13",
        ".cfi_adjust_cfa_offset 8",
        "push r12",
        ".cfi_adjust_cfa_offset 8",
        "push rbp",
        ".cfi_adjust_cfa_offset 8",
        "push rbx",
        ".cfi_adjust_cfa_offset 8",
        "lea rax, [rsp + 56]",
        "push rax",
        ".cfi_adjust_cfa_offset 8",
        "mov rsi, rsp",
        "call {collect}",
        "add rsp, 56",
        ".cfi_adjust_cfa_offset -56",
        "mov rdi, rax",
        "jmp {parse}",
        ".cfi_endproc",
        collect = sym collect_before_parse,
        parse = sym parse_entered,
    )
}

/// Run what is due with the caller's frame as the scan origin. The text is all
/// this entry holds, and a parse root keeps it.
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
unsafe extern "C" fn collect_before_parse(
    text_ptr: *const StringHeader,
    origin: &crate::pheap::scan::ScanOrigin,
) -> *const StringHeader {
    let text_root = parse_root_push(JSValue::string_ptr(text_ptr as *mut StringHeader));
    crate::gc::gc_collect_before_parse_of(origin);
    let text_ptr = parse_root_get(text_root).as_string_ptr();
    parse_root_restore(text_root);
    text_ptr
}

crate::cteval!(pure);
/// # Safety
/// `text_ptr` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_json_parse(text_ptr: *const StringHeader) -> JSValue {
    #[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
    if !text_ptr.is_null() && crate::gc::gc_due_before_parse() {
        become parse_after_collection(text_ptr);
    }
    parse_entered(text_ptr)
}

#[inline]
unsafe extern "C" fn parse_entered(text_ptr: *const StringHeader) -> JSValue {
    if text_ptr.is_null() {
        throw_syntax_error("Unexpected end of JSON input");
    }
    let len = (*text_ptr).byte_len as usize;
    let data_ptr = (text_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    if len == 0 {
        throw_syntax_error("Unexpected end of JSON input");
    }
    if len == 2 && *data_ptr == b'{' && *data_ptr.add(1) == b'}' {
        return super::parse_empty::allocate_empty_object();
    }
    if matches!(*data_ptr, b'{' | b'[') {
        return parse_slow(text_ptr, len);
    }
    parse_noncontainer(text_ptr, len)
}

// Keep scalar decoding's register frame off the ordinary container branch.
#[inline(never)]
unsafe fn parse_noncontainer(text_ptr: *const StringHeader, len: usize) -> JSValue {
    let bytes = std::slice::from_raw_parts(crate::string::string_data(text_ptr), len);
    if let Some(value) = super::parse_scalar::try_parse_scalar(bytes) {
        // No input access follows this collection point, and `value` is
        // entirely inline. Allocating parses retain their existing flow.
        crate::gc::gc_collect_pending_suppressed_parse();
        super::parse_scalar::clear_oversized_key_cache();
        return value;
    }
    parse_slow(text_ptr, len)
}

#[inline(never)]
unsafe fn parse_slow(text_ptr: *const StringHeader, len: usize) -> JSValue {
    let data_ptr = (text_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data_ptr, len);
    if let Some(value) = try_reuse_parse_object_template(text_ptr, len) {
        return value;
    }
    if super::parse_empty::is_empty_object(bytes) {
        return super::parse_empty::allocate_empty_object();
    }
    if len <= super::parse_inline_object::MAX_BYTES {
        if let Some(field) = super::parse_inline_object::decode_one_field(bytes)
            && let Some(value) = super::parse_inline_object::allocate_one_field(field)
        {
            return value;
        }
        if let Some(plan) = super::parse_inline_object::decode(bytes)
            && let Some(value) = super::parse_inline_object::allocate(&plan)
        {
            return value;
        }
    }
    // Eligible top-level arrays stay lazy unless this thread's lazy arrays have
    // been getting fully traversed; see `traversal_feedback`.
    let use_tape = tape_route_eligible(len, bytes)
        && !(matches!(tape_mode_from_env(), TapeMode::Auto)
            && super::traversal_feedback::prefer_eager());
    // The tape's explicit stack proves shallow/deep admission in its syntax
    // pass, and the direct parser bounds its own descent. Only a forced tape
    // above the lazy size ceiling still needs the whole-document scan: a huge
    // over-budget input must fail before reserving its native tape.
    if use_tape && len > LAZY_MAX_BLOB_BYTES && requires_iterative_parse(bytes) {
        return parse_deep_or_throw(text_ptr, len);
    }

    // Pending parse debt can evacuate the input before the later trigger.
    // Root once for both routes and derive every later borrow from this slot.
    let text_root = parse_root_push(JSValue::string_ptr(text_ptr as *mut StringHeader));
    crate::gc::gc_collect_pending_suppressed_parse();
    // Tape-based lazy parse is the default for top-level arrays on blobs larger than the
    // size threshold. The runtime's adaptive handling (walk cursor + cumulative-walk threshold
    // + sparse cache + force-materialize-on-mutate) means lazy is safe for non-tiny blobs.
    // The lower bound keeps tape-build overhead off sub-1 KB parses, so RSS-sensitive
    // parse-churn loops use the tape path once payloads are larger than the direct tiny case.
    //
    // Escape hatches: `PERRY_JSON_TAPE=0` forces the direct parser
    // for every parse (correctness fallback if a workload hits an
    // unaudited code path on the lazy side). `PERRY_JSON_TAPE=1`
    // forces tape for every parse including small ones (useful for
    // testing). Any other value is treated as "auto" (the default).
    // Lazy parse is a win on workloads that touch only a subset of
    // a parsed top-level array — the tape build cost is ~one-shot
    // O(n) but each unread element saves the full subtree
    // materialization. Workloads that iterate the WHOLE array (the
    // canonical "filter all records, stringify the result" shape)
    // are slower than direct unless a scan is detected, and `lazy_get`'s
    // cumulative walk-steps counter provably cannot see one: a sequential walk costs one tape
    // step per element, so it accumulates `n` against a `2n` threshold and never trips, and
    // every element is materialized one at a time at ~1.8× the batch parser's cost for the same
    // tree, then merged. #7478 adds the missing signal, a consecutive-ascending streak
    // (`LazyArrayHeader::sequential_streak`) that trips `json_tape::scan_flip_threshold` EARLY,
    // while the sparse cache is still nearly empty, so `force_materialize_lazy` takes
    // #7499's batch reparse for the whole remainder instead of
    // finishing element-wise. The tape build itself is still additive
    // on this shape; see #7478 for the measured decomposition.
    //
    // The auto-mode size window: lazy fires at 1 KB and above (tiny
    // parses don't pay the tape build) and below 16 MB (very large
    // blobs are dominated by the iterate-all idiom in practice —
    // 108 MB honest_bench full fixture, server log dumps, dataset
    // ETL — and the direct parser's tree-build is faster end-to-
    // end than tape + materialize). The upper bound keeps those
    // very large cases direct while the lower bound keeps
    // JSON churn bounded for sub-collector-scale payloads.
    //
    // Escape hatch via PERRY_JSON_TAPE=1 (force lazy regardless
    // of size, useful for testing) / =0 (force direct, useful as
    // a correctness fallback).
    if use_tape && let Some(result) = try_parse_via_tape(text_root, len) {
        parse_root_restore(text_root);
        return result;
    }
    // A declined tape (malformed, or past the iterative budget) falls
    // through to the direct parser, whose own depth accounting hands deep
    // input to the heap-stack parser after the failed descent.

    // #64 follow-up: opportunistic pre-parse cleanup. When parse runs in a
    // tight loop (e.g. `for (let i=0; i<N; i++) JSON.parse(blob);`), each
    // call suppresses GC for its duration, and the post-parse malloc-trigger
    // bump defers collection of the PREVIOUS iteration's now-dead tree.
    // Garbage accumulates until the arena trigger fires — typically during
    // the next stringify, producing one 100ms+ pause that walks every dead
    // block from every iteration. Calling `gc_check_trigger` here (before
    // suppression) lets the trigger fire normally between iterations so
    // garbage is shed incrementally. The new <10%-freed-doubles-step rule
    // in `gc_check_trigger` protects adversarial cases (previous stringify
    // result strings sharing blocks with interned keys) from retrigger
    // thrash when block-persistence keeps everything alive.
    // #7341: root the source string BEFORE `gc_check_trigger`, and re-derive
    // the input slice from the rooted value afterwards.
    //
    // The `gc_check_trigger()` immediately below is deliberate — see the
    // comment above, it is what keeps parse-churn garbage shedding between
    // iterations — but it is a COLLECTION POINT, and both `bytes` and
    // `text_ptr` were derived above it. An evacuating minor there moves the
    // source string, and the parser then reads the pre-collection address for
    // the entire parse; the from-space quarantine reports it as a fault at
    // `parse_value + 36`, on the very first `peek()`.
    //
    // Pushing the root first is what makes the re-read work. The old order
    // pushed it AFTER the trigger, which roots an address the collector has
    // already moved away from — so re-deriving from that slot returns the same
    // stale pointer and fixes nothing. Rooting first means the collector
    // rewrites the slot, and the re-read yields the post-move payload.
    super::stringify_flat::service_json_output_sweep_boundary();
    crate::gc::gc_check_trigger();

    // Suppress GC for the duration of the parse. Parse is synchronous and
    // roots all intermediates in PARSE_ROOTS, so no collection is needed
    // until we're done. This eliminates O(n*m) overhead from mid-parse GC
    // cycles walking an ever-growing live set (issue #59).
    let gc_allocation = crate::gc::JsonParseAllocation::begin(len);
    crate::gc::gc_suppress();

    let bytes = {
        let moved = crate::json::parse_root_get(text_root);
        let hdr = moved.as_string_ptr();
        // Canonical payload accessor, not an open-coded header offset.
        std::slice::from_raw_parts(crate::string::string_data(hdr), len)
    };

    let source = parse_root_get(text_root).as_string_ptr();
    let mut parser = DirectParser::new_batched_from_string(bytes, source);
    let result = parser.parse_value();
    let parse_ok = parser.finish();
    let error_offset = if parse_ok { 0 } else { parser.error_offset() };
    let depth_exceeded = parser.depth_exceeded();
    if parse_ok {
        remember_parse_object_template(source, len, result);
    }
    parse_root_push(result);

    // Complete construction and record debt without collecting the result
    // before returning. The scheduler owns the bounded lifetime grace period;
    // all object layouts and old-to-young edges are already complete.
    crate::gc::gc_unsuppress();
    super::stringify_flat::finish_parse_gc_accounting();
    crate::gc::gc_schedule_parse_boundary_collection_if_pressure();
    gc_allocation.finish();
    // Re-derive the source from its root before releasing it: a failed parse
    // may still hand the document to the heap-stack parser, which installs
    // its own root, and nothing in between collects.
    let text = parse_root_get(text_root).as_string_ptr();
    parse_root_restore(text_root);

    // Keep key intern cache across parses — scan_parse_roots marks cached
    // strings as GC roots so they survive collection. This saves ~10k
    // gc_malloc calls per repeated parse of homogeneous JSON (same keys).
    // Cap at 4096 entries to bound memory for varied-schema workloads.
    super::parse_scalar::clear_oversized_key_cache();

    if !parse_ok {
        if failed_direct_parse_is_deep(depth_exceeded, text, len) {
            return parse_deep_or_throw(text, len);
        }
        let bytes = std::slice::from_raw_parts(crate::string::string_data(text), len);
        throw_syntax_error_bytes(&parse_failure_message(bytes, error_offset));
    }

    result
}

// Shared cold fallback for preflight admission and rejected tape builds.
#[cold]
unsafe fn parse_deep_or_throw(text: *const StringHeader, len: usize) -> JSValue {
    let bytes = std::slice::from_raw_parts(crate::string::string_data(text), len);
    if exceeds_iterative_budget(bytes) {
        throw_range_error(&iterative_budget_message());
    }
    let text_root = parse_root_push(JSValue::string_ptr(text as *mut StringHeader));
    let result = try_parse_deep_iterative(text, len);
    let message = if result.is_none() {
        let moved = parse_root_get(text_root).as_string_ptr();
        let bytes = std::slice::from_raw_parts(crate::string::string_data(moved), len);
        Some(parse_failure_message(
            bytes,
            crate::json_tape::malformed_offset(bytes),
        ))
    } else {
        None
    };
    parse_root_restore(text_root);
    match result {
        Some(value) => value,
        None => throw_syntax_error_bytes(&message.unwrap()),
    }
}

/// The `Result` form of `parse_deep_or_throw`, for `js_json_parse_result`.
unsafe fn parse_deep_or_error(
    text: *const StringHeader,
    len: usize,
) -> Result<JSValue, crate::error::CoreError> {
    let bytes = std::slice::from_raw_parts(crate::string::string_data(text), len);
    if exceeds_iterative_budget(bytes) {
        return Err(range_error(&iterative_budget_message()));
    }
    let text_root = parse_root_push(JSValue::string_ptr(text as *mut StringHeader));
    let result = try_parse_deep_iterative(text, len);
    let message = if result.is_none() {
        let moved = parse_root_get(text_root).as_string_ptr();
        let bytes = std::slice::from_raw_parts(crate::string::string_data(moved), len);
        Some(parse_failure_message(
            bytes,
            crate::json_tape::malformed_offset(bytes),
        ))
    } else {
        None
    };
    parse_root_restore(text_root);
    result.ok_or_else(|| syntax_error_bytes(&message.unwrap()))
}

/// A failed direct parse goes to the heap-stack parser when the descent
/// aborted at its bound, or when the document nests past that bound anyway:
/// malformed deep input keeps reporting through the path it always used, and
/// only failed parses pay the whole-document scan.
unsafe fn failed_direct_parse_is_deep(
    depth_exceeded: bool,
    text: *const StringHeader,
    len: usize,
) -> bool {
    depth_exceeded || {
        let bytes = std::slice::from_raw_parts(crate::string::string_data(text), len);
        requires_iterative_parse(bytes)
    }
}

/// v0.5.210: tape-mode selector. Cached at first JSON.parse so we
/// pay the env-var lookup once per process, not once per parse.
#[derive(Copy, Clone)]
pub(crate) enum TapeMode {
    Auto,
    ForceOn,
    ForceOff,
}

pub(crate) fn tape_mode_from_env() -> TapeMode {
    use std::sync::OnceLock;
    static CACHED: OnceLock<TapeMode> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        match std::env::var("PERRY_JSON_TAPE").as_deref() {
            Ok("0") | Ok("off") | Ok("false") => TapeMode::ForceOff,
            Ok("1") | Ok("on") | Ok("true") => TapeMode::ForceOn,
            _ => TapeMode::Auto,
        }
    })
}

/// Issue #179 Step 2 Phase 1: tape-path entry. Builds a tape from
/// the input bytes, then materializes the full JSValue tree via
/// `json_tape::materialize`. Returns `None` on malformed input so
/// the caller can fall through to the direct parser.
///
/// Wraps the tape path in the same GC-safety contract as the direct
/// parser (pending parse-boundary collection → gc_check_trigger →
/// suppress → parse → unsuppress → bump malloc trigger + cache trim) so
/// it's a drop-in replacement behind the feature flag.
/// Is the thread allocating from a host heap (external-gc)?
#[inline]
fn host_heap_installed() -> bool {
    #[cfg(feature = "external-gc")]
    return crate::gc::host_active();
    #[cfg(not(feature = "external-gc"))]
    false
}

unsafe fn try_parse_via_tape(text_root: usize, len: usize) -> Option<JSValue> {
    // The caller owns the input root. Build the native tape before collecting,
    // as in the original allocation order, but end the input borrow first.
    let text_ptr = parse_root_get(text_root).as_string_ptr();
    crate::json_tape::with_built_tape_depth_raw(
        crate::string::string_data(text_ptr),
        len,
        |tape_entries, max_depth| {
            crate::gc::gc_collect_pending_suppressed_parse();
            super::stringify_flat::service_json_output_sweep_boundary();
            crate::gc::gc_check_trigger();
            let gc_allocation = crate::gc::JsonParseAllocation::begin(len);
            crate::gc::gc_suppress();
            let text_ptr = parse_root_get(text_root).as_string_ptr();
            let bytes = std::slice::from_raw_parts(crate::string::string_data(text_ptr), len);
            // Phase 2: if the top-level value is an array, return a lazy
            // array header instead of materializing the tree. Every other
            // shape (objects, scalars) still materializes eagerly — this
            // commit's scope is top-level arrays only (the shape that
            // dominates `bench_json_roundtrip` and most realistic JSON.parse
            // workloads). Extending to top-level objects in a follow-up is a
            // straightforward mirror of the same construction.
            let deep = max_depth > crate::json::parser::MAX_RECURSIVE_NESTING_DEPTH;
            let result = if deep {
                crate::json_tape::materialize_iterative(tape_entries, bytes)
            } else if !tape_entries.is_empty()
                && tape_entries[0].kind == crate::json_tape::KIND_ARR_START
                // A lazy array is a GC_TYPE_LAZY_ARRAY cell flipped to
                // GC_TYPE_ARRAY in place, with a tape registry keyed by its
                // address. A host heap admits neither the kind nor that
                // re-typing, so under one the array materializes as an
                // ordinary array (the iterative/eager path every other
                // top-level value takes).
                && !host_heap_installed()
            {
                let len = crate::json_tape::count_array_length(tape_entries, 0);
                let hdr =
                    crate::json_tape::alloc_lazy_array_from_scratch(tape_entries, 0, len, text_ptr);
                super::traversal_feedback::note_lazy_array_created();
                Some(JSValue::object_ptr(hdr as *mut u8))
            } else {
                Some(crate::json_tape::materialize_from_idx(
                    tape_entries,
                    bytes,
                    0,
                ))
            };
            let result_root = result.map(parse_root_push);
            crate::gc::gc_unsuppress();
            super::stringify_flat::finish_parse_gc_accounting();
            if deep {
                crate::gc::gc_schedule_parse_boundary_collection_if_pressure();
            }
            gc_allocation.finish();

            super::parse_scalar::clear_oversized_key_cache();
            result_root.map(parse_root_get)
        },
    )
    .flatten()
}

// ─── JSON.parse<T[]>: schema-directed typed parse ─────────────────────────────

/// Issue #179 typed-parse plan, Step 1b. Entry point for
/// `JSON.parse<T[]>(blob)` where T is an object type whose field names
/// are known at codegen time.
///
/// `packed_keys` is null-separated UTF-8 field names in declared order:
/// `b"id\0name\0value\0"`. `field_count` is the number of fields
/// (== number of `\0` separators).
///
/// Runtime behavior is identical to `js_json_parse(text_ptr)` —
/// semantically the same JSON, same JSValue tree, same Node parity.
/// The specialization just skips:
/// - Per-record shape-cache lookup (shape built once per call)
/// - Per-field `PARSE_KEY_CACHE` hash when fields arrive in declared
///   order (the common case for stringify output and most machine-
///   generated JSON)
/// - Per-field transition-cache dance inside `js_object_set_field_by_name`
///   for in-order fields (direct field-index write)
///
/// Out-of-order, extra, or missing fields all fall through to the
/// generic named-setter path — correctness-preserving.
///
/// On input shape mismatch (top-level isn't an array, records aren't
/// objects), also falls through to the generic parser. No user-
/// visible difference from `JSON.parse(blob) as T[]`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_json_parse_typed_array(
    text_ptr: *const StringHeader,
    packed_keys: *const u8,
    packed_keys_len: u32,
    field_count: u32,
) -> JSValue {
    if text_ptr.is_null() {
        // Fall through to generic (which will throw the standard error).
        return js_json_parse(text_ptr);
    }
    let len = (*text_ptr).byte_len as usize;
    if len == 0 {
        return js_json_parse(text_ptr);
    }
    let data_ptr = (text_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data_ptr, len);

    // #179 Step 2 made the tape-based lazy parse the generic default for
    // exactly the payloads this specialization targets (>= 1 KB top-level
    // arrays). The tape both parses faster than the shape-hinted
    // `DirectParser` and produces lazy values whose re-stringify serializes
    // from the tape — measured on the typed-roundtrip benchmark, the shape
    // path was 589ms parse + 580ms stringify against the tape's 144 + 72.
    // This entry's own contract ("no user-visible difference from
    // `JSON.parse(blob) as T[]`") licenses full delegation; the shape hint
    // keeps earning its keep only in the window the tape declines (sub-1 KB,
    // > 16 MB, or a non-array root).
    if tape_route_eligible(len, bytes) {
        return js_json_parse(text_ptr);
    }

    // Same pre-parse cleanup + GC suppression as `js_json_parse` —
    // root before the collection point and re-derive the source bytes after it.
    let text_root = parse_root_push(JSValue::string_ptr(text_ptr as *mut StringHeader));
    crate::gc::gc_collect_pending_suppressed_parse();
    super::stringify_flat::service_json_output_sweep_boundary();
    crate::gc::gc_check_trigger();
    let gc_allocation = crate::gc::JsonParseAllocation::begin(len);
    crate::gc::gc_suppress();

    // Cached parse keys are movable. Capture the hint only AFTER the entry
    // collection, inside the construction window: the cache scanner repairs
    // its owning slots, but cannot repair copies in a Rust-local hint.
    let shape = match build_shape_hint(packed_keys, packed_keys_len, field_count) {
        Some(s) => s,
        None => {
            let text = parse_root_get(text_root).as_string_ptr();
            crate::gc::gc_unsuppress();
            gc_allocation.finish();
            parse_root_restore(text_root);
            return js_json_parse(text);
        }
    };

    let bytes = {
        let moved = crate::json::parse_root_get(text_root);
        let hdr = moved.as_string_ptr();
        // Canonical payload accessor, not an open-coded header offset.
        std::slice::from_raw_parts(crate::string::string_data(hdr), len)
    };

    let mut parser = DirectParser::with_shape(bytes, shape);
    let result = parser.parse_array_typed();
    let parse_ok = parser.finish();
    let error_offset = if parse_ok { 0 } else { parser.error_offset() };
    let depth_exceeded = parser.depth_exceeded();
    parse_root_push(result);

    crate::gc::gc_unsuppress();
    super::stringify_flat::finish_parse_gc_accounting();
    gc_allocation.finish();
    // Re-derive the source from its root before releasing it: a failed parse
    // may still hand the document to the heap-stack parser, which installs
    // its own root, and nothing in between collects.
    let text = parse_root_get(text_root).as_string_ptr();
    parse_root_restore(text_root);

    super::parse_scalar::clear_oversized_key_cache();

    if !parse_ok {
        if failed_direct_parse_is_deep(depth_exceeded, text, len) {
            return parse_deep_or_throw(text, len);
        }
        let bytes = std::slice::from_raw_parts(crate::string::string_data(text), len);
        throw_syntax_error_bytes(&parse_failure_message(bytes, error_offset));
    }

    result
}

/// Build the one-per-call shape hint: intern key strings into
/// `PARSE_KEY_CACHE` and build a shared
/// `keys_array` via the existing `js_build_class_keys_array` path so
/// `scan_shape_cache_roots` keeps it marked. Returns `None` if
/// `packed_keys` is malformed (no separators, unexpected count).
pub(crate) unsafe fn build_shape_hint(
    packed_keys: *const u8,
    packed_keys_len: u32,
    field_count: u32,
) -> Option<ObjectShapeHint> {
    if packed_keys.is_null() || field_count == 0 {
        return None;
    }
    let packed = std::slice::from_raw_parts(packed_keys, packed_keys_len as usize);
    // Same parsing as `js_build_class_keys_array`: split on `\0`,
    // drop empties.
    let keys: Vec<&[u8]> = crate::object::packed_key_names(packed);
    if keys.len() != field_count as usize {
        return None;
    }
    // Intern each key via PARSE_KEY_CACHE so the pointers are shared
    // with the generic-parse path — critical for the transition cache
    // to treat them as identical during slow-path field sets.
    let mut expected_keys: Vec<*const StringHeader> = Vec::with_capacity(keys.len());
    for key_bytes in &keys {
        expected_keys.push(cached_parse_key_ptr(key_bytes));
    }

    // Build the keys_array via the existing class-shape path. We
    // derive a class_id by hashing packed_keys so repeated typed-parse
    // calls with the same shape reuse the same keys_array (cache hit).
    let class_id = shape_hash(packed) as u32;
    let keys_array = crate::object::js_build_class_keys_array(
        class_id,
        field_count,
        packed_keys,
        packed_keys_len,
        0,
    );

    Some(ObjectShapeHint {
        expected_keys,
        keys_array,
        field_count,
    })
}

#[inline]
pub(crate) fn shape_hash(bytes: &[u8]) -> u64 {
    // FNV-1a, matching the style Perry uses elsewhere for shape
    // identity. A collision just means two distinct shapes share a
    // class_id in the shape cache — the cache is content-compared on
    // miss so no correctness issue, just a modest re-build cost.
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    // Nonzero class_id (0 is reserved for plain objects).
    h | 0x8000_0000_0000_0000
}

#[cfg(test)]
#[path = "parse_tape_depth_tests.rs"]
mod tape_depth_tests;

/// NaN-boxed facade for promise rejection and callback consumers.
///
/// # Safety
/// `text` must be null or live.
pub unsafe fn js_json_parse_result(text: *const StringHeader) -> Result<JSValue, f64> {
    js_json_parse_core_result(text).map_err(|error| error.value())
}
