//! REALMDROP fixture: nothing of a dead document realm stays reachable.
//!
//! A host that runs one document after another on the same heap (a native
//! app's in-process reload) ends each document's realm at the image restore.
//! Every runtime source that kept the first document's objects alive is
//! filled while realm `k` is entered; then the realm ends (image ranges
//! restored, the registries forget the image's records, `perry_image_restart_v1`)
//! and the next realm runs the same code. The fixture traces the heap the way
//! the host does (root walk, object edges, post-trace liveness) and asserts
//! that no payload stamped with a dead realm is reached.
//!
//! The test host stamps exactly the kinds a browser host stamps, so a birth
//! the runtime marks realm-less (`HOST_BIRTH_NO_REALM`) has no realm.
use crate::value::{POINTER_MASK, TAG_NULL, TAG_UNDEFINED};
use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::c_void;

use crate::object::host_objects::HostObjectResult;

crate::perry_thread_local! {
    /// Per test realm: (%Object.prototype%, %Function.prototype%, %Array.prototype%,
    /// %RegExp.prototype%).
    static REALMS: RefCell<Vec<(u64, u64, u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// The document image's writable data: the template site word, the regex
/// literal site word and one module-global slot. The host resets the range
/// at every restore.
const IMAGE_WORDS: usize = 4;
static mut REALM_IMAGE: [u64; IMAGE_WORDS] = [0; IMAGE_WORDS];
const TEMPLATE_WORD: usize = 0;
const REGEX_WORD: usize = 1;
const MODULE_GLOBAL: usize = 2;
/// The image's class ids (`perry_class_registry_forget_range_v1`).
const CLASS_BEGIN: u32 = 0x0B7E_D000;
const CLASS_END: u32 = 0x0B7E_E000;

fn image_range() -> (usize, usize) {
    let begin = std::ptr::addr_of_mut!(REALM_IMAGE) as usize;
    (begin, begin + IMAGE_WORDS * 8)
}
fn image_word(index: usize) -> *mut u64 {
    unsafe { (std::ptr::addr_of_mut!(REALM_IMAGE) as *mut u64).add(index) }
}

unsafe extern "C" {
    fn perry_gc_host_trace_begin_v3(epoch: u64) -> u32;
    fn perry_gc_host_post_trace_v3(
        epoch: u64,
        context: *mut c_void,
        query: Option<unsafe extern "C" fn(*mut c_void, usize) -> u32>,
    ) -> u32;
    fn perry_gc_visit_roots(ctx: *mut c_void, visit: unsafe extern "C" fn(*mut c_void, usize));
    fn perry_gc_visit_object_edges(
        payload: *mut u8,
        ctx: *mut c_void,
        visit: unsafe extern "C" fn(*mut c_void, usize),
    );
    fn perry_gc_root_walk_attribution_v1(enable: u32) -> u32;
    fn perry_gc_root_walk_sources_v1(out: *mut RootSource, capacity: usize) -> usize;
    fn perry_gc_global_root_slot_count_v1() -> usize;
    fn perry_module_registry_forget_guarded_inits_v1(begin: usize, end: usize) -> usize;
    fn perry_class_registry_forget_range_v1(begin: u32, end: u32) -> usize;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RootSource {
    name: *const u8,
    name_len: usize,
    edges: u64,
    distinct: u64,
}

unsafe extern "C" fn push_edge(ctx: *mut c_void, addr: usize) {
    (*ctx.cast::<Vec<usize>>()).push(addr);
}

unsafe extern "C" fn liveness(ctx: *mut c_void, addr: usize) -> u32 {
    let reached = &*ctx.cast::<HashSet<usize>>();
    if reached.contains(&addr) {
        1
    } else if crate::gc::test_host_owns(addr) {
        2
    } else {
        0
    }
}

extern "C" fn provider(payload: u64, kind: u32) -> HostObjectResult {
    let realm = crate::gc::test_creation_realm(payload as usize) as usize;
    let bits = REALMS.with(|realms| {
        let realms = realms.borrow();
        match (realm.checked_sub(1).and_then(|i| realms.get(i)), kind) {
            (Some(r), 0) => r.0,
            (Some(r), 1) => r.1,
            (Some(r), 2) => r.2,
            (Some(r), 28) => r.3,
            _ => TAG_UNDEFINED,
        }
    });
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits,
    }
}

fn boxed(raw: *mut crate::ObjectHeader) -> u64 {
    crate::value::js_nanbox_pointer(raw as i64).to_bits()
}
fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

/// One host trace: the root walk per source, the transitive closure over the
/// host's payloads (each payload counted for the first source that reaches
/// it), then the host's post-trace with exact liveness. Unreached payloads
/// are reclaimed from the test host.
struct Census {
    reached: HashSet<usize>,
    /// (source, payloads of a dead realm first reached through it)
    dead_by_source: Vec<(String, usize)>,
    /// Dead-realm payloads reached, by realm.
    dead_reached: Vec<(u32, usize)>,
}

fn census(epoch: &mut u64, live_realm: u32) -> Census {
    *epoch += 1;
    assert_eq!(
        unsafe { perry_gc_host_trace_begin_v3(*epoch) },
        1,
        "trace begin"
    );
    let previous = unsafe { perry_gc_root_walk_attribution_v1(1) };
    let mut roots: Vec<usize> = Vec::new();
    unsafe { perry_gc_visit_roots((&mut roots as *mut Vec<usize>).cast(), push_edge) };
    unsafe { perry_gc_root_walk_attribution_v1(previous) };
    let count = unsafe { perry_gc_root_walk_sources_v1(std::ptr::null_mut(), 0) };
    let mut sources = vec![
        RootSource {
            name: std::ptr::null(),
            name_len: 0,
            edges: 0,
            distinct: 0,
        };
        count
    ];
    unsafe { perry_gc_root_walk_sources_v1(sources.as_mut_ptr(), count) };
    assert_eq!(
        sources.iter().map(|s| s.edges as usize).sum::<usize>(),
        roots.len(),
        "attribution covers the walk"
    );
    let is_dead = |addr: usize| {
        let realm = crate::gc::test_creation_realm(addr);
        realm != 0 && realm != live_realm
    };
    let mut reached = HashSet::new();
    let mut dead_by_source = Vec::new();
    let mut dead_reached: std::collections::BTreeMap<u32, usize> = Default::default();
    let mut at = 0usize;
    for source in &sources {
        let name = unsafe {
            String::from_utf8_lossy(std::slice::from_raw_parts(source.name, source.name_len))
                .into_owned()
        };
        let mut stack: Vec<usize> = roots[at..at + source.edges as usize].to_vec();
        at += source.edges as usize;
        let mut dead = 0usize;
        while let Some(addr) = stack.pop() {
            if !crate::gc::test_host_owns(addr) || !reached.insert(addr) {
                continue;
            }
            if is_dead(addr) {
                dead += 1;
                *dead_reached
                    .entry(crate::gc::test_creation_realm(addr))
                    .or_default() += 1;
            }
            unsafe {
                perry_gc_visit_object_edges(
                    addr as *mut u8,
                    (&mut stack as *mut Vec<usize>).cast(),
                    push_edge,
                )
            };
        }
        if dead != 0 {
            dead_by_source.push((name, dead));
        }
    }
    assert_eq!(
        unsafe {
            perry_gc_host_post_trace_v3(
                *epoch,
                (&mut reached as *mut HashSet<usize>).cast(),
                Some(liveness),
            )
        },
        1,
        "post trace"
    );
    Census {
        reached,
        dead_by_source,
        dead_reached: dead_reached.into_iter().collect(),
    }
}

/// Reclaim every host payload the last census did not reach.
fn reclaim_unreached(census: &Census) {
    let dead: Vec<usize> = crate::gc::test_host_payloads()
        .into_iter()
        .filter(|a| !census.reached.contains(a))
        .collect();
    crate::gc::forget_test_payloads(&dead);
}

/// Build test realm `index` (1-based) as a host does, then publish it.
/// Returns the publish result.
fn build_and_publish_realm(index: u32) -> u32 {
    use crate::object::builtin_proto::{BuiltinProto, FAMILIES};
    crate::gc::enter_test_realm(index);
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = |parent: u64| {
        let raw = crate::object::js_object_alloc(0, 0);
        crate::object::prototype_chain::object_set_static_prototype(raw as usize, parent);
        boxed(raw)
    };
    let object_proto = scope.root_nanbox_u64(object(TAG_NULL));
    let function_proto = scope.root_nanbox_u64(object(object_proto.get_nanbox_u64()));
    let array_raw = crate::array::js_array_alloc(0);
    crate::object::prototype_chain::object_set_static_prototype(
        array_raw as usize,
        object_proto.get_nanbox_u64(),
    );
    let array_proto =
        scope.root_nanbox_u64(crate::value::js_nanbox_pointer(array_raw as i64).to_bits());
    let regexp_proto = scope.root_nanbox_u64(object(object_proto.get_nanbox_u64()));
    let result =
        crate::object::global_this::host_core_intrinsics::perry_host_core_constructor_new_v1(
            0,
            object_proto.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
            array_proto.get_nanbox_u64(),
        );
    assert_eq!(result.status, 0, "realm {index} %Object%");
    REALMS.with(|realms| {
        realms.borrow_mut().push((
            object_proto.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
            array_proto.get_nanbox_u64(),
            regexp_proto.get_nanbox_u64(),
        ))
    });
    let mut words = [0u64; FAMILIES];
    words[BuiltinProto::Object as usize] = object_proto.get_nanbox_u64();
    words[BuiltinProto::Array as usize] = array_proto.get_nanbox_u64();
    unsafe {
        crate::object::builtin_proto_host::perry_host_realm_publish_pristine_v1(
            words.as_ptr(),
            FAMILIES as u32,
        )
    }
}

extern "C" fn class_method(_this: f64) -> f64 {
    1.0
}

/// The document's code: fills every runtime source of the design table while
/// realm `realm` is entered. Returns the canonical key lists its objects use.
fn run_document(realm: u32, failures: &mut Vec<String>) -> Vec<usize> {
    crate::gc::enter_test_realm(realm);
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut key_lists = Vec::new();
    let mut note_keys = |value: u64| {
        let addr = (value & POINTER_MASK) as usize;
        let keys = unsafe { crate::object::object_keys(addr as *const crate::ObjectHeader) }.arr();
        if !keys.is_null() {
            key_lists.push(keys as usize);
        }
    };
    // A class of the image (shape table + class registry) and an object literal.
    let cid = CLASS_BEGIN + 1;
    unsafe {
        crate::object::js_register_class_name(cid, b"DocClass".as_ptr(), 8);
        crate::object::class_registry::js_register_class_method_with_entry(
            cid as i64,
            b"m".as_ptr(),
            1,
            class_method as *const () as usize as i64,
            0,
            0,
            0,
            0,
        );
    }
    let _ = crate::object::class_registry::class_decl_prototype_value(cid);
    let literal = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc_with_shape(
        0x0B7E_D101,
        2,
        b"a\0b\0".as_ptr(),
        4,
    )));
    note_keys(literal.get_nanbox_u64());
    let plain = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc(0, 0)));
    crate::object::js_object_set_field_by_name(
        (plain.get_nanbox_u64() & POINTER_MASK) as *mut crate::ObjectHeader,
        key("docKey"),
        1.0,
    );
    crate::object::js_object_set_field_by_name(
        (plain.get_nanbox_u64() & POINTER_MASK) as *mut crate::ObjectHeader,
        key("docOther"),
        2.0,
    );
    note_keys(plain.get_nanbox_u64());
    // JSON.parse (parse shape cache, parse key cache) and JSON.stringify
    // (stringify shape cache, cached %Object.prototype%).
    let text = r#"[{"a":1,"b":2},{"a":3,"b":4}]"#;
    let parsed = unsafe {
        crate::json::js_json_parse(crate::string::js_string_from_bytes(
            text.as_ptr(),
            text.len() as u32,
        ))
    }
    .bits();
    let parsed = scope.root_nanbox_u64(parsed);
    let first = crate::array::js_array_get_f64(
        (parsed.get_nanbox_u64() & POINTER_MASK) as *const crate::array::ArrayHeader,
        0,
    );
    note_keys(first.to_bits());
    let _ = unsafe { crate::json::js_json_stringify(f64::from_bits(plain.get_nanbox_u64()), 0) };
    // A tagged template through its site word, a regex literal through its
    // site word.
    let cooked = scope.root_raw_mut_ptr(crate::array::js_array_alloc(1));
    let raw = scope.root_raw_mut_ptr(crate::array::js_array_alloc(1));
    let template = api::template(
        cooked.get_raw_mut_ptr::<crate::array::ArrayHeader>(),
        raw.get_raw_mut_ptr::<crate::array::ArrayHeader>(),
    );
    if crate::gc::test_creation_realm(template as usize) != realm {
        failures.push(format!(
            "realm {realm}: template object is not this realm's"
        ));
    }
    let pattern = key("doc+");
    let flags = key("g");
    let _ = crate::regex::test_regexp_literal(pattern, flags, image_word(REGEX_WORD) as i64);
    // A native module export (namespace + bound method), module top `this`.
    let ns = crate::object::native_module::native_namespace_or_create("path", 0.0);
    let ns = scope.root_nanbox_u64(ns.to_bits());
    let _ = crate::object::native_module::js_native_module_bind_method(
        f64::from_bits(ns.get_nanbox_u64()),
        b"join".as_ptr(),
        4,
    );
    let _ = crate::object::js_module_top_this();
    // A module global of the image, registered by every image init (twice:
    // a re-run init).
    unsafe {
        image_word(MODULE_GLOBAL).write(boxed(crate::object::js_object_alloc(0, 0)));
    }
    crate::gc::js_gc_register_global_root(image_word(MODULE_GLOBAL) as i64);
    crate::gc::js_gc_register_global_root(image_word(MODULE_GLOBAL) as i64);
    reloadleak_cases(&scope);
    key_lists
}

