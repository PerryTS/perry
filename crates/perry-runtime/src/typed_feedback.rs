//! Runtime typed-feedback sites.
//!
//! The optimizer-facing inline caches stay where they are. This module records
//! a separate, source-attributed view of what each generated dynamic boundary
//! has actually seen at runtime.

use std::collections::{BTreeMap, HashMap};
#[cfg(any(perry_diagnostics, test))]
use std::sync::atomic::AtomicBool;
#[cfg(any(perry_diagnostics, test))]
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex};

use crate::array::ArrayHeader;
use crate::codegen_abi::LayoutWord;
use crate::object::ObjectHeader;
use crate::value::{
    finite_nonnegative_i32_index, finite_nonnegative_u32_index, BIGINT_TAG, INTERNAL_WORD_TAG,
    JS_HANDLE_TAG, POINTER_MASK, POINTER_TAG, SHORT_STRING_TAG, STRING_TAG, TAG_FALSE, TAG_HOLE,
    TAG_MASK, TAG_NULL, TAG_TRUE, TAG_UNDEFINED,
};

const POLYMORPHIC_CAP: usize = 4;

static REGISTRY: LazyLock<Mutex<TypedFeedbackRegistry>> =
    LazyLock::new(|| Mutex::new(TypedFeedbackRegistry::default()));
#[cfg(any(perry_diagnostics, test))]
static TRACE_DUMPED: AtomicBool = AtomicBool::new(false);

#[cfg(not(test))]
static TYPED_FEEDBACK_ENABLED: LazyLock<bool> = LazyLock::new(|| {
    std::env::var_os("PERRY_TYPED_FEEDBACK_TRACE").is_some()
        || std::env::var_os("PERRY_TYPED_FEEDBACK").is_some()
});

#[inline]
fn typed_feedback_enabled() -> bool {
    #[cfg(test)]
    {
        true
    }
    #[cfg(not(test))]
    {
        *TYPED_FEEDBACK_ENABLED
    }
}

/// Numeric loop guards only decline when tracing was requested. Unit tests
/// collect site observations unconditionally, without enabling trace mode.
pub(crate) fn typed_feedback_trace_requested() -> bool {
    #[cfg(test)]
    {
        std::env::var_os("PERRY_TYPED_FEEDBACK_TRACE").is_some()
            || std::env::var_os("PERRY_TYPED_FEEDBACK").is_some()
    }
    #[cfg(not(test))]
    {
        typed_feedback_enabled()
    }
}

#[cfg(test)]
static TYPED_FEEDBACK_TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// Serializes the typed-feedback unit tests, which all drive the one
/// process-global site registry.
///
/// Recovers from poisoning **on purpose**. The mutex guards no invariant of its
/// own: every test re-initializes the shared state with
/// `reset_typed_feedback_for_tests()` as its next statement, so a lock left
/// poisoned by an earlier test's assertion failure is still perfectly usable.
///
/// #6957: with a plain `.unwrap()`, the first genuine failure in the module
/// poisoned the lock and turned all 31 subsequent tests into `PoisonError`
/// panics. That reported two real regressions as 33 red tests, hid which two
/// were real, and made the module's result depend on `--test-threads` (32 red
/// serially, 33 in parallel — purely a function of how many tests ran *after*
/// the poisoning one). Recovering keeps a failure count equal to the number of
/// actual failures.
#[cfg(test)]
pub(crate) fn typed_feedback_test_lock() -> std::sync::MutexGuard<'static, ()> {
    TYPED_FEEDBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum TypedFeedbackSiteKind {
    PropertyGet = 0,
    PropertySet = 1,
    MethodCall = 2,
    ClosureCall = 3,
    ArrayElement = 4,
    NumericFieldWrite = 5,
    HelperReturn = 6,
}

