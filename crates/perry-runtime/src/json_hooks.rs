//! JSON-owned arms of generic array, GC and IPC paths.
use crate::feature_hooks::Hook;
use crate::json_tape::LazyArrayHeader;
use crate::{JSValue, StringHeader};

static FORCE: Hook<unsafe fn(*mut LazyArrayHeader) -> *mut crate::array::ArrayHeader> =
    Hook::empty();
static COLD_GET: Hook<unsafe fn(*mut LazyArrayHeader, u32) -> JSValue> = Hook::empty();

pub(crate) unsafe fn force_materialize_lazy(
    array: *mut LazyArrayHeader,
) -> *mut crate::array::ArrayHeader {
    FORCE
        .get()
        .map_or_else(std::ptr::null_mut, |materialize| materialize(array))
}
pub(crate) unsafe fn lazy_get_rooted(array: *mut LazyArrayHeader, index: u32) -> JSValue {
    COLD_GET
        .get()
        .map_or_else(JSValue::undefined, |get| get(array, index))
}
// Only the JSON parser creates lazy arrays. An uninstalled program cannot
// enter these arms; their empty behavior keeps generic array dispatch inert.
static LAZY_GET: Hook<unsafe fn(*mut LazyArrayHeader, u32) -> JSValue> = Hook::empty();
type LazySetFn = unsafe fn(*mut LazyArrayHeader, f64, f64, i32) -> f64;
static LAZY_SET: Hook<LazySetFn> = Hook::empty();

pub(crate) unsafe fn lazy_get(array: *mut LazyArrayHeader, index: u32) -> JSValue {
    LAZY_GET
        .get()
        .map_or_else(JSValue::undefined, |get| get(array, index))
}
pub(crate) unsafe fn set_lazy_index(
    array: *mut LazyArrayHeader,
    index: f64,
    value: f64,
    strict: i32,
) -> f64 {
    LAZY_SET
        .get()
        .map_or(value, |set| set(array, index, value, strict))
}
type ParseResultFn = unsafe fn(*const StringHeader) -> Result<JSValue, crate::error::CoreError>;
static PARSE_RESULT: Hook<ParseResultFn> = Hook::empty();
static PARSE: Hook<unsafe extern "C" fn(*const StringHeader) -> JSValue> = Hook::empty();
static SCAN_PARSE: Hook<fn(&mut crate::gc::RuntimeRootVisitor<'_>)> = Hook::empty();
static NOTE_CARRIERS: Hook<fn()> = Hook::empty();
static AFTER_COLD_READ: Hook<unsafe fn(*mut LazyArrayHeader, bool, bool)> = Hook::empty();

pub(crate) unsafe fn parse_result(text: *const StringHeader) -> Result<JSValue, f64> {
    parse_core_result(text).map_or_else(
        || Err(f64::from_bits(crate::value::TAG_UNDEFINED)),
        |result| result.map_err(|error| error.value()),
    )
}

pub(crate) unsafe fn parse_core_result(
    text: *const StringHeader,
) -> Option<Result<JSValue, crate::error::CoreError>> {
    PARSE_RESULT.get().map(|parse| parse(text))
}
pub(crate) unsafe fn parse(text: *const StringHeader) -> JSValue {
    PARSE
        .get()
        .map_or_else(JSValue::undefined, |parse| parse(text))
}
pub(crate) fn scan_parser_roots(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    let scan = SCAN_PARSE.peek();
    // Scanner fixtures control their root registry. Hook::get's test fallback
    // would install unrelated scanners in the middle of that collection.
    #[cfg(test)]
    let scan = scan.or(Some(crate::json::scan_parser_roots_mut));
    if let Some(scan) = scan {
        scan(visitor);
    }
}
pub(crate) fn note_carriers() {
    if let Some(note) = NOTE_CARRIERS.get() {
        note();
    }
}
pub(crate) unsafe fn after_cold_read(array: *mut LazyArrayHeader, flip: bool, completed: bool) {
    if let Some(note) = AFTER_COLD_READ.get() {
        note(array, flip, completed);
    }
}
pub(crate) fn install() {
    LAZY_GET.set(crate::json_tape::lazy_get);
    LAZY_SET.set(crate::json_tape::set_lazy_index);
    FORCE.set(crate::json_tape::force_materialize_lazy_impl);
    COLD_GET.set(crate::json_tape::lazy_get_rooted_impl);
    PARSE.set(crate::json::js_json_parse);
    PARSE_RESULT.set(crate::json::js_json_parse_core_result);
    SCAN_PARSE.set(crate::json::scan_parser_roots_mut);
    NOTE_CARRIERS.set(crate::json::note_parse_shape_cache_carriers);
    AFTER_COLD_READ.set(crate::json::traversal_feedback::after_cold_read);
}
static REGISTER_ROOTS: Hook<fn()> = Hook::empty();
pub(crate) fn register_installed_roots() {
    if let Some(register) = REGISTER_ROOTS.peek() {
        register();
    }
}
/// The caches these scanners cover exist once per thread, so the slot is for
/// `gc_init` of every later thread and the call for this one.
pub(crate) fn install_roots() {
    REGISTER_ROOTS.set(register_roots);
    register_roots();
}
fn register_roots() {
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "json_parse_mutable_root_scanner",
        crate::gc::json_parse_mutable_root_scanner,
    );
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "crate::json::raw_json::scan_raw_json_key_root_mut",
        crate::json::raw_json::scan_raw_json_key_root_mut,
    );
}