extern "C" fn reloadleak_fn(
    _closure: *const crate::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    0.0
}

/// RELOADLEAK1: document operations toggled by RELOADLEAK_CASES (comma list).
fn reloadleak_cases(scope: &crate::gc::RuntimeHandleScope) {
    let cases = std::env::var("RELOADLEAK_CASES").unwrap_or_else(|_| "bulk".to_string());
    if std::env::var("RELOADLEAK_SABOTAGE").is_ok_and(|v| v == "1") {
        crate::object::shapes::reloadleak_skip_facts_row_delete();
    }
    let on = |c: &str| cases.split(',').any(|x| x == c || x == "all");
    let obj = |v: f64| (v.to_bits() & POINTER_MASK) as *mut crate::ObjectHeader;
    let num = |n: f64| n;
    let undef = f64::from_bits(TAG_UNDEFINED);
    let skey = |s: &str| f64::from_bits(crate::value::JSValue::string_ptr(key(s) as *mut _).bits());
    if on("sym") {
        let sym = unsafe { crate::symbol::js_symbol_new(skey("docSym")) };
        let o = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc(0, 0)));
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(o.get_nanbox_u64())),
            key("before"),
            1.0,
        );
        let _ = crate::value::js_dyn_index_set(f64::from_bits(o.get_nanbox_u64()), sym, num(2.0));
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(o.get_nanbox_u64())),
            key("after"),
            3.0,
        );
    }
    if on("heapkey") {
        let k = crate::string::js_string_concat(key("heap"), key("Key"));
        let kv = f64::from_bits(crate::value::JSValue::string_ptr(k).bits());
        let o = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc(0, 0)));
        let _ = crate::value::js_dyn_index_set(f64::from_bits(o.get_nanbox_u64()), kv, num(1.0));
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(o.get_nanbox_u64())),
            key("tail"),
            3.0,
        );
    }
    if on("nullproto") {
        let o = crate::object::js_object_create(f64::from_bits(crate::value::TAG_NULL));
        let o = scope.root_nanbox_u64(o.to_bits());
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(o.get_nanbox_u64())),
            key("n1"),
            1.0,
        );
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(o.get_nanbox_u64())),
            key("n2"),
            2.0,
        );
    }
    if on("docproto") {
        let p = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc(0, 0)));
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(p.get_nanbox_u64())),
            key("pk"),
            1.0,
        );
        let o = crate::object::js_object_create(f64::from_bits(p.get_nanbox_u64()));
        let o = scope.root_nanbox_u64(o.to_bits());
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(o.get_nanbox_u64())),
            key("d1"),
            1.0,
        );
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(o.get_nanbox_u64())),
            key("d2"),
            2.0,
        );
    }
    if on("fnprop") || on("fnsym") {
        let c = crate::closure::js_closure_alloc(crate::fn_info!(reloadleak_fn, 0), 0);
        let cv = scope.root_nanbox_u64(crate::value::JSValue::pointer(c as *mut u8).bits());
        let _ = crate::value::js_dyn_index_set(
            f64::from_bits(cv.get_nanbox_u64()),
            skey("fp"),
            num(1.0),
        );
        if on("fnsym") {
            let sym = unsafe { crate::symbol::js_symbol_new(skey("fnSym")) };
            let _ =
                crate::value::js_dyn_index_set(f64::from_bits(cv.get_nanbox_u64()), sym, num(2.0));
        }
    }
    if on("bulk") {
        // RELOADLEAK2: a page-sized document mints many records: objects on
        // a per-document prototype and plain objects with per-document keys.
        let n: usize = std::env::var("RELOADLEAK_BULK")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(200);
        let p = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc(0, 0)));
        crate::object::js_object_set_field_by_name(
            obj(f64::from_bits(p.get_nanbox_u64())),
            key("pk"),
            1.0,
        );
        for i in 0..n {
            let o = crate::object::js_object_create(f64::from_bits(p.get_nanbox_u64()));
            let o = scope.root_nanbox_u64(o.to_bits());
            crate::object::js_object_set_field_by_name(
                obj(f64::from_bits(o.get_nanbox_u64())),
                key(&format!("b{}", i % 17)),
                1.0,
            );
            crate::object::js_object_set_field_by_name(
                obj(f64::from_bits(o.get_nanbox_u64())),
                key(&format!("c{i}")),
                2.0,
            );
            let q = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc(0, 0)));
            crate::object::js_object_set_field_by_name(
                obj(f64::from_bits(q.get_nanbox_u64())),
                key(&format!("d{i}")),
                1.0,
            );
            let k = crate::string::js_string_concat(key("e"), key(&format!("{i}")));
            let kv = f64::from_bits(crate::value::JSValue::string_ptr(k).bits());
            let _ =
                crate::value::js_dyn_index_set(f64::from_bits(q.get_nanbox_u64()), kv, num(2.0));
        }
    }
    let _ = undef;
}