impl TypedFeedbackSiteKind {
    fn from_raw(raw: u32) -> Self {
        match raw {
            1 => Self::PropertySet,
            2 => Self::MethodCall,
            3 => Self::ClosureCall,
            4 => Self::ArrayElement,
            5 => Self::NumericFieldWrite,
            6 => Self::HelperReturn,
            _ => Self::PropertyGet,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PropertyGet => "property_get",
            Self::PropertySet => "property_set",
            Self::MethodCall => "method_call",
            Self::ClosureCall => "closure_call",
            Self::ArrayElement => "array_element",
            Self::NumericFieldWrite => "numeric_field_write",
            Self::HelperReturn => "helper_return",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum TypedFeedbackState {
    Uninitialized,
    Monomorphic,
    Polymorphic,
    Megamorphic,
}

impl TypedFeedbackState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Uninitialized => "uninitialized",
            Self::Monomorphic => "monomorphic",
            Self::Polymorphic => "polymorphic",
            Self::Megamorphic => "megamorphic",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ObservationSource {
    Property,
    Method,
    Closure,
    Array,
    NumericWrite,
    HelperReturn,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// Observations retain scalar facts only. Every shaped receiver supplies a
// non-reused ShapeId; no observation keeps an arena address alive.
struct Observation {
    source: ObservationSource,
    shape_id: LayoutWord,
    key_hash: u64,
    class_id: u32,
    heap_type: u16,
    aux: u64,
    value_tag: u16,
}

impl Observation {
    fn same_feedback_key(&self, other: &Self) -> bool {
        if self.source != other.source {
            return false;
        }
        match self.source {
            ObservationSource::Property | ObservationSource::Method => {
                self.shape_id == other.shape_id
                    && self.key_hash == other.key_hash
                    && self.class_id == other.class_id
                    && self.heap_type == other.heap_type
                    && self.value_tag == other.value_tag
            }
            ObservationSource::NumericWrite => {
                self.shape_id == other.shape_id
                    && self.class_id == other.class_id
                    && self.heap_type == other.heap_type
                    && self.aux == other.aux
                    && self.value_tag == other.value_tag
            }
            ObservationSource::Closure => {
                self.aux == other.aux
                    && self.heap_type == other.heap_type
                    && self.value_tag == other.value_tag
            }
            ObservationSource::Array | ObservationSource::HelperReturn => {
                self.shape_id == other.shape_id
                    && self.class_id == other.class_id
                    && self.heap_type == other.heap_type
                    && self.aux == other.aux
                    && self.value_tag == other.value_tag
            }
        }
    }

    fn is_shape_keyed(&self) -> bool {
        matches!(
            self.source,
            ObservationSource::Property
                | ObservationSource::Method
                | ObservationSource::NumericWrite
        ) || (self.source == ObservationSource::HelperReturn
            && crate::gc_type_is_object!(self.heap_type as u8))
    }
    fn affected_by_representation_change(
        &self,
        shape_id: LayoutWord,
        class_id: u32,
        heap_type: u16,
    ) -> bool {
        if self.source == ObservationSource::Array {
            return heap_type != 0
                && self.heap_type == heap_type
                && (class_id == 0 || self.class_id == 0 || self.class_id == class_id);
        }
        if !self.is_shape_keyed() {
            return false;
        }
        if shape_id != LayoutWord(0) {
            return self.shape_id == shape_id;
        }
        self.shape_id == LayoutWord(0)
            && (class_id == 0 || self.class_id == 0 || self.class_id == class_id)
            && (heap_type == 0 || self.heap_type == 0 || self.heap_type == heap_type)
    }
}

#[derive(Clone, Debug)]
struct SiteMetadata {
    kind: TypedFeedbackSiteKind,
    module: String,
    function: String,
    source_label: String,
    operation: String,
    guard_name: String,
    fallback_name: String,
}

#[derive(Clone, Debug)]
struct TypedFeedbackSite {
    site_id: u64,
    metadata: SiteMetadata,
    observations: Vec<Observation>,
    megamorphic: bool,
    observed_count: u64,
    guard_passes: u64,
    guard_failures: u64,
    fallback_calls: u64,
    shape_invalidations: u64,
    method_invalidations: u64,
    representation_invalidations: u64,
}

impl TypedFeedbackSite {
    fn new(site_id: u64, metadata: SiteMetadata) -> Self {
        Self {
            site_id,
            metadata,
            observations: Vec::new(),
            megamorphic: false,
            observed_count: 0,
            guard_passes: 0,
            guard_failures: 0,
            fallback_calls: 0,
            shape_invalidations: 0,
            method_invalidations: 0,
            representation_invalidations: 0,
        }
    }

    fn state(&self) -> TypedFeedbackState {
        if self.megamorphic {
            TypedFeedbackState::Megamorphic
        } else {
            match self.observations.len() {
                0 => TypedFeedbackState::Uninitialized,
                1 => TypedFeedbackState::Monomorphic,
                _ => TypedFeedbackState::Polymorphic,
            }
        }
    }

    fn observe(&mut self, observation: Observation) {
        self.observed_count = self.observed_count.saturating_add(1);
        if self.megamorphic
            || self
                .observations
                .iter()
                .any(|seen| seen.same_feedback_key(&observation))
        {
            return;
        }
        if self.observations.len() < POLYMORPHIC_CAP {
            self.observations.push(observation);
        } else {
            self.megamorphic = true;
        }
    }
}

#[derive(Default)]
struct TypedFeedbackRegistry {
    sites: HashMap<u64, TypedFeedbackSite>,
    shape_invalidations: u64,
    method_invalidations: u64,
    representation_invalidations: u64,
}

#[derive(Debug, Clone, Default)]
pub struct TypedFeedbackSnapshot {
    pub total_sites: usize,
    pub by_kind: BTreeMap<String, u64>,
    pub by_state: BTreeMap<String, u64>,
    pub shape_invalidations: u64,
    pub method_invalidations: u64,
    pub representation_invalidations: u64,
    pub guard_passes: u64,
    pub guard_failures: u64,
    pub fallback_calls: u64,
    pub guards_by_name: BTreeMap<String, GuardCounterSnapshot>,
    pub sites: Vec<TypedFeedbackSiteSnapshot>,
}

#[derive(Debug, Clone)]
pub struct GuardCounterSnapshot {
    pub passes: u64,
    pub failures: u64,
    pub fallback_calls: u64,
}

impl GuardCounterSnapshot {
    fn add_site(&mut self, site: &TypedFeedbackSite) {
        self.passes = self.passes.saturating_add(site.guard_passes);
        self.failures = self.failures.saturating_add(site.guard_failures);
        self.fallback_calls = self.fallback_calls.saturating_add(site.fallback_calls);
    }
}

#[derive(Debug, Clone)]
pub struct TypedFeedbackSiteSnapshot {
    pub site_id: u64,
    pub kind: &'static str,
    pub state: &'static str,
    pub module: String,
    pub function: String,
    pub source_label: String,
    pub operation: String,
    pub guard_name: String,
    pub fallback_name: String,
    pub observed_count: u64,
    pub observation_count: usize,
    pub guard_passes: u64,
    pub guard_failures: u64,
    pub fallback_calls: u64,
    pub shape_invalidations: u64,
    pub method_invalidations: u64,
    pub representation_invalidations: u64,
    pub observed_kinds: Vec<serde_json::Value>,
}

fn read_static_str(ptr: *const u8, len: usize) -> String {
    if ptr.is_null() || len == 0 || len > 16 * 1024 {
        return String::new();
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).unwrap_or("").to_string()
}

/// #11523: the non-flushing lock. The `js_typed_feedback_*` record/observe/
/// guard helpers are `CannotCollect` in `perry-codegen`'s `gc_call_effects`,
/// and so are the layout helpers that reach `invalidate_representation_change`
/// (`js_gc_note_slot_layout[_aware]`, `js_closure_set_capture_*`), so the
/// release of this lock must never run a collection. Every critical section
/// below touches only Rust-heap state (`HashMap`/`Vec`/`String`) and reads GC
/// headers; none allocates in the Perry heap or checks a trigger.
fn registry() -> crate::gc::NonCollectingRootRegistryGuard<'static, TypedFeedbackRegistry> {
    let guard = crate::gc::lock_gc_root_registry_noncollecting(&REGISTRY);
    #[cfg(test)]
    leaf_lock_test_hooks::run_planted_locked_region_hook();
    guard
}

/// Has this process observed anything at all?
///
/// #7480 step 4: instrumentation is emitted at COMPILE time (see
/// `perry-codegen`'s `typed_feedback_emission_enabled`), so a binary built
/// without `PERRY_TYPED_FEEDBACK[_TRACE]` and then *run* with it set has
/// nothing to report. Before, that produced a trace of unattributed sites —
/// counters with no module, function or source name, because registration was
/// already compile-gated. Now it produces nothing, which is the same amount of
/// information and looks far more like success. The trace dump uses this to say
/// so out loud rather than writing an empty file.
#[cfg(any(perry_diagnostics, test))]
pub(crate) fn no_sites_were_instrumented() -> bool {
    registry().sites.is_empty()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_register_site(
    site_id: u64,
    kind: u32,
    module_ptr: *const u8,
    module_len: usize,
    function_ptr: *const u8,
    function_len: usize,
    source_ptr: *const u8,
    source_len: usize,
    operation_ptr: *const u8,
    operation_len: usize,
    guard_ptr: *const u8,
    guard_len: usize,
    fallback_ptr: *const u8,
    fallback_len: usize,
) {
    if site_id == 0 || !typed_feedback_enabled() {
        return;
    }
    let metadata = SiteMetadata {
        kind: TypedFeedbackSiteKind::from_raw(kind),
        module: read_static_str(module_ptr, module_len),
        function: read_static_str(function_ptr, function_len),
        source_label: read_static_str(source_ptr, source_len),
        operation: read_static_str(operation_ptr, operation_len),
        guard_name: read_static_str(guard_ptr, guard_len),
        fallback_name: read_static_str(fallback_ptr, fallback_len),
    };
    let mut reg = registry();
    reg.sites
        .entry(site_id)
        .and_modify(|site| site.metadata = metadata.clone())
        .or_insert_with(|| TypedFeedbackSite::new(site_id, metadata));
}

fn value_tag(bits: u64) -> u16 {
    (bits >> 48) as u16
}

fn value_pointer(bits: u64) -> usize {
    if crate::value::is_heap_ref_bits(bits) {
        crate::value::heap_ref_addr(bits)
    } else {
        0
    }
}

const STABLE_VALUE_NUMBER: u16 = 1;
const STABLE_VALUE_BOOLEAN: u16 = 2;
const STABLE_VALUE_NULL: u16 = 3;
const STABLE_VALUE_UNDEFINED: u16 = 4;
const STABLE_VALUE_HOLE: u16 = 5;
const STABLE_VALUE_SHORT_STRING: u16 = 6;
const STABLE_VALUE_STRING: u16 = 7;
const STABLE_VALUE_BIGINT: u16 = 8;
const STABLE_VALUE_POINTER: u16 = 9;
const STABLE_VALUE_INT32: u16 = 10;
const STABLE_VALUE_JS_HANDLE: u16 = 11;

const ARRAY_ACCESS_UNKNOWN: u8 = 0;
const ARRAY_ACCESS_INDEXED_IN_BOUNDS: u8 = 1;
const ARRAY_ACCESS_INDEXED_OUT_OF_BOUNDS: u8 = 2;
const ARRAY_ACCESS_STRING_KEY: u8 = 3;

const ARRAY_LAYOUT_INVALID: u8 = 0;
const ARRAY_LAYOUT_EMPTY: u8 = 1;
const ARRAY_LAYOUT_POINTER_FREE: u8 = 2;
const ARRAY_LAYOUT_POINTER_ONLY: u8 = 3;
const ARRAY_LAYOUT_MIXED: u8 = 4;
const ARRAY_LAYOUT_UNKNOWN: u8 = 5;
const ARRAY_LAYOUT_BUFFER: u8 = 6;
const ARRAY_LAYOUT_TYPED_ARRAY: u8 = 7;
const ARRAY_LAYOUT_LAZY: u8 = 8;

fn stable_value_kind(bits: u64) -> u16 {
    match bits {
        TAG_TRUE | TAG_FALSE => return STABLE_VALUE_BOOLEAN,
        TAG_NULL => return STABLE_VALUE_NULL,
        TAG_UNDEFINED => return STABLE_VALUE_UNDEFINED,
        TAG_HOLE => return STABLE_VALUE_HOLE,
        _ => {}
    }

    match bits & TAG_MASK {
        POINTER_TAG => STABLE_VALUE_POINTER,
        STRING_TAG => STABLE_VALUE_STRING,
        BIGINT_TAG => STABLE_VALUE_BIGINT,
        JS_HANDLE_TAG => STABLE_VALUE_JS_HANDLE,
        SHORT_STRING_TAG => STABLE_VALUE_SHORT_STRING,
        // An I32 slot word (`layout_slot`); no JS value is in this band.
        INTERNAL_WORD_TAG if crate::layout_slot::is_i32_word(bits) => STABLE_VALUE_INT32,
        // Any other internal word: no stable kind.
        INTERNAL_WORD_TAG => STABLE_VALUE_POINTER,
        _ => STABLE_VALUE_NUMBER,
    }
}

fn raw_heap_type(addr: usize) -> u16 {
    if addr == 0 {
        return 0;
    }
    if crate::buffer::is_registered_buffer(addr) {
        return crate::gc::GC_TYPE_BUFFER as u16;
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
        return crate::gc::GC_TYPE_TYPED_ARRAY as u16;
    }
    if !crate::object::is_valid_obj_ptr(addr as *const u8) {
        return 0;
    }
    unsafe {
        let gc = (addr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let gc_type = (*gc).obj_type;
        if crate::gc::gc_type_info(gc_type).is_some() {
            gc_type as u16
        } else {
            0
        }
    }
}

fn pack_array_aux(access_kind: u8, layout_kind: u8, element_kind: u16, typed_kind: u8) -> u64 {
    (access_kind as u64)
        | ((layout_kind as u64) << 8)
        | ((element_kind as u64) << 16)
        | ((typed_kind as u64) << 32)
}

fn array_layout_kind(addr: usize, len: u64) -> u8 {
    if len == 0 {
        return ARRAY_LAYOUT_EMPTY;
    }

    let mut pointer_slots = 0usize;
    if crate::gc::layout_visit_pointer_slots_for_user(addr, len as usize, |_| {
        pointer_slots = pointer_slots.saturating_add(1);
    }) {
        if pointer_slots == 0 {
            ARRAY_LAYOUT_POINTER_FREE
        } else if pointer_slots as u64 == len {
            ARRAY_LAYOUT_POINTER_ONLY
        } else {
            ARRAY_LAYOUT_MIXED
        }
    } else {
        ARRAY_LAYOUT_UNKNOWN
    }
}

fn array_element_kind(addr: usize, index: Option<u32>, len: u64, layout_kind: u8) -> u16 {
    let Some(index) = index else {
        return layout_kind as u16;
    };
    if index as u64 >= len || len > 16_000_000 {
        return STABLE_VALUE_UNDEFINED;
    }
    unsafe {
        let elements = crate::array::array_elements_ptr(addr as *const ArrayHeader) as *const u64;
        stable_value_kind(*elements.add(index as usize))
    }
}

fn classify_array(addr: usize, index: Option<u32>) -> (u32, u16, u64, u16) {
    if addr == 0 {
        return (
            0,
            0,
            pack_array_aux(
                ARRAY_ACCESS_UNKNOWN,
                ARRAY_LAYOUT_INVALID,
                STABLE_VALUE_UNDEFINED,
                0,
            ),
            STABLE_VALUE_UNDEFINED,
        );
    }

    let access_kind = match index {
        None => ARRAY_ACCESS_UNKNOWN,
        Some(u32::MAX) => ARRAY_ACCESS_STRING_KEY,
        Some(_) => ARRAY_ACCESS_INDEXED_IN_BOUNDS,
    };

    if crate::buffer::is_registered_buffer(addr) {
        let len = unsafe { crate::buffer::store::length(addr) as u64 };
        let access_kind = match index {
            Some(i) if i != u32::MAX && i as u64 >= len => ARRAY_ACCESS_INDEXED_OUT_OF_BOUNDS,
            _ => access_kind,
        };
        let element_kind = STABLE_VALUE_NUMBER;
        return (
            crate::buffer::BUFFER_TYPE_ID,
            crate::gc::GC_TYPE_BUFFER as u16,
            pack_array_aux(access_kind, ARRAY_LAYOUT_BUFFER, element_kind, 0),
            element_kind,
        );
    }

    if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(addr) {
        let len = unsafe {
            crate::typedarray_hook_slots::element_length(
                addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
            ) as u64
        };
        let access_kind = match index {
            Some(i) if i != u32::MAX && i as u64 >= len => ARRAY_ACCESS_INDEXED_OUT_OF_BOUNDS,
            _ => access_kind,
        };
        let element_kind = STABLE_VALUE_NUMBER;
        return (
            crate::typedarray_hook_slots::class_id_for_kind(kind),
            crate::gc::GC_TYPE_TYPED_ARRAY as u16,
            pack_array_aux(access_kind, ARRAY_LAYOUT_TYPED_ARRAY, element_kind, kind),
            element_kind,
        );
    }

    if !crate::object::is_valid_obj_ptr(addr as *const u8) {
        return (
            0,
            0,
            pack_array_aux(
                ARRAY_ACCESS_UNKNOWN,
                ARRAY_LAYOUT_INVALID,
                STABLE_VALUE_UNDEFINED,
                0,
            ),
            STABLE_VALUE_UNDEFINED,
        );
    }

    unsafe {
        let gc = (addr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let gc_type = (*gc).obj_type;
        if gc_type == crate::gc::GC_TYPE_LAZY_ARRAY {
            return (
                0,
                gc_type as u16,
                pack_array_aux(access_kind, ARRAY_LAYOUT_LAZY, STABLE_VALUE_POINTER, 0),
                STABLE_VALUE_POINTER,
            );
        }
        if (*gc).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
            return (
                0,
                gc_type as u16,
                pack_array_aux(access_kind, ARRAY_LAYOUT_INVALID, STABLE_VALUE_POINTER, 0),
                STABLE_VALUE_POINTER,
            );
        }
        if crate::gc_type_is_not_array!(gc_type) {
            return (
                0,
                gc_type as u16,
                pack_array_aux(
                    ARRAY_ACCESS_UNKNOWN,
                    ARRAY_LAYOUT_INVALID,
                    STABLE_VALUE_POINTER,
                    0,
                ),
                STABLE_VALUE_POINTER,
            );
        }

        let arr = &*(addr as *const ArrayHeader);
        let len = arr.length as u64;
        // Large pre-sized and truly sparse arrays have logical holes beyond
        // their inline allocation. Feedback classifies only physical slots:
        // walking or reading through logical `length` would either turn one
        // store into an O(length) observation or read past capacity (#9371).
        let dense_len = len.min(arr.capacity as u64);
        let access_kind = match index {
            Some(i) if i != u32::MAX && i as u64 >= len => ARRAY_ACCESS_INDEXED_OUT_OF_BOUNDS,
            _ => access_kind,
        };
        let layout_kind = array_layout_kind(addr, dense_len);
        let element_kind = array_element_kind(
            addr,
            index.filter(|i| *i != u32::MAX),
            dense_len,
            layout_kind,
        );
        (
            0,
            gc_type as u16,
            pack_array_aux(access_kind, layout_kind, element_kind, 0),
            element_kind,
        )
    }
}

fn helper_return_facts(bits: u64) -> (LayoutWord, u32, u16, u64, u16) {
    let value_kind = stable_value_kind(bits);
    let addr = value_pointer(bits);
    if addr == 0 {
        return (LayoutWord(0), 0, 0, 0, value_kind);
    }

    if crate::buffer::is_registered_buffer(addr)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some()
    {
        let (class_id, heap_type, aux, element_kind) = classify_array(addr, None);
        return (LayoutWord(0), class_id, heap_type, aux, element_kind);
    }

    match raw_heap_type(addr) as u8 {
        crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY => {
            let (class_id, heap_type, aux, element_kind) = classify_array(addr, None);
            (LayoutWord(0), class_id, heap_type, aux, element_kind)
        }
        crate::gc_object_type_pat!() => {
            let (shape_id, class_id, heap_type) = object_shape(addr);
            (shape_id, class_id, heap_type, 0, value_kind)
        }
        heap_type => (LayoutWord(0), 0, heap_type as u16, 0, value_kind),
    }
}

fn normalize_raw_object_addr(bits: u64) -> usize {
    let top = bits >> 48;
    let addr = if top >= 0x7FF8 {
        // NaN-boxed: only POINTER/STRING/BIGINT tags carry a real, dereferenceable
        // heap address. SHORT_STRING/INT32/primitive/handle pack INLINE data in
        // the low 48 bits — masking that to an "address" and probing
        // `addr - header` as a GC object faults. A short (SSO) string receiver
        // such as `email = "jo"` (inline bytes `0x..6f6a`) reaching
        // `email.includes("@")` through typed-feedback method dispatch otherwise
        // dereferences those bytes as a pointer (EXC_BAD_ACCESS in
        // `object_shape`). Mirrors the heap-pointer check at `value_tag` /
        // `gc::barrier::decode_heap_addr`. (Heap-allocated receivers hide this;
        // small-string-optimized values such as `JSON.parse(...).value` expose
        // it.)
        if !crate::value::is_heap_ref_bits(bits) {
            return 0;
        }
        crate::value::heap_ref_addr(bits)
    } else {
        bits as usize
    };
    // Native module registry handles are carried as small raw values in several
    // dispatch paths. They are not GC objects, and probing `addr - header_size`
    // for them can fault before the generic native-handle dispatcher runs.
    if crate::value::addr_class::is_handle_band(addr) || (addr as u64) >> 48 != 0 {
        0
    } else {
        addr
    }
}

/// The payload of a pointer value, `0` for a value of another kind. A receiver
/// in value context always carries its tag, so an untagged word is a Number.
#[inline(always)]
fn pointer_payload(value: f64) -> usize {
    let bits = value.to_bits();
    if bits & TAG_MASK == POINTER_TAG {
        (bits & POINTER_MASK) as usize
    } else {
        0
    }
}

/// The address of the object a value names, `0` for a value of another kind
/// and for a native id, which has no object behind it.
#[inline(always)]
fn value_object_addr(value: f64) -> usize {
    let addr = pointer_payload(value);
    if crate::value::addr_class::is_handle_band(addr) {
        0
    } else {
        addr
    }
}

fn object_shape(addr: usize) -> (LayoutWord, u32, u16) {
    if addr == 0 {
        return (LayoutWord(0), 0, 0);
    }
    let ptr = addr as *const ObjectHeader;
    if !crate::object::is_valid_obj_ptr(ptr as *const u8) {
        return (LayoutWord(0), 0, 0);
    }
    unsafe {
        let gc = (ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let gc_type = (*gc).obj_type as u16;
        if crate::gc_type_is_not_object!((*gc).obj_type) {
            return (LayoutWord(0), 0, gc_type);
        }
        let class_id = (*ptr).class_id;
        // #8067 rung 3: every genuine ObjectHeader uses one token domain.
        //
        // #8113: no self-heal runs here. Healing an UNSTAMPED receiver would publish a descriptor
        // claiming a live inline-slot bound of ZERO (the header's `field_count` word is gone),
        // silently truncating the object's traced and writable payload from a read-only
        // observation path. Missing closed costs a PIC miss; healing wrongly loses fields.
        //
        // Nothing is expected to reach here unstamped: every allocator in
        // `object/alloc.rs` birth-publishes, and the inline-`new` path stamps a
        // module-init ShapeId.
        let shape = crate::object::shapes::object_layout_stamp(ptr);
        (shape, class_id, gc_type)
    }
}

#[cfg(test)]
pub(crate) fn test_object_shape_token(addr: usize) -> u32 {
    object_shape(addr).0 .0
}

fn observe(site_id: u64, fallback_kind: TypedFeedbackSiteKind, observation: Observation) {
    if site_id == 0 {
        return;
    }
    let mut reg = registry();
    let site = reg.sites.entry(site_id).or_insert_with(|| {
        TypedFeedbackSite::new(
            site_id,
            SiteMetadata {
                kind: fallback_kind,
                module: String::new(),
                function: String::new(),
                source_label: String::new(),
                operation: String::new(),
                guard_name: String::new(),
                fallback_name: String::new(),
            },
        )
    });
    site.observe(observation);
}

fn site_entry(
    reg: &mut TypedFeedbackRegistry,
    site_id: u64,
    fallback_kind: TypedFeedbackSiteKind,
) -> &mut TypedFeedbackSite {
    reg.sites.entry(site_id).or_insert_with(|| {
        TypedFeedbackSite::new(
            site_id,
            SiteMetadata {
                kind: fallback_kind,
                module: String::new(),
                function: String::new(),
                source_label: String::new(),
                operation: String::new(),
                guard_name: String::new(),
                fallback_name: String::new(),
            },
        )
    })
}

fn guard_observe(
    site_id: u64,
    fallback_kind: TypedFeedbackSiteKind,
    observation: Observation,
    contract_valid: bool,
) -> bool {
    if site_id == 0 || !typed_feedback_enabled() {
        return contract_valid;
    }
    let mut reg = registry();
    let site = site_entry(&mut reg, site_id, fallback_kind);
    let guard_passed = contract_valid
        && !site.megamorphic
        && (site.observations.is_empty()
            || site
                .observations
                .iter()
                .any(|seen| seen.same_feedback_key(&observation)));
    if guard_passed {
        site.guard_passes = site.guard_passes.saturating_add(1);
    } else {
        site.guard_failures = site.guard_failures.saturating_add(1);
    }
    site.observe(observation);
    guard_passed
}

fn record_guard_pass(site_id: u64) {
    if site_id == 0 || !typed_feedback_enabled() {
        return;
    }
    let mut reg = registry();
    if let Some(site) = reg.sites.get_mut(&site_id) {
        site.guard_passes = site.guard_passes.saturating_add(1);
    }
}

fn record_guard_fail(site_id: u64) {
    if site_id == 0 || !typed_feedback_enabled() {
        return;
    }
    let mut reg = registry();
    if let Some(site) = reg.sites.get_mut(&site_id) {
        site.guard_failures = site.guard_failures.saturating_add(1);
    }
}

fn record_fallback_call(site_id: u64) {
    if site_id == 0 || !typed_feedback_enabled() {
        return;
    }
    let mut reg = registry();
    if let Some(site) = reg.sites.get_mut(&site_id) {
        site.fallback_calls = site.fallback_calls.saturating_add(1);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_record_guard_pass(site_id: u64) {
    record_guard_pass(site_id);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_record_guard_fail(site_id: u64) {
    record_guard_fail(site_id);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_record_fallback_call(site_id: u64) {
    record_fallback_call(site_id);
}

fn observe_property(
    site_id: u64,
    kind: TypedFeedbackSiteKind,
    obj_bits: u64,
    key: *const crate::StringHeader,
) {
    if site_id == 0 || !typed_feedback_enabled() {
        return;
    }
    let object_addr = normalize_raw_object_addr(obj_bits);
    let (shape_id, class_id, gc_type) = object_shape(object_addr);
    observe(
        site_id,
        kind,
        Observation {
            source: ObservationSource::Property,
            shape_id,
            key_hash: key_hash(key),
            class_id,
            heap_type: gc_type,
            aux: 0,
            value_tag: value_tag(obj_bits),
        },
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_observe_property_get(
    site_id: u64,
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) {
    observe_property(site_id, TypedFeedbackSiteKind::PropertyGet, obj as u64, key);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_observe_property_set(
    site_id: u64,
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) {
    observe_property(site_id, TypedFeedbackSiteKind::PropertySet, obj as u64, key);
}

/// By-VALUE twin of [`js_typed_feedback_object_get_field_by_name_f64`], for the
/// computed-read lowering.
///
/// That lowering had to call `js_get_string_pointer_unified` first, because the
/// by-name entry wants a `*const StringHeader` — and for an SSO key that means
/// materialising inline bytes onto the heap (an intern hash plus table probe,
/// and an allocation on a miss) on EVERY read, purely to satisfy a pointer
/// signature. `intern_dispatch_bytes` is 5.5% of the combined overwrite loop,
/// essentially all of it that.
///
/// An SSO key is probed against the megamorphic read stub on its CONTENT bits
/// first; a hit returns the slot without ever building a `StringHeader`.
/// Everything else falls through to exactly the previous path, so feedback
/// recording, exotic receivers and prototype resolution are unchanged.
///
/// # Safety
/// `obj` is the raw receiver the caller already holds; the fallback below
/// materialises the key, which can allocate and therefore move `obj`, so the
/// receiver is rooted across it and re-read — the hazard the caller's own
/// lowering comment describes.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_object_get_field_by_value_f64(
    site_id: u64,
    obj: *const ObjectHeader,
    key: f64,
) -> f64 {
    let bits = key.to_bits();
    // Heap string key: the pointer already exists — unmask and go. No scope,
    // nothing here can allocate.
    if crate::value::is_heap_string_bits(bits) {
        let key_ptr = (bits & crate::value::POINTER_MASK) as *const crate::StringHeader;
        return js_typed_feedback_object_get_field_by_name_f64(site_id, obj, key_ptr);
    }
    if crate::value::is_short_string_bits(bits) {
        if let Some(v) = unsafe { crate::object::read_stub::try_read_by_content_bits(obj, bits) } {
            return v;
        }
        // Stub miss. An intern HIT cannot allocate or move anything, so probe
        // the table read-only and call through with the canonical pointer —
        // still no scope. This is the steady state: the write path interns
        // every key it stores, so a key being read has almost always been
        // written first. The first version of this entry opened a rooted
        // scope here unconditionally, and the per-read root push's write
        // barrier fed the remembered set hard enough to multiply minor
        // collections — cache misses rose 29x and the populated-delete
        // benchmark regressed 38%.
        let jsval = crate::value::JSValue::from_bits(bits);
        let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let n = jsval.short_string_to_buf(&mut sso);
        if let Some(canonical) = crate::string::intern_lookup_bytes(&sso[..n]) {
            return js_typed_feedback_object_get_field_by_name_f64(site_id, obj, canonical);
        }
    }
    // Cold path only: an SSO key read before its first write, or a
    // non-string key. Materialisation can allocate and move the receiver,
    // so root it across the call.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_raw_const_ptr(obj);
    let key_ptr = crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
    // Scoped post-call reload (#7341): the materialisation above may have
    // moved the receiver; nothing in the closure allocates.
    obj_handle.with_const_ptr::<ObjectHeader, _>(|obj| {
        js_typed_feedback_object_get_field_by_name_f64(site_id, obj, key_ptr)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_object_get_field_by_name_f64(
    site_id: u64,
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> f64 {
    // #5094's gate, which the property wrappers never got. Typed-feedback
    // recording is OFF by default, and `guard_observe` / `record_fallback_call`
    // both early-return in that mode — but the caller has already built the
    // whole `Observation` to hand them, hashing the key and resolving the
    // receiver's shape. On an isolated property-read loop that dead work was
    // 10% of self time. Take the underlying op directly, exactly as the array
    // index wrappers already do.
    if !typed_feedback_enabled() {
        return crate::object::js_object_get_field_by_name_f64(obj, key);
    }

    let object_addr = normalize_raw_object_addr(obj as u64);
    let (shape_id, class_id, gc_type) = object_shape(object_addr);
    let observation = Observation {
        source: ObservationSource::Property,
        shape_id,
        key_hash: key_hash(key),
        class_id,
        heap_type: gc_type,
        aux: 0,
        value_tag: value_tag(obj as u64),
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::PropertyGet,
        observation,
        valid_string_key(key) && crate::gc_type_is_object!(gc_type as u8),
    );
    if !pass {
        record_fallback_call(site_id);
    }
    crate::object::js_object_get_field_by_name_f64(obj, key)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_object_set_field_by_name(
    site_id: u64,
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) {
    // #5094's gate, which the property wrappers never got. Typed-feedback
    // recording is OFF by default, and `guard_observe` / `record_fallback_call`
    // both early-return in that mode — but the caller has already built the
    // whole `Observation` to hand them, hashing the key and resolving the
    // receiver's shape. On an isolated property-read loop that dead work was
    // 10% of self time. Take the underlying op directly, exactly as the array
    // index wrappers already do.
    if !typed_feedback_enabled() {
        crate::object::js_object_set_field_by_name(obj, key, value);
        return;
    }
    let object_addr = normalize_raw_object_addr(obj as u64);
    let (shape_id, class_id, gc_type) = object_shape(object_addr);
    let observation = Observation {
        source: ObservationSource::Property,
        shape_id,
        key_hash: key_hash(key),
        class_id,
        heap_type: gc_type,
        aux: 0,
        value_tag: stable_value_kind(value.to_bits()),
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::PropertySet,
        observation,
        valid_string_key(key) && crate::gc_type_is_object!(gc_type as u8),
    );
    if !pass {
        record_fallback_call(site_id);
    }
    crate::object::js_object_set_field_by_name(obj, key, value);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_object_set_field_by_name_fast(
    site_id: u64,
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) {
    if !typed_feedback_enabled() {
        if crate::object::js_object_set_field_by_name_transition_fast(obj, key, value) == 0 {
            crate::object::js_object_set_field_by_name(obj, key, value);
        }
        return;
    }
    let object_addr = normalize_raw_object_addr(obj as u64);
    let (shape_id, class_id, gc_type) = object_shape(object_addr);
    let handled = crate::object::js_object_set_field_by_name_transition_fast(obj, key, value) != 0;
    let observation = Observation {
        source: ObservationSource::Property,
        shape_id,
        key_hash: key_hash(key),
        class_id,
        heap_type: gc_type,
        aux: 0,
        value_tag: stable_value_kind(value.to_bits()),
    };
    guard_observe(
        site_id,
        TypedFeedbackSiteKind::PropertySet,
        observation,
        handled,
    );
    if !handled {
        record_fallback_call(site_id);
        crate::object::js_object_set_field_by_name(obj, key, value);
    }
}

#[path = "typed_feedback/guards.rs"]
pub(crate) mod guards;
pub use guards::{
    js_closure_exact_func_guard, js_typed_feedback_class_field_get_guard,
    js_typed_feedback_closure_direct_call_guard, js_typed_feedback_method_direct_call_guard,
    js_typed_feedback_native_call_method, js_typed_feedback_native_call_method_apply,
    js_typed_feedback_native_call_method_by_id,
};

#[path = "typed_feedback/trace.rs"]
mod trace;
pub use trace::typed_feedback_snapshot;
#[cfg(any(perry_diagnostics, test))]
pub use trace::{js_typed_feedback_maybe_dump_trace, typed_feedback_trace_json};

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

fn key_hash(key: *const crate::StringHeader) -> u64 {
    if key.is_null() || (key as usize) < 0x1000 {
        return 0;
    }
    unsafe {
        let len = (*key).byte_len as usize;
        if len > 4096 {
            return 0;
        }
        let data = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        hash_bytes(std::slice::from_raw_parts(data, len))
    }
}

fn valid_string_key(key: *const crate::StringHeader) -> bool {
    if key.is_null() || (key as usize) < 0x1000 {
        return false;
    }
    unsafe {
        let len = (*key).byte_len as usize;
        len <= 4096
    }
}

fn valid_method_name(method_name_ptr: *const i8, method_name_len: usize) -> bool {
    !method_name_ptr.is_null() && method_name_len > 0 && method_name_len <= 4096
}

fn method_name_bytes<'a>(method_name_ptr: *const i8, method_name_len: usize) -> Option<&'a [u8]> {
    if !valid_method_name(method_name_ptr, method_name_len) {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(method_name_ptr as *const u8, method_name_len) })
}

fn method_name_str<'a>(method_name_ptr: *const i8, method_name_len: usize) -> Option<&'a str> {
    std::str::from_utf8(method_name_bytes(method_name_ptr, method_name_len)?).ok()
}

fn is_plain_number_bits(bits: u64) -> bool {
    stable_value_kind(bits) == STABLE_VALUE_NUMBER
}

fn is_numeric_value_bits(bits: u64) -> bool {
    crate::array::value_bits_to_number(bits).is_some()
}

/// INVARIANT (load-bearing): every array-like receiver reaching this must carry
/// a real GcHeader. The address checks below are coarse (band floor, canonical
/// form, heap range) — none of them proves a header is actually there, and the
/// `addr - GC_HEADER_SIZE` back-read is taken on faith. Reintroducing an
/// off-GC-heap allocation tier for small typed arrays or buffers (the pre-#6190
/// raw-`alloc` tier under the 16 KB threshold) therefore does not fault: it
/// silently reads whatever heap bytes precede the block, and when they happen to
/// look like `GC_TYPE_ARRAY` the caller admits a typed array to the inline
/// plain-`ArrayHeader` raw-slot path, which reinterprets its elements as f64
/// denormals and sums them as zero (#6136; #6190 made every typed array/buffer a
/// GC-heap object). Keep that invariant or replace this with an exact registry
/// lookup — do not weaken it by adding address heuristics here.
fn gc_header_for_user_addr(addr: usize) -> Option<*const crate::gc::GcHeader> {
    if addr < crate::gc::GC_HEADER_SIZE + 0x1000
        || (addr as u64) >> 48 != 0
        || !crate::object::is_valid_obj_ptr(addr as *const u8)
    {
        return None;
    }
    Some(unsafe {
        (addr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader
    })
}

fn plain_array_index_guard_impl(
    arr: *const ArrayHeader,
    index: u32,
    require_in_bounds: bool,
    allow_sparse_dense_prefix: bool,
) -> bool {
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let Some(header) = gc_header_for_user_addr(raw_addr) else {
        return false;
    };
    unsafe {
        // #6518 audit note: the GC_FLAG_FORWARDED arm below is load-bearing
        // for the stale-grown-pointer family (#6486). A caller-held pre-grow
        // pointer left by `js_array_grow` (#233) is rejected HERE, before
        // the raw length/capacity read below — the `len > cap` sanity check
        // alone is not a reliable defense against forwarding-pointer bit
        // patterns. Same applies to the sibling check in
        // `numeric_array_push_guard`. Do not remove either arm without
        // routing the guard through `clean_arr_ptr`.
        if crate::gc_type_is_not_array!((*header).obj_type)
            || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return false;
        }
        // Index accessors / custom attribute descriptors divert element
        // reads and writes through their holder shapes; the inline
        // raw-slot fast path the guard admits would bypass them (test262
        // sort/precise-* read accessor indices after defineProperty).
        if crate::array::array_has_element_descriptors_resolved(arr as *const ArrayHeader) {
            return false;
        }
        // A polluted `Array.prototype[i]` (or custom array prototype) makes
        // holes read through the chain — the raw slot load would return
        // undefined instead (test262 concat/S15.4.4.4_A3_T2,
        // copyWithin/coerced-values-start-change-*). #10593: THIS array's own
        // custom-prototype bit plus the rare process-wide byte; retargeting
        // some other array no longer stands every array's guard down.
        // One relaxed load beside the header word already in hand.
        if crate::array::array_index_fast_path_invalid_for((*header)._reserved) {
            return false;
        }
        let arr = raw_addr as *const ArrayHeader;
        let len = (*arr).length;
        let cap = (*arr).capacity;
        if cap > 16_000_000 || (len > cap && (!allow_sparse_dense_prefix || index >= cap)) {
            return false;
        }
        !require_in_bounds || index < len
    }
}

fn plain_array_index_guard(arr: *const ArrayHeader, index: u32, require_in_bounds: bool) -> bool {
    plain_array_index_guard_impl(arr, index, require_in_bounds, false)
}

#[cfg(test)]
pub(crate) fn numeric_array_index_guard_for_tests(
    arr: *const ArrayHeader,
    index: u32,
    require_in_bounds: bool,
) -> bool {
    numeric_array_index_guard(arr, index, require_in_bounds)
}

fn numeric_array_index_guard(arr: *const ArrayHeader, index: u32, require_in_bounds: bool) -> bool {
    if !plain_array_index_guard(arr, index, require_in_bounds) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let Some(header) = gc_header_for_user_addr(raw_addr) else {
        return false;
    };
    // Numeric arrays produced by literals/push already carry the raw-layout
    // bit. Read it from the header that the plain-array guard just validated
    // instead of entering `js_array_is_numeric_f64_layout`, which cleans the
    // pointer and re-reads the header on every element access. Preserve the
    // slower verify/rewrite path for arrays not marked yet.
    unsafe {
        if (*header)._reserved & crate::gc::GC_ARRAY_RAW_F64_LAYOUT != 0 {
            true
        } else {
            crate::array::js_array_is_numeric_f64_layout(raw_addr as *const ArrayHeader) != 0
        }
    }
}

fn plain_array_index_set_guard(
    arr: *const ArrayHeader,
    index: u32,
    require_in_bounds: bool,
) -> bool {
    // #9371: a large pre-sized holey array is allowed to store directly into
    // its allocated prefix even while logical `length` exceeds `capacity`.
    // The index-specific capacity check keeps every admitted raw store inside
    // the allocation; loop/read guards retain the stricter dense-array rule.
    if !plain_array_index_guard_impl(arr, index, require_in_bounds, true) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let Some(header) = gc_header_for_user_addr(raw_addr) else {
        return false;
    };
    unsafe {
        let flags = (*header)._reserved;
        if flags & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return false;
        }
        // Filling a hole adds a property as much as an index past `length`
        // does: OrdinaryDefineOwnProperty refuses both on a non-extensible
        // array (ECMA-262 10.1.6.3 step 2.a). The caller stores into a hole
        // below `length` without asking again; `false` takes the exact store.
        let arr = raw_addr as *const ArrayHeader;
        if flags & (crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND) != 0
            && (index >= (*arr).length
                || index >= (*arr).capacity
                || std::ptr::read(
                    crate::array::array_elements_ptr(arr).add(index as usize) as *const u64
                ) == crate::value::TAG_HOLE)
        {
            return false;
        }
    }
    true
}

fn numeric_array_index_set_guard(
    arr: *const ArrayHeader,
    index: u32,
    require_in_bounds: bool,
) -> bool {
    if !plain_array_index_set_guard(arr, index, require_in_bounds) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let Some(header) = gc_header_for_user_addr(raw_addr) else {
        return false;
    };
    unsafe {
        let flags = (*header)._reserved;
        let arr = raw_addr as *const ArrayHeader;
        if flags & crate::gc::GC_ARRAY_RAW_F64_LAYOUT != 0 {
            true
        } else if (*arr).length > (*arr).capacity {
            // The plain set guard proved `index < capacity`. Large fresh holey
            // arrays cannot satisfy the dense-layout verifier yet, and that
            // verifier reads the logical last slot. Trust the representation's
            // raw-f64-or-holes proof instead; a numeric prefix store preserves
            // it and remains inside the physical allocation (#9371).
            flags & crate::gc::GC_ARRAY_RAW_F64_HOLES != 0
        } else {
            crate::array::js_array_is_numeric_f64_layout(arr) != 0
        }
    }
}

fn packed_f64_array_loop_guard(arr: *const ArrayHeader) -> bool {
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let Some(header) = gc_header_for_user_addr(raw_addr) else {
        return false;
    };
    unsafe {
        // A pre-grow pointer is rejected before any length/capacity read
        // (#6486); see `plain_array_index_guard_impl`.
        if crate::gc_type_is_not_array!((*header).obj_type)
            || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return false;
        }
        packed_f64_loop_admits_live_array(raw_addr as *const ArrayHeader, (*header)._reserved)
    }
}

/// The packed-f64 loop admission of a live, non-forwarded array head whose
/// header flags the caller has already read. One predicate for the loop
/// guard and for an array record entry that resolved the same head.
///
/// # Safety
/// `arr` is a live, non-forwarded `GC_TYPE_ARRAY` head and `flags` its
/// current `_reserved` word, with no intervening allocation.
pub(crate) unsafe fn packed_f64_loop_admits_live_array(
    arr: *const ArrayHeader,
    flags: u16,
) -> bool {
    // Accessor/descriptor indices, a prototype that can serve holes, and
    // frozen/sealed/non-extensible receivers all keep the ordinary path.
    if flags
        & (crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND)
        != 0
        || crate::array::array_has_element_descriptors_resolved(arr)
        || crate::array::array_index_fast_path_invalid_for(flags)
    {
        return false;
    }
    let len = (*arr).length;
    let cap = (*arr).capacity;
    if cap > perry_abi::PACKED_F64_LOOP_MAX_CAPACITY || len > cap || len > i32::MAX as u32 {
        return false;
    }
    crate::array::js_array_is_numeric_f64_layout_resolved(arr) != 0
}

/// #6011: entry guard for the packed-f64 *range* versioned loop. Validates the
/// same plain-array shape as [`packed_f64_array_loop_guard`], then proves the
/// whole static index range `[min_idx, max_idx_exclusive)` the loop can touch
/// is inside the array, and finally normalizes the slots hole-tolerantly:
/// numeric slots are rewritten to raw f64 while `TAG_HOLE` slots stay in place
/// (the guarded loop's inline loads hole-check and side-exit to the slow loop).
/// Any slot that is neither numeric nor a hole fails the guard.
fn packed_f64_array_loop_range_guard(
    arr: *const ArrayHeader,
    min_idx: i32,
    max_idx_exclusive: i32,
) -> bool {
    if !plain_array_index_guard(arr, 0, false) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let Some(header) = gc_header_for_user_addr(raw_addr) else {
        return false;
    };
    unsafe {
        let flags = (*header)._reserved;
        if flags
            & (crate::gc::OBJ_FLAG_FROZEN
                | crate::gc::OBJ_FLAG_SEALED
                | crate::gc::OBJ_FLAG_NO_EXTEND)
            != 0
        {
            return false;
        }
        let arr = raw_addr as *mut ArrayHeader;
        let len = (*arr).length;
        if len > i32::MAX as u32 {
            return false;
        }
        if min_idx < 0 || i64::from(max_idx_exclusive) > i64::from(len) {
            return false;
        }
        if crate::array::rebuild_array_numeric_raw_f64_allow_holes(arr) {
            return true;
        }
        // #10718: the array-wide invariant can fail on a slot this loop never
        // touches. The clone reads only `[min_idx, max_idx_exclusive)`, so a
        // window-scoped proof is the whole requirement; it records nothing, so
        // the array-wide claim above stays the authority for everyone else.
        // The window proof does not test GC_ARRAY_ELEMENT_SHAPE (0x0800) and
        // rests on two facts: (1) the window never reaches past `length`
        // (checked above), and (2) the loop never raises `length`. A window
        // holds only numbers or holes, and a slot covered by an element-shape
        // proof holds an object, so the window cannot overlap the proven
        // prefix [0, min(length, verified_len)). If either fact changes
        // (a window past `length`, or a loop that appends), this guard must
        // test 0x0800 and refuse.
        crate::array::array_window_is_numeric_raw_f64_allow_holes(arr, min_idx, max_idx_exclusive)
    }
}

/// #9160: one-time admission for a read-only masked-index string-array loop.
/// The guarded clone performs raw boxed-slot loads, so validate the ordinary
/// array semantics that access would otherwise check on every iteration,
/// prove the complete static window in bounds, and reject any non-string slot.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_array_range_loop_guard(
    receiver: f64,
    min_idx: i32,
    max_idx_exclusive: i32,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    let arr = raw_addr as *const ArrayHeader;
    if !plain_array_index_guard(arr, 0, false) || min_idx < 0 || max_idx_exclusive < min_idx {
        return 0;
    }
    unsafe {
        let len = (*arr).length;
        if i64::from(max_idx_exclusive) > i64::from(len) {
            return 0;
        }
        let elements =
            crate::array::array_elements_ptr(raw_addr as *const ArrayHeader) as *const f64;
        for index in min_idx..max_idx_exclusive {
            let value = *elements.add(index as usize);
            let value = value.to_bits();
            // The loop reads lengths inline, which a growing string has not.
            if !crate::value::is_string_bits(value) || crate::value::is_growing_string_bits(value) {
                return 0;
            }
        }
    }
    1
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_STRING_ARRAY_RANGE_LOOP_GUARD: extern "C" fn(f64, i32, i32) -> i32 =
    js_string_array_range_loop_guard;

/// Dense-window variant of [`packed_f64_array_loop_range_guard`] for the
/// read-only masked-index range loop: identical shape/window validation, but
/// the window must additionally be hole-free (the guarded loop's inline loads
/// carry no hole check and no side exit — its multi-statement body cannot be
/// safely re-executed mid-iteration).
fn packed_f64_array_loop_range_guard_dense(
    arr: *const ArrayHeader,
    min_idx: i32,
    max_idx_exclusive: i32,
) -> bool {
    if !plain_array_index_guard(arr, 0, false) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let Some(header) = gc_header_for_user_addr(raw_addr) else {
        return false;
    };
    unsafe {
        let flags = (*header)._reserved;
        if flags
            & (crate::gc::OBJ_FLAG_FROZEN
                | crate::gc::OBJ_FLAG_SEALED
                | crate::gc::OBJ_FLAG_NO_EXTEND)
            != 0
        {
            return false;
        }
        let arr = raw_addr as *mut ArrayHeader;
        let len = (*arr).length;
        if len > i32::MAX as u32 {
            return false;
        }
        if min_idx < 0 || i64::from(max_idx_exclusive) > i64::from(len) {
            return false;
        }
        crate::array::rebuild_array_numeric_raw_f64_dense_window(arr, min_idx, max_idx_exclusive)
    }
}

/// i32 tier of [`packed_f64_array_loop_range_guard_dense`]: the window must
/// additionally hold only i32-representable integers, so the guarded loop's
/// inline loads can use a bare exact `fptosi`.
fn packed_f64_array_loop_range_guard_dense_i32(
    arr: *const ArrayHeader,
    min_idx: i32,
    max_idx_exclusive: i32,
) -> bool {
    if !packed_f64_array_loop_range_guard_dense(arr, min_idx, max_idx_exclusive) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    unsafe {
        crate::array::rebuild_array_numeric_raw_f64_dense_window_i32(
            raw_addr as *mut ArrayHeader,
            min_idx,
            max_idx_exclusive,
        )
    }
}

fn packed_f64_range_dense_guard_impl(
    site_id: u64,
    receiver: f64,
    min_idx: i32,
    max_idx_exclusive: i32,
    guard: fn(*const ArrayHeader, i32, i32) -> bool,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return guard(raw_addr as *const ArrayHeader, min_idx, max_idx_exclusive) as i32;
    }
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, None);
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: element_kind,
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        guard(raw_addr as *const ArrayHeader, min_idx, max_idx_exclusive),
    );
    if pass {
        1
    } else {
        0
    }
}

/// FFI wrapper for [`packed_f64_array_loop_range_guard_dense`] — the entry
/// guard of the read-only masked-index packed-f64 range loop (f64 tier).
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_packed_f64_range_loop_guard_dense(
    site_id: u64,
    receiver: f64,
    min_idx: i32,
    max_idx_exclusive: i32,
) -> i32 {
    packed_f64_range_dense_guard_impl(
        site_id,
        receiver,
        min_idx,
        max_idx_exclusive,
        packed_f64_array_loop_range_guard_dense,
    )
}

/// FFI wrapper for [`packed_f64_array_loop_range_guard_dense_i32`] — the i32
/// tier of the dense range-loop guard.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_packed_f64_range_loop_guard_dense_i32(
    site_id: u64,
    receiver: f64,
    min_idx: i32,
    max_idx_exclusive: i32,
) -> i32 {
    packed_f64_range_dense_guard_impl(
        site_id,
        receiver,
        min_idx,
        max_idx_exclusive,
        packed_f64_array_loop_range_guard_dense_i32,
    )
}

/// Kind codes returned by [`js_typed_feedback_masked_window_ta_kind`]. The
/// codegen tier dispatch branches on these exact values — keep in sync with
/// the masked-window TA tiers in `perry-codegen/src/stmt/loops.rs`.
pub const MASKED_WINDOW_TA_KIND_NONE: i32 = 0;
pub const MASKED_WINDOW_TA_KIND_I32: i32 = 1;
pub const MASKED_WINDOW_TA_KIND_U32: i32 = 2;
pub const MASKED_WINDOW_TA_KIND_F64: i32 = 3;

/// Masked-window typed-array probe (#6750 follow-up): classify a receiver
/// whose static type the compiler could not prove (an `any` function
/// parameter — the bcryptjs S-box shape) as a typed array whose whole static
/// index window `[min_idx, max_idx_exclusive)` is in bounds. O(1): a registry
/// lookup plus a length compare — no window scan, so re-entering a short hot
/// loop (one probe per accessed array per entry) stays cheap.
///
/// A view over a detached ArrayBuffer has `length == 0`
/// (`zero_views_of_detached_backing`), so the window check also rejects
/// detached backings. Kinds outside {Int32, Uint32, Float64} return NONE and
/// fall through to the plain-array guard tiers / the slow loop.
fn masked_window_ta_kind(addr: usize, min_idx: i32, max_idx_exclusive: i32) -> i32 {
    if min_idx < 0 {
        return MASKED_WINDOW_TA_KIND_NONE;
    }
    let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(addr) else {
        return MASKED_WINDOW_TA_KIND_NONE;
    };
    let code = match kind {
        crate::typedarray_hook_slots::KIND_INT32 => MASKED_WINDOW_TA_KIND_I32,
        crate::typedarray_hook_slots::KIND_UINT32 => MASKED_WINDOW_TA_KIND_U32,
        crate::typedarray_hook_slots::KIND_FLOAT64 => MASKED_WINDOW_TA_KIND_F64,
        _ => return MASKED_WINDOW_TA_KIND_NONE,
    };
    // A view's p+0 word is its construction length; detach, resize and
    // out-of-bounds are read from the owner, so the window must be checked
    // against the current length (0 once detached).
    let len = unsafe {
        crate::typedarray_hook_slots::element_length(
            addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
        )
    };
    if i64::from(max_idx_exclusive) > i64::from(len) {
        return MASKED_WINDOW_TA_KIND_NONE;
    }
    code
}

/// FFI wrapper for [`masked_window_ta_kind`] — the typed-array tier probe of
/// the read-only masked-index range loop. Returns the `MASKED_WINDOW_TA_KIND_*`
/// code; the codegen requires every accessed array to probe to the same
/// non-NONE code before entering the matching typed-array fast copy.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_masked_window_ta_kind(
    site_id: u64,
    receiver: f64,
    min_idx: i32,
    max_idx_exclusive: i32,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    let code = masked_window_ta_kind(raw_addr, min_idx, max_idx_exclusive);
    if typed_feedback_enabled() {
        let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, None);
        let observation = Observation {
            source: ObservationSource::Array,

            shape_id: LayoutWord(0),
            key_hash: 0,
            class_id,
            heap_type,
            aux,
            value_tag: element_kind,
        };
        guard_observe(
            site_id,
            TypedFeedbackSiteKind::ArrayElement,
            observation,
            code != MASKED_WINDOW_TA_KIND_NONE,
        );
    }
    code
}

fn packed_i32_array_loop_guard(arr: *const ArrayHeader) -> bool {
    if !packed_f64_array_loop_guard(arr) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    unsafe {
        let arr = raw_addr as *const ArrayHeader;
        let len = (*arr).length as usize;
        if len > 16_000_000 {
            return false;
        }
        let elements =
            crate::array::array_elements_ptr(raw_addr as *const ArrayHeader) as *const f64;
        for i in 0..len {
            let value = *elements.add(i);
            if !value.is_finite()
                || value.fract() != 0.0
                || value < i32::MIN as f64
                || value > i32::MAX as f64
            {
                return false;
            }
        }
    }
    true
}

fn packed_u32_array_loop_guard(arr: *const ArrayHeader) -> bool {
    if !packed_f64_array_loop_guard(arr) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    unsafe {
        let arr = raw_addr as *const ArrayHeader;
        let len = (*arr).length as usize;
        if len > 16_000_000 {
            return false;
        }
        let elements =
            crate::array::array_elements_ptr(raw_addr as *const ArrayHeader) as *const f64;
        for i in 0..len {
            let value = *elements.add(i);
            if !value.is_finite() || value.fract() != 0.0 || value < 0.0 || value > u32::MAX as f64
            {
                return false;
            }
        }
    }
    true
}

fn numeric_array_push_guard(arr: *const ArrayHeader, value: f64) -> bool {
    // #11915: the inline push stands for `Array.prototype.push`.
    if !crate::object::builtin_proto::pristine(crate::object::builtin_proto::BuiltinProto::Array) {
        return false;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let Some(header) = gc_header_for_user_addr(raw_addr) else {
        return false;
    };
    unsafe {
        if crate::gc_type_is_not_array!((*header).obj_type)
            || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return false;
        }
        let arr = raw_addr as *const ArrayHeader;
        let len = (*arr).length;
        let cap = (*arr).capacity;
        let flags = (*header)._reserved;
        if flags
            & (crate::gc::OBJ_FLAG_FROZEN
                | crate::gc::OBJ_FLAG_SEALED
                | crate::gc::OBJ_FLAG_NO_EXTEND)
            != 0
            || crate::array::array_has_element_descriptors_resolved(arr)
        {
            return false;
        }
        // A non-writable `length` is reachable only through a descriptor
        // write, which makes `length` a non-writable key of the array's named
        // layout (`array::array_has_element_descriptors`, the shared
        // "index-accessor / non-writable-length / sparse-index" fact). The test
        // above has already returned `false` for any such receiver, so by this
        // point the array provably has no descriptors and its `length` is
        // provably writable. `array::push_pop::array_length_is_non_writable`
        // encodes the same implication the other way round, short-circuiting on
        // the flag before it will look a descriptor up at all.
        //
        // A descriptor lookup here would therefore be redundant and not cheap: a string-keyed probe
        // on EVERY push (the single heaviest frame, 16.5% of all samples, in a
        // `for (…) { a.push(v); a.pop(); }` loop).
        len <= 16_000_000
            && cap <= 16_000_000
            && len < cap
            && is_numeric_value_bits(value.to_bits())
            && crate::array::js_array_is_numeric_f64_layout_resolved(arr) != 0
    }
}

fn object_key_matches_field(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    field_index: u32,
) -> bool {
    if !valid_string_key(key) {
        return false;
    }
    let object_addr = normalize_raw_object_addr(obj as u64);
    let (shape_id, _, heap_type) = object_shape(object_addr);
    if crate::gc_type_is_not_object!(heap_type as u8) || shape_id == LayoutWord(0) {
        return false;
    }
    unsafe {
        let obj = object_addr as *mut ObjectHeader;
        // A layout slot of an object with an overflow may hold a deleted
        // key's hole; the layout alone proves no field (object model step 4).
        if crate::object::overflow::has_overflow(obj) {
            return false;
        }
        let Some(descriptor) = crate::object::shapes::object_shape_descriptor(obj) else {
            return false;
        };
        if field_index >= descriptor.live_inline_slot_count
            || field_index >= descriptor.logical_key_count
        {
            return false;
        }
        let keys = descriptor.keys as usize as *const ArrayHeader;
        if keys.is_null() {
            return false;
        }
        if !plain_array_index_guard(keys, field_index, true) {
            return false;
        }
        let stored = crate::array::js_array_get(keys, field_index);
        stored.is_string()
            && !stored.as_string_ptr().is_null()
            && crate::string::js_string_equals(key, stored.as_string_ptr()) != 0
    }
}
fn observe_array(site_id: u64, arr: *const ArrayHeader, index: u32) {
    // #5094: recording-only helper. When typed-feedback is off (the default),
    // `observe` records nothing, so the whole body is dead work — and
    // `classify_array` walks the per-object pointer-slot layout, which is O(len)
    // for a downgraded (SIDE_MASK) array. This ran per `arr[i] = v` on a
    // heterogeneous array (via `js_typed_feedback_array_set_index_or_string` and
    // the polymorphic / string-key set wrappers), making the write loop
    // quadratic. Bail before the walk, matching every other recording path.
    if !typed_feedback_enabled() {
        return;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, Some(index));
    observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        Observation {
            source: ObservationSource::Array,

            shape_id: LayoutWord(0),
            key_hash: 0,
            class_id,
            heap_type,
            aux,
            value_tag: element_kind,
        },
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_array_get_f64(
    site_id: u64,
    arr: *const ArrayHeader,
    index: u32,
) -> f64 {
    // #5094: when typed-feedback recording is off (the default — `guard_observe`
    // early-returns with no side effect), the whole classify/observe block is
    // dead work. `classify_array` walks the per-object pointer-slot layout
    // (`array_layout_kind` → `layout_visit_pointer_slots`), which is O(len) for a
    // downgraded (SIDE_MASK) array — so this ran per element and made
    // `arr[i]` on a heterogeneous array quadratic. Mirror the gate the sibling
    // guard wrappers already carry (`plain_array_index_get_guard_impl`) and take
    // the underlying array op directly.
    if !typed_feedback_enabled() {
        return crate::array::js_array_get_f64(arr, index);
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, Some(index));
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: element_kind,
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        plain_array_index_guard(arr, index, true),
    );
    if !pass {
        record_fallback_call(site_id);
    }
    crate::array::js_array_get_f64(arr, index)
}

#[unsafe(no_mangle)]
// i32-index guard (see `js_typed_feedback_numeric_array_index_get_guard`).
pub extern "C" fn js_typed_feedback_plain_array_index_get_guard(
    site_id: u64,
    receiver: f64,
    index: i32,
    require_in_bounds: i32,
) -> i32 {
    plain_array_index_get_guard_impl(site_id, receiver, true, index, require_in_bounds)
}

#[inline]
fn plain_array_index_get_guard_impl(
    site_id: u64,
    receiver: f64,
    index_is_plain: bool,
    index: i32,
    require_in_bounds: i32,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return (index_is_plain
            && index >= 0
            && plain_array_index_guard(
                raw_addr as *const ArrayHeader,
                index as u32,
                require_in_bounds != 0,
            )) as i32;
    }
    let observed_index = if index >= 0 { index as u32 } else { u32::MAX };
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, Some(observed_index));
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: element_kind,
    };
    let contract_valid = index_is_plain
        && index >= 0
        && plain_array_index_guard(
            raw_addr as *const ArrayHeader,
            index as u32,
            require_in_bounds != 0,
        );
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        contract_valid,
    );
    if pass {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
// The index is always statically proven to be a non-negative `i32` at every
// emit site (see `lower_guarded_array_index_get`), so the guard takes the i32
// index directly — no `f64` index and no `is_plain_number` check (it would be
// tautological) — keeping the int→fp conversion out of the numeric loop's hot
// region. The boxed fallback materializes the `f64` index lazily in its cold
// block.
pub extern "C" fn js_typed_feedback_numeric_array_index_get_guard(
    site_id: u64,
    receiver: f64,
    index: i32,
    require_in_bounds: i32,
) -> i32 {
    numeric_array_index_get_guard_impl(site_id, receiver, true, index, require_in_bounds)
}

#[inline]
fn numeric_array_index_get_guard_impl(
    site_id: u64,
    receiver: f64,
    index_is_plain: bool,
    index: i32,
    require_in_bounds: i32,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return (index_is_plain
            && index >= 0
            && numeric_array_index_guard(
                raw_addr as *const ArrayHeader,
                index as u32,
                require_in_bounds != 0,
            )) as i32;
    }
    let observed_index = if index >= 0 { index as u32 } else { u32::MAX };
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, Some(observed_index));
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: element_kind,
    };
    let contract_valid = index_is_plain
        && index >= 0
        && numeric_array_index_guard(
            raw_addr as *const ArrayHeader,
            index as u32,
            require_in_bounds != 0,
        );
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        contract_valid,
    );
    if pass {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_packed_f64_array_loop_guard(
    site_id: u64,
    receiver: f64,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return packed_f64_array_loop_guard(raw_addr as *const ArrayHeader) as i32;
    }
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, None);
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: element_kind,
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        packed_f64_array_loop_guard(raw_addr as *const ArrayHeader),
    );
    if pass {
        1
    } else {
        0
    }
}

/// #6011: FFI wrapper for the packed-f64 range-loop guard. `min_idx` /
/// `max_idx_exclusive` are the smallest and one-past-largest indices the
/// candidate fast loop can touch (loop start + smallest offset, loop bound +
/// largest offset), both precomputed as i32 by codegen.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_packed_f64_range_loop_guard(
    site_id: u64,
    receiver: f64,
    min_idx: i32,
    max_idx_exclusive: i32,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return packed_f64_array_loop_range_guard(
            raw_addr as *const ArrayHeader,
            min_idx,
            max_idx_exclusive,
        ) as i32;
    }
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, None);
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: element_kind,
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        packed_f64_array_loop_range_guard(
            raw_addr as *const ArrayHeader,
            min_idx,
            max_idx_exclusive,
        ),
    );
    if pass {
        1
    } else {
        0
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_FEEDBACK_PACKED_F64_RANGE_LOOP_GUARD: extern "C" fn(
    u64,
    f64,
    i32,
    i32,
) -> i32 = js_typed_feedback_packed_f64_range_loop_guard;

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_packed_i32_array_loop_guard(
    site_id: u64,
    receiver: f64,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return packed_i32_array_loop_guard(raw_addr as *const ArrayHeader) as i32;
    }
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, None);
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: element_kind,
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        packed_i32_array_loop_guard(raw_addr as *const ArrayHeader),
    );
    if pass {
        1
    } else {
        0
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_FEEDBACK_PACKED_I32_ARRAY_LOOP_GUARD: extern "C" fn(u64, f64) -> i32 =
    js_typed_feedback_packed_i32_array_loop_guard;

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_packed_u32_array_loop_guard(
    site_id: u64,
    receiver: f64,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return packed_u32_array_loop_guard(raw_addr as *const ArrayHeader) as i32;
    }
    let (class_id, heap_type, aux, element_kind) = classify_array(raw_addr, None);
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: element_kind,
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        packed_u32_array_loop_guard(raw_addr as *const ArrayHeader),
    );
    if pass {
        1
    } else {
        0
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_FEEDBACK_PACKED_U32_ARRAY_LOOP_GUARD: extern "C" fn(u64, f64) -> i32 =
    js_typed_feedback_packed_u32_array_loop_guard;

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_array_index_get_fallback_boxed(
    site_id: u64,
    receiver: f64,
    index: f64,
) -> f64 {
    record_fallback_call(site_id);

    let receiver_value = crate::value::JSValue::from_bits(receiver.to_bits());
    if receiver_value.is_string() || receiver_value.is_short_string() {
        return crate::value::js_dyn_index_get(receiver, index);
    }
    // #11875: a Proxy held in a `T[]`-annotated binding fails the inline
    // array guard and lands here as a pointer-tagged proxy id, which
    // `is_valid_obj_ptr` below rejects (every read answered `undefined`).
    // Its element read is the proxy's `[[Get]]`.
    if receiver_value.is_pointer() {
        if let Some(proxy) =
            crate::array::array_ptr_as_proxy(receiver.to_bits() as *const ArrayHeader)
        {
            return crate::proxy_hooks::proxy_get(proxy, index);
        }
    }
    if receiver_value.is_handle() {
        return f64::from_bits(TAG_UNDEFINED);
    }

    let raw_addr = value_object_addr(receiver);
    if raw_addr == 0 {
        // A null / undefined receiver behind an Array annotation: node's
        // TypeError (RequireObjectCoercible), never `undefined`.
        if matches!(receiver.to_bits(), TAG_NULL | TAG_UNDEFINED) {
            return crate::value::js_dyn_index_get(receiver, index);
        }
        return f64::from_bits(TAG_UNDEFINED);
    }

    // #8876: an object-backed `class X extends Array` instance carries
    // `GC_TYPE_OBJECT`, so the guarded element tier rejects it and every
    // canonical index on such a receiver lands here. Answer the proven dense
    // subclass read first — the registry probes below cannot classify it, and
    // the `GC_TYPE_OBJECT` arm stringifies the index into a by-name lookup
    // (wolf-ecs `packed[sparse[x]]` on an `Archetype` paid `from_utf8` +
    // string allocation per read). A receiver without a dense proof keeps the
    // established path.
    if let Some(index) = finite_nonnegative_u32_index(index) {
        if let Some(value) = crate::array::array_subclass_fast_index_get(receiver, index) {
            return value;
        }
    }

    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw_addr).is_some() {
        return crate::typedarray_hook_slots::js_typed_array_index_get_dynamic(
            raw_addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
            index,
        );
    }

    // #8149: `ArrayBuffer` / `SharedArrayBuffer` / `DataView` are registered
    // buffers with NO integer-indexed own properties — node answers `undefined`
    // for `dv[0]`. Asked ABOVE the byte arm, which answers unconditionally.
    if crate::buffer::is_registered_buffer(raw_addr)
        && crate::buffer::is_non_indexed_buffer_view(raw_addr)
    {
        if let Some(key) = crate::buffer::canonical_index_key(index) {
            return crate::buffer::buffer_read_own_prop(raw_addr, &key)
                .unwrap_or_else(|| crate::buffer::buffer_inherited_get(raw_addr, &key));
        }
    }
    if crate::buffer::is_registered_buffer(raw_addr) {
        let Some(index) = finite_nonnegative_i32_index(index) else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        let buf = raw_addr as *const crate::buffer::BufferHeader;
        let len = unsafe { crate::buffer::store::raw_length(buf as usize) };
        if (index as u32) >= len {
            return f64::from_bits(TAG_UNDEFINED);
        }
        return crate::buffer::js_buffer_get(buf, index) as f64;
    }

    // A Map/Set is no element vector: the ordinary keyed [[Get]].
    if crate::set::is_registered_set(raw_addr) || crate::map::is_registered_map(raw_addr) {
        return crate::value::js_dyn_index_get(receiver, index);
    }

    if !crate::object::is_valid_obj_ptr(raw_addr as *const u8) {
        return f64::from_bits(TAG_UNDEFINED);
    }

    unsafe {
        let gc_header =
            (raw_addr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        match (*gc_header).obj_type {
            crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY => {
                // Fast path: a plain non-negative integer double indexes
                // element storage directly.
                if is_plain_number_bits(index.to_bits())
                    && index >= 0.0
                    && index.fract() == 0.0
                    && index < u32::MAX as f64
                {
                    return crate::array::js_array_get_f64(
                        raw_addr as *const ArrayHeader,
                        index as u32,
                    );
                }
                // Everything else — a string key ("1" canonical index, or a
                // "foo" / "-1" expando), or a negative / fractional / non-finite
                // number — coerces to a property key and dispatches through the
                // full array getter, which routes canonical indices to element
                // storage and otherwise consults named props, `length`, and the
                // Array prototype.
                let key_ptr = index_value_to_property_key(index);
                crate::object::js_object_get_field_by_name_f64(
                    raw_addr as *const ObjectHeader,
                    key_ptr,
                )
            }
            crate::gc_object_type_pat!() | crate::gc::GC_TYPE_CLOSURE => {
                let key_ptr = index_value_to_property_key(index);
                crate::object::js_object_get_field_by_name_f64(
                    raw_addr as *const ObjectHeader,
                    key_ptr,
                )
            }
            // Any other object behind a `T[]` site (a Date, a Promise, an
            // Error, a RegExp, ...): its ordinary [[Get]] of the key.
            _ => crate::value::js_dyn_index_get(
                crate::value::js_nanbox_pointer(raw_addr as i64),
                index,
            ),
        }
    }
}

fn index_value_to_property_key(index: f64) -> *const crate::StringHeader {
    let bits = index.to_bits();
    if crate::value::is_string_bits(bits) {
        return crate::value::js_get_string_pointer_unified(index) as *const crate::StringHeader;
    }

    let key = if index.is_nan() {
        "NaN".to_string()
    } else if index.is_infinite() {
        if index.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        }
    } else {
        let int_index = index as i32;
        if index == int_index as f64 {
            int_index.to_string()
        } else {
            format!("{}", index)
        }
    };
    crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_array_set_f64(
    site_id: u64,
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) {
    // #5094: skip the dead classify/observe block when recording is off (see
    // `js_typed_feedback_array_get_f64`). The tail array op is the only
    // observable effect in that case.
    if !typed_feedback_enabled() {
        crate::array::js_array_set_f64(arr, index, value);
        return;
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let (class_id, heap_type, aux, _element_kind) = classify_array(raw_addr, Some(index));
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: stable_value_kind(value.to_bits()),
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        plain_array_index_guard(arr, index, true),
    );
    if !pass {
        record_fallback_call(site_id);
    }
    crate::array::js_array_set_f64(arr, index, value);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_array_set_f64_extend(
    site_id: u64,
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) -> *mut ArrayHeader {
    // #5094: skip the dead classify/observe block when recording is off (see
    // `js_typed_feedback_array_get_f64`). Preserve the strict extend semantics
    // documented below by routing straight to the same tail op.
    if !typed_feedback_enabled() {
        return crate::array::js_array_set_f64_extend_strict(arr, index, value);
    }
    let raw_addr = normalize_raw_object_addr(arr as u64);
    let (class_id, heap_type, aux, _element_kind) = classify_array(raw_addr, Some(index));
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: stable_value_kind(value.to_bits()),
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        plain_array_index_guard(arr, index, false),
    );
    if !pass {
        record_fallback_call(site_id);
    }
    // This wrapper is only emitted for the source-level `arr[i] = v` assignment,
    // so it carries strict `Set`-with-`Throw` semantics: a frozen array's element
    // is non-writable and a non-extensible array rejects a new index → TypeError.
    crate::array::js_array_set_f64_extend_strict(arr, index, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_plain_array_index_set_guard(
    site_id: u64,
    receiver: f64,
    index: i32,
    value: f64,
    require_in_bounds: i32,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return (index >= 0
            && plain_array_index_set_guard(
                raw_addr as *const ArrayHeader,
                index as u32,
                require_in_bounds != 0,
            )) as i32;
    }
    let observed_index = if index >= 0 { index as u32 } else { u32::MAX };
    let (class_id, heap_type, aux, _element_kind) = classify_array(raw_addr, Some(observed_index));
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: stable_value_kind(value.to_bits()),
    };
    let contract_valid = index >= 0
        && plain_array_index_set_guard(
            raw_addr as *const ArrayHeader,
            index as u32,
            require_in_bounds != 0,
        );
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        contract_valid,
    );
    if pass {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_numeric_array_index_set_guard(
    site_id: u64,
    receiver: f64,
    index: i32,
    value: f64,
    require_in_bounds: i32,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    if !typed_feedback_enabled() {
        return (index >= 0
            && is_numeric_value_bits(value.to_bits())
            && numeric_array_index_set_guard(
                raw_addr as *const ArrayHeader,
                index as u32,
                require_in_bounds != 0,
            )) as i32;
    }
    let observed_index = if index >= 0 { index as u32 } else { u32::MAX };
    let (class_id, heap_type, aux, _element_kind) = classify_array(raw_addr, Some(observed_index));
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: stable_value_kind(value.to_bits()),
    };
    let contract_valid = index >= 0
        && is_numeric_value_bits(value.to_bits())
        && numeric_array_index_set_guard(
            raw_addr as *const ArrayHeader,
            index as u32,
            require_in_bounds != 0,
        );
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        contract_valid,
    );
    if pass {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_numeric_array_push_guard(
    site_id: u64,
    receiver: f64,
    value: f64,
) -> i32 {
    let raw_addr = value_object_addr(receiver);
    // #5094's gate, which this guard never got. With recording off (the
    // default) `guard_observe` hands back `contract_valid` untouched, so the
    // push index lookup, the `classify_array` walk and the observation are all
    // dead work on every `a.push(v)`. Every sibling array guard already gates
    // here; this one was the last hot one that did not.
    if !typed_feedback_enabled() {
        return numeric_array_push_guard(raw_addr as *const ArrayHeader, value) as i32;
    }
    let push_index = match gc_header_for_user_addr(raw_addr) {
        Some(header) if unsafe { crate::gc_type_is_array!((*header).obj_type) } => unsafe {
            (*(raw_addr as *const ArrayHeader)).length
        },
        _ => u32::MAX,
    };
    let (class_id, heap_type, aux, _element_kind) = classify_array(raw_addr, Some(push_index));
    let observation = Observation {
        source: ObservationSource::Array,

        shape_id: LayoutWord(0),
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: stable_value_kind(value.to_bits()),
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::ArrayElement,
        observation,
        numeric_array_push_guard(raw_addr as *const ArrayHeader, value),
    );
    if pass {
        1
    } else {
        0
    }
}

/// `null[k] = v` / `undefined[k] = v`: the TypeError of `PutValue`'s
/// `ToObject` (node: "Cannot set properties of null").
#[cold]
#[inline(never)]
fn throw_nullish_index_set(receiver: f64) -> ! {
    let what = if receiver.to_bits() == crate::value::TAG_NULL {
        "null"
    } else {
        "undefined"
    };
    crate::collection_iter::throw_type_error(&format!("Cannot set properties of {what}"))
}

/// Cold continuation of a source-level `arr[index] = value` after the inline
/// guard declines the receiver.
///
/// `strict` is the assignment's own `Throw` flag (ES2024 §6.2.5.7): codegen
/// passes `1` from strict code and `0` from sloppy code. #9394: this helper
/// used the strict element entry unconditionally, so a rejected write (frozen
/// array, non-writable own or inherited index, non-extensible receiver) threw
/// a TypeError in sloppy code where Node is silent — the guard declines
/// exactly those shapes, so every one of them arrived here.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_array_index_set_fallback_boxed(
    site_id: u64,
    receiver: f64,
    index: f64,
    value: f64,
    strict: i32,
) -> f64 {
    record_fallback_call(site_id);

    // #11891: a Proxy held in a `T[]`-annotated binding reaches this cold
    // continuation as a pointer-tagged handle-band id. A declared element
    // type is only a hint, so perform the proxy's [[Set]] before attempting
    // any heap-object classification. `js_put_value_set` carries the
    // assignment's Throw flag, including the strict falsy-trap TypeError.
    if let Some(proxy) =
        crate::array::array_ptr_as_proxy(pointer_payload(receiver) as *const ArrayHeader)
    {
        crate::proxy::js_put_value_set(proxy, index, value, proxy, strict);
        return receiver;
    }

    let raw_addr = value_object_addr(receiver);
    if raw_addr == 0 {
        // A null / undefined receiver behind an Array annotation: `PutValue`
        // throws node's TypeError (ToObject), in sloppy code too.
        if matches!(receiver.to_bits(), TAG_NULL | TAG_UNDEFINED) {
            throw_nullish_index_set(receiver);
        }
        return index_set_on_other_kind(receiver, index, value, strict);
    }

    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw_addr).is_some() {
        crate::typedarray_hook_slots::js_typed_array_index_set_dynamic(
            raw_addr as *mut crate::typedarray_hook_slots::TypedArrayHeader,
            index,
            value,
        );
        return receiver;
    }

    // #8149: an index store on an `ArrayBuffer` / `SharedArrayBuffer` /
    // `DataView` creates an ordinary own property, it does not write a byte.
    if crate::buffer::is_registered_buffer(raw_addr)
        && crate::buffer::is_non_indexed_buffer_view(raw_addr)
    {
        if let Some(key) = crate::buffer::canonical_index_key(index) {
            crate::buffer::buffer_set_own_prop(raw_addr, &key, value);
            return receiver;
        }
    }
    if crate::buffer::is_registered_buffer(raw_addr) {
        if let Some(index) = finite_nonnegative_i32_index(index) {
            crate::buffer::js_buffer_set_value(
                raw_addr as *mut crate::buffer::BufferHeader,
                index,
                value,
            );
        } else if !crate::value::JSValue::from_bits(index.to_bits()).is_number()
            && crate::typedarray_props::is_typed_array_owner(raw_addr)
        {
            // A non-number can name an inherited setter, including
            // "undefined" from an out-of-bounds element read.
            let view = crate::value::js_nanbox_pointer(raw_addr as i64);
            crate::proxy::js_put_value_set(view, index, value, view, strict);
        }
        return receiver;
    }

    if !crate::object::is_valid_obj_ptr(raw_addr as *const u8) {
        return receiver;
    }

    unsafe {
        let gc_header =
            (raw_addr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        match (*gc_header).obj_type {
            crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY => {
                // #9220: the inherited-descriptor walk must run in BOTH
                // modes — a prototype setter fires on a sloppy assignment
                // too; skipping it would silently replace an inherited setter /
                // non-writable index with a new own element. #9394: only the
                // REJECTION is strictness-dependent, so carry the
                // assignment's own `Throw` rather than forcing `true`.
                let new_arr = crate::array::js_array_set_index_or_string_with_strictness(
                    raw_addr as *mut ArrayHeader,
                    index,
                    value,
                    strict != 0,
                );
                crate::value::js_nanbox_pointer(new_arr as i64)
            }
            crate::gc_object_type_pat!() | crate::gc::GC_TYPE_CLOSURE => {
                // #6935: `js_jsvalue_to_string` on an object index runs a user
                // `toString` / `valueOf` (and allocates for every primitive
                // one), so it can trigger a GC that **evacuates**. The receiver
                // `raw_addr` and the `value` being stored were raw Rust locals
                // across it — a stale receiver dropped the write onto a
                // forwarding stub and a stale `value` planted a dangling
                // pointer inside a live object.
                let scope = crate::gc::RuntimeHandleScope::new();
                let recv = scope.root_raw_mut_ptr(raw_addr as *mut ObjectHeader);
                let value_handle = scope.root_nanbox_f64(value);
                let receiver_handle = scope.root_nanbox_u64(receiver.to_bits());
                let key_ptr = crate::value::js_jsvalue_to_string(index);
                if !key_ptr.is_null() {
                    crate::object::js_object_set_field_by_name(
                        recv.get_raw_mut_ptr::<ObjectHeader>(),
                        key_ptr,
                        value_handle.get_nanbox_f64(),
                    );
                    // #7574: this is the arm a `T[]`-annotated binding holding a
                    // `class X extends Array` instance reaches — the inline and
                    // out-of-line index-set guards both reject a non-
                    // `GC_TYPE_ARRAY` receiver and land here. The instance is a
                    // real Array in JavaScript, so `sub[3] = v` must leave
                    // `length == 4`; the plain-object store above never touches
                    // it. Cheap no-op for every other object receiver.
                    let key_value =
                        f64::from_bits(crate::value::js_nanbox_string(key_ptr as i64).to_bits());
                    crate::array::note_array_subclass_index_write(
                        f64::from_bits(receiver_handle.get_nanbox_u64()),
                        key_value,
                    );
                }
                f64::from_bits(receiver_handle.get_nanbox_u64())
            }
            // Any other object behind a `T[]` site (a Date, a Map, a Promise,
            // an Error, a RegExp, ...): its ordinary [[Set]] of the key, with
            // the assignment's own `Throw` flag. The store was dropped.
            _ => {
                let target = crate::value::js_nanbox_pointer(raw_addr as i64);
                crate::proxy::js_put_value_set(target, index, value, target, strict);
                receiver
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_observe_array_element(
    site_id: u64,
    arr: *const ArrayHeader,
    index: u32,
) {
    observe_array(site_id, arr, index);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_array_set_string_key(
    site_id: u64,
    receiver: f64,
    key: *const crate::StringHeader,
    value: f64,
) {
    // An object goes by its address; a class and a native handle keep the
    // word the by-name setter knows them by. Any other kind holds no property.
    let bits = receiver.to_bits();
    let arr = match pointer_payload(receiver) {
        0 if crate::JSValue::from_bits(bits).is_handle()
            || crate::object::class_value::class_ref_word(bits).is_some() =>
        {
            bits as *mut ArrayHeader
        }
        0 => {
            index_set_on_other_kind(
                receiver,
                crate::value::js_nanbox_string(key as i64),
                value,
                0,
            );
            return;
        }
        addr => addr as *mut ArrayHeader,
    };
    // Class constructor/prototype references are not arrays. Skip array
    // shape observation and use the class-aware string-key setter.
    if crate::object::class_value::class_ref_ptr_word(arr as u64).is_some() {
        crate::array::js_array_set_string_key(arr, key, value);
        return;
    }
    observe_array(site_id, arr, u32::MAX);
    record_guard_fail(site_id);
    record_fallback_call(site_id);
    crate::array::js_array_set_string_key(arr, key, value);
}

/// Assignment-site wrapper for `arr[<runtime key>] = value`. `strict` is the
/// assignment's own `Throw` flag (#9394). `receiver` is the whole value, since
/// an array type is only a hint; the result is what the binding holds after
/// the store: the live head of an array, else the receiver itself.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_array_set_index_or_string(
    site_id: u64,
    receiver: f64,
    idx: f64,
    value: f64,
    strict: i32,
) -> f64 {
    let arr = pointer_payload(receiver) as *mut ArrayHeader;
    if arr.is_null() {
        return index_set_on_other_kind(receiver, idx, value, strict);
    }
    // #5094 for the assignment site: with recording off (the default) every
    // helper below early-returns, but the index conversion and two
    // out-of-line calls to reach those returns were 1.5% of an ECS frame on
    // `column[index] = record`. One flag test, then the store.
    if typed_feedback_enabled() {
        let index = finite_nonnegative_u32_index(idx).unwrap_or(u32::MAX);
        observe_array(site_id, arr, index);
        if index == u32::MAX {
            record_guard_fail(site_id);
            record_fallback_call(site_id);
        } else {
            record_guard_pass(site_id);
        }
    }
    // Assignment-site wrapper → spec `Set` with the reference's own `Throw`:
    // a frozen / non-extensible array element write throws a TypeError in
    // strict code and is a silent no-op in sloppy code.
    let head =
        crate::array::js_array_set_index_or_string_with_strictness(arr, idx, value, strict != 0);
    crate::value::js_nanbox_pointer(head as i64)
}

/// `receiver[idx] = value` where the receiver of an array site is no object.
#[cold]
#[inline(never)]
fn index_set_on_other_kind(receiver: f64, idx: f64, value: f64, strict: i32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    crate::value::js_dyn_index_set_strict(receiver.get_nanbox_f64(), idx, value, strict);
    receiver.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_object_set_index_polymorphic(
    site_id: u64,
    receiver: f64,
    idx: f64,
    value: f64,
) {
    let obj_handle = pointer_payload(receiver) as i64;
    if obj_handle == 0 {
        index_set_on_other_kind(receiver, idx, value, 0);
        return;
    }
    // #5094's gate, which the property wrappers never got. Typed-feedback
    // recording is OFF by default, and `guard_observe` / `record_fallback_call`
    // both early-return in that mode — but the caller has already built the
    // whole `Observation` to hand them, hashing the key and resolving the
    // receiver's shape. On an isolated property-read loop that dead work was
    // 10% of self time. Take the underlying op directly, exactly as the array
    // index wrappers already do.
    if !typed_feedback_enabled() {
        crate::object::js_object_set_index_polymorphic(obj_handle, idx, value);
        return;
    }
    let index = finite_nonnegative_u32_index(idx).unwrap_or(u32::MAX);
    observe_array(site_id, obj_handle as *const ArrayHeader, index);
    record_guard_fail(site_id);
    record_fallback_call(site_id);
    crate::object::js_object_set_index_polymorphic(obj_handle, idx, value);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_object_set_unboxed_f64_field(
    site_id: u64,
    obj: *mut ObjectHeader,
    field_index: u32,
    key: *const crate::StringHeader,
    value: f64,
) {
    // #5094's gate. `object_shape` resolves the receiver's shape and `key_hash`
    // hashes the key purely to fill an `Observation` that `guard_observe`
    // discards while recording is off.
    if !typed_feedback_enabled() {
        if object_key_matches_field(obj, key, field_index) && is_plain_number_bits(value.to_bits())
        {
            crate::object::js_object_set_field(obj, field_index, crate::JSValue::number(value));
        } else {
            crate::object::js_object_set_field_by_name(obj, key, value);
        }
        return;
    }
    let object_addr = normalize_raw_object_addr(obj as u64);
    let (shape_id, class_id, gc_type) = object_shape(object_addr);
    let observation = Observation {
        source: ObservationSource::NumericWrite,
        shape_id,
        key_hash: key_hash(key),
        class_id,
        heap_type: gc_type,
        aux: field_index as u64,
        value_tag: stable_value_kind(value.to_bits()),
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::NumericFieldWrite,
        observation,
        object_key_matches_field(obj, key, field_index) && is_plain_number_bits(value.to_bits()),
    );
    if pass {
        // The `js_object_set_unboxed_f64_field` prototype setter this wrapper
        // once used was deleted (Phase 4b cleanup) — its store path was
        // bit-identical to the plain indexed setter. The symbol name stays
        // (it is a `check_runtime_symbols.sh` sentinel and part of the #854
        // typed-feedback foundation); only the fast path changed.
        crate::object::js_object_set_field(obj, field_index, crate::JSValue::number(value));
    } else {
        record_fallback_call(site_id);
        crate::object::js_object_set_field_by_name(obj, key, value);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_observe_helper_return(site_id: u64, value: f64) -> f64 {
    // #5094's gate. The contract is unconditionally valid here, so with
    // recording off this wrapper is the identity function and `helper_return_facts`
    // (which resolves a shape for a pointer payload) is pure dead work.
    if !typed_feedback_enabled() {
        return value;
    }
    let bits = value.to_bits();
    let (shape_id, class_id, heap_type, aux, value_kind) = helper_return_facts(bits);
    let observation = Observation {
        source: ObservationSource::HelperReturn,
        shape_id,
        key_hash: 0,
        class_id,
        heap_type,
        aux,
        value_tag: value_kind,
    };
    let pass = guard_observe(
        site_id,
        TypedFeedbackSiteKind::HelperReturn,
        observation,
        true,
    );
    if !pass {
        record_fallback_call(site_id);
    }
    value
}
pub(crate) fn invalidate_method_change(class_id: u32) {
    let mut reg = registry();
    reg.method_invalidations = reg.method_invalidations.saturating_add(1);
    for site in reg.sites.values_mut() {
        if site.metadata.kind == TypedFeedbackSiteKind::MethodCall
            && site
                .observations
                .iter()
                .any(|obs| class_id == 0 || obs.class_id == class_id)
        {
            site.method_invalidations = site.method_invalidations.saturating_add(1);
        }
    }
}

/// Upper bound on the cumulative `O(sites)` scan work spent across all
/// [`invalidate_representation_change`] calls. A large object/array built
/// incrementally (a startup spread that sets thousands of properties) triggers
/// a representation-invalidation scan on *every* layout transition; with a big
/// feedback registry that becomes `O(N²)` and effectively hangs the process.
/// The scan only updates per-site deopt counters, and every speculative site
/// re-guards its representation at runtime (`js_typed_feedback_record_guard_*`),
/// so once the estimated total scan work exceeds this budget the scan can be
/// skipped without affecting correctness — churny sites simply deopt less
/// eagerly while their runtime guards still catch any representation mismatch.
const REPRESENTATION_INVALIDATION_SCAN_BUDGET: u64 = 50_000_000;

pub(crate) fn invalidate_representation_change(obj_addr: usize) {
    invalidate_representation_change_when(obj_addr, typed_feedback_enabled());
}

fn invalidate_representation_change_when(obj_addr: usize, feedback_on: bool) {
    // Both counters this bumps are read only by the typed-feedback trace, and
    // every site this could credit is recorded only while feedback is on. Off
    // (every production run), taking the registry lock to learn that cost a
    // key-add on a typed-layout receiver ~250 instructions: the lock, the
    // GC-root lock depth, and the deferred-collection flush on its release.
    if obj_addr == 0 || !feedback_on {
        return;
    }
    let mut reg = registry();
    reg.representation_invalidations = reg.representation_invalidations.saturating_add(1);
    // Nothing observed: no site can be affected, so the receiver's shape is
    // not needed. Every key-add on a typed-layout receiver (an object literal,
    // even `{}`) retires its layout record through here, and resolving the
    // shape first cost more than the store itself (~8% of a key-add loop).
    if reg.sites.is_empty() {
        return;
    }
    let (shape_id, class_id, heap_type) = object_shape(obj_addr);
    // `representation_invalidations * sites` upper-bounds the cumulative scan
    // work; past the budget, skip the scan (see the const docs above).
    if reg
        .representation_invalidations
        .saturating_mul(reg.sites.len() as u64)
        > REPRESENTATION_INVALIDATION_SCAN_BUDGET
    {
        return;
    }
    for site in reg.sites.values_mut() {
        if site
            .observations
            .iter()
            .any(|obs| obs.affected_by_representation_change(shape_id, class_id, heap_type))
        {
            site.representation_invalidations = site.representation_invalidations.saturating_add(1);
        }
    }
}
#[cfg(test)]
pub(crate) fn reset_typed_feedback_for_tests() {
    TRACE_DUMPED.store(false, Ordering::Release);
    let mut reg = registry();
    *reg = TypedFeedbackRegistry::default();
}

#[cfg(test)]
#[path = "typed_feedback/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "typed_feedback/leaf_lock_test_hooks.rs"]
pub(crate) mod leaf_lock_test_hooks;