/// RELOADLEAK1: one line per document end.
fn reloadleak_line(
    realm: u32,
    prev: &mut Vec<(u32, u8, u64, u64, u64, u32, bool)>,
    reached: &HashSet<usize>,
) {
    let mut by_type: std::collections::BTreeMap<u8, (usize, usize)> = Default::default();
    for &a in reached {
        let h = unsafe { &*crate::gc::header_from_trusted_user_ptr(a as *const u8) };
        let e = by_type.entry(h.obj_type).or_default();
        e.0 += 1;
        e.1 += h.size as usize;
    }
    eprintln!(
        "RELOADLEAK-TYPES doc={realm} {}",
        by_type
            .iter()
            .map(|(t, (n, b))| format!("t{t}={n}/{b}B"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let recs = crate::object::shapes::reloadleak_records();
    let (canon, backings) = crate::object::canonical_keys::reloadleak_canon_counts();
    let mut b = [0usize; 8];
    for r in &recs {
        if r.6 {
            b[0] += 1;
            continue;
        }
        if r.3 != 0 {
            b[1] += 1;
        }
        for (i, (f, _)) in crate::object::shapes::RELOADLEAK_FLAGS.iter().enumerate() {
            if r.1 & f != 0 {
                b[2 + i] += 1;
            }
        }
        if r.2 >> 62 == 1 {
            b[6] += 1;
        }
        if r.2 == u64::MAX {
            b[7] += 1;
        }
    }
    eprintln!(
        "RELOADLEAK doc={realm} records={} static={} protoword={} ext={} cache={} old={} seen={} classid={} nullproto={} canon_published={canon} backings={backings} rss_kb={}",
        recs.len(),
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        rss_kb()
    );
    if !prev.is_empty() {
        let before: HashSet<u32> = prev.iter().map(|r| r.0).collect();
        for r in recs.iter().filter(|r| !before.contains(&r.0)) {
            eprintln!(
                "RELOADLEAK-NEW doc={realm} id={:#x} flags={:#04x} proto_id={:#x} proto_cell={:#x} keys={:#x} n={} static={} keys_realm={}",
                r.0,
                r.1,
                r.2,
                r.3,
                r.4,
                r.5,
                r.6,
                crate::gc::test_creation_realm(r.4 as usize)
            );
        }
    }
    let a = crate::object::shapes::reloadleak_facts_audit();
    eprintln!(
        "RELOADLEAK-FACTS doc={realm} by_facts={} occupied={} facts_ids={} facts_dead={} facts_mismatch={} ids_minted={} records={} misses={}",
        a[0],
        a[5],
        a[1],
        a[2],
        a[3],
        a[4],
        recs.len(),
        crate::object::shapes::RELOADLEAK_FACTS_MISSES.load(std::sync::atomic::Ordering::Relaxed)
    );
    *prev = recs;
}

/// The host's document end (Feather `RestoreNativeImageState`), then
/// the restart entry.
fn end_document() {
    let (begin, end) = image_range();
    unsafe { std::ptr::write_bytes(begin as *mut u8, 0, end - begin) };
    unsafe {
        perry_module_registry_forget_guarded_inits_v1(begin, end);
        perry_class_registry_forget_range_v1(CLASS_BEGIN, CLASS_END);
    }
    crate::closure::perry_closure_forget_singletons_v1();
    api::restart();
}

/// The entries that change in this build.
mod api {
    use super::*;
    pub(super) fn template(
        cooked: *mut crate::array::ArrayHeader,
        raw: *mut crate::array::ArrayHeader,
    ) -> *mut crate::array::ArrayHeader {
        crate::array::js_tagged_template_get_or_init(image_word(TEMPLATE_WORD), cooked, raw)
    }
    pub(super) fn restart() {
        crate::image_restart::perry_image_restart_v1();
    }
    pub(super) fn template_word() -> u64 {
        unsafe { image_word(TEMPLATE_WORD).read() }
    }
}

fn rss_kb() -> usize {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<usize>().ok())
        .map_or(0, |pages| pages * 4)
}

fn shape_rows() -> String {
    crate::object::shapes::shape_table_census()
        .into_iter()
        .filter(|(name, _, _)| {
            matches!(
                *name,
                "shapes.descriptors"
                    | "shapes.region_pages(in descriptors)"
                    | "shapes.owned_families"
                    | "shapes.ids_minted(process)"
            )
        })
        .map(|(name, count, bytes)| format!("{name}={count}/{bytes}B"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every shape record and the Region pages that hold them: a dead
/// document's records retire (its prototype-bound records with their
/// prototypes, its private lineages once no entry outlives their carrier), so
/// neither count grows with documents.
fn shape_counts() -> (usize, usize) {
    let rows = crate::object::shapes::shape_table_census();
    let count = |row: &str| {
        rows.iter()
            .find(|(name, _, _)| *name == row)
            .map_or(0, |&(_, count, _)| count)
    };
    (
        count("shapes.descriptors"),
        count("shapes.region_pages(in descriptors)"),
    )
}

fn run_child(name: &str) -> bool {
    const CHILD: &str = "PERRY_REALMDROP_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--test-threads=1", "--nocapture"])
        .env(CHILD, "1")
        .status()
        .unwrap();
    assert!(status.success(), "child test failed");
    true
}

fn cycles() -> u32 {
    std::env::var("RELOADLEAK_DOCS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10)
}

#[test]
fn a_dead_document_realm_is_unreachable() {
    if run_child(
        "object::builtin_proto_host::host_realm_drop_tests::a_dead_document_realm_is_unreachable",
    ) {
        return;
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            crate::gc::install_test_host();
            assert!(crate::object::global_this::host_core_intrinsics::perry_host_default_prototype_install_v1(provider));
            let _ = crate::object::ensure_object_intrinsics();
            let mut failures: Vec<String> = Vec::new();
            let mut epoch = 0u64;
            let roots_before = unsafe { perry_gc_global_root_slot_count_v1() };
            let mut previous_template = 0u64;
            let mut held_at_5 = (0usize, 0usize);
            let mut reloadleak_prev: Vec<(u32, u8, u64, u64, u64, u32, bool)> = Vec::new();
            for realm in 1..=cycles() {
                let published = build_and_publish_realm(realm);
                if published != 1 {
                    failures.push(format!("realm {realm}: publish returned {published} (R2: a sole realm publishes)"));
                }
                if !crate::object::builtin_proto_host::host_realm_cells_bound() {
                    failures.push(format!("realm {realm}: thread realm cells not bound after publish"));
                }
                let key_lists = run_document(realm, &mut failures);
                for list in key_lists {
                    let stamped = crate::gc::test_creation_realm(list);
                    if stamped != 0 {
                        failures.push(format!("realm {realm}: canonical key list {list:#x} stamped realm {stamped}"));
                    }
                }
                let word = api::template_word();
                if realm > 1 && word != 0 && word == previous_template {
                    failures.push(format!("realm {realm}: template site word holds realm {}'s object", realm - 1));
                }
                previous_template = word;
                // The trace while this realm runs: nothing of an earlier realm.
                let running = census(&mut epoch, realm);
                for (dead, count) in &running.dead_reached {
                    failures.push(format!("realm {realm} live: {count} payloads of dead realm {dead} reached"));
                }
                if realm == 2 || !running.dead_by_source.is_empty() {
                    for (source, count) in &running.dead_by_source {
                        eprintln!("REALMDROP-SOURCE realm={realm} source={source} dead_payloads={count}");
                    }
                    if running.dead_by_source.is_empty() {
                        eprintln!("REALMDROP-SOURCE realm={realm} none");
                    }
                }
                reclaim_unreached(&running);
                // The host's restore: restart first, then its collection
                // (Feather: perry_image_restart_v1, then RuntimeHeap::Collect).
                end_document();
                if !crate::gc::restart_purge_owed() {
                    failures.push(format!("realm {realm} ended: restart armed no allocator purge (R6)"));
                }
                let after = census(&mut epoch, 0);
                if crate::gc::restart_purge_owed() {
                    failures.push(format!("realm {realm} ended: the host post-trace left the restart purge armed (R6)"));
                }
                for (dead, count) in &after.dead_reached {
                    failures.push(format!("realm {realm} ended: {count} payloads of realm {dead} reached after restart + collect"));
                }
                for (source, count) in &after.dead_by_source {
                    eprintln!("REALMDROP-AFTER realm={realm} source={source} dead_payloads={count}");
                }
                reclaim_unreached(&after);
                reloadleak_line(realm, &mut reloadleak_prev, &after.reached);
                if crate::object::builtin_proto_host::host_realm_cells_bound() {
                    failures.push(format!("realm {realm} ended: thread realm cells still bound after restart (R2)"));
                }
                let roots_after = unsafe { perry_gc_global_root_slot_count_v1() };
                if roots_after != roots_before {
                    failures.push(format!("realm {realm} ended: {roots_after} global roots, {roots_before} before the first document (R5)"));
                }
                // O1: a dead realm's shape records retire with its prototypes,
                // and their Region pages go back to the reservation.
                // No shape record and no Region page grows with documents.
                let held = shape_counts();
                if realm == 5 {
                    held_at_5 = held;
                }
                // F1 (RELOADLEAK2): the exact-facts index holds entries of
                // live records only, so it is bounded by them: every counted
                // bucket is an occupied row, and every id in it names a
                // present record indexed under that bucket.
                let facts = crate::object::shapes::reloadleak_facts_audit();
                if facts[0] != facts[5] || facts[2] != 0 || facts[3] != 0 {
                    failures.push(format!(
                        "realm {realm} ended: by_facts counts {} buckets, {} occupied, {} ids without a record, {} under a stale key (F1)",
                        facts[0], facts[5], facts[2], facts[3]
                    ));
                }
                if realm == 10 && (held.0 > held_at_5.0 || held.1 > held_at_5.1) {
                    failures.push(format!(
                        "realm {realm} ended: (records, region pages) {held:?} after 10 documents, {held_at_5:?} after 5 (O1)"
                    ));
                }
                if matches!(realm, 1 | 5 | 10) {
                    eprintln!(
                        "REALMDROP-O1 cycles={realm} reached={} rss_kb={} {} prototype_bound={}",
                        running.reached.len(),
                        rss_kb(),
                        shape_rows(),
                        crate::object::shapes::shape_records_with_identity_word()
                    );
                }
            }
            for f in &failures {
                eprintln!("REALMDROP-FAIL {f}");
            }
            assert!(failures.is_empty(), "{} realm-drop failures", failures.len());
        })
        .unwrap()
        .join()
        .unwrap();
}
