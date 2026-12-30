//! #10593: the inline array-index guards' "no inherited index can intercept
//! this access" test.
//!
//! An element access may take a raw-slot fast path only while no prototype
//! on the receiver's chain can carry an indexed property. Two facts decide
//! that, and every guard needs both:
//!
//! * the process-wide byte `PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED`: an index
//!   installed on `Array.prototype` / `Object.prototype`, or a retargeted
//!   `Array.prototype` — changes to the DEFAULT chain every array shares;
//! * the receiver's own `GC_ARRAY_CUSTOM_PROTO` bit (perry-runtime
//!   `gc/types.rs`): `Object.setPrototypeOf(thisArray, p)`.
//!
//! The second is a separate fact: folding it into the first would let one retargeted array
//! stand every array's fast path down for the whole process (33x whole-program on the
//! issue's fixture).

use crate::block::LlBlock;
use crate::types::{I1, I8, I16};

/// GUARDS1 class 2: the program's array chain facts
/// ([`set_program_array_chain_facts`]); bit [`INDEX_CHAIN_LOCKED`] and bit
/// [`METHODS_UNWRITTEN`]. 0 (no facts: unit tests, facts-off builds) keeps
/// every test.
static ARRAY_CHAIN_FACTS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// No compiled program sets the index bit for a receiver an inline guard
/// admits: an index add on `%Array.prototype%`/`%Object.prototype%` and a
/// program relink of either throws under DEC 250 (perry-abi `lock::refuses`:
/// `Index`+`Add` on an index-locked holder, every `Relink`), and a relinked
/// array (a lazy JSON array included) carries its own
/// `GC_ARRAY_CUSTOM_PROTO` bit, which the guards keep testing.
const INDEX_CHAIN_LOCKED: u8 = 1;
/// Compiled code never modifies `%Array.prototype%`/`%Object.prototype%`
/// (wpfacts `array_methods_written`) and no interpreted code runs: the
/// runtime's `ARRAY_METHODS_MODIFIED` bit is never set.
const METHODS_UNWRITTEN: u8 = 2;

/// Install the program's array chain facts (driver, after the whole-program
/// solve, before module codegen).
pub fn set_program_array_chain_facts(index_locked: bool, methods_unwritten: bool) {
    let bits = if index_locked { INDEX_CHAIN_LOCKED } else { 0 }
        | if index_locked && methods_unwritten {
            METHODS_UNWRITTEN
        } else {
            0
        };
    ARRAY_CHAIN_FACTS.store(bits, std::sync::atomic::Ordering::Relaxed);
}

/// The object-cache key of the installed facts.
pub fn program_array_chain_facts_key() -> String {
    chain_facts().to_string()
}

fn chain_facts() -> u8 {
    ARRAY_CHAIN_FACTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The i1 "no index on the default chain" half of an element guard: the
/// constant `true` under [`INDEX_CHAIN_LOCKED`], else the summary byte's
/// index bit.
pub(crate) fn emit_default_chain_index_clean(blk: &mut LlBlock) -> String {
    if chain_facts() & INDEX_CHAIN_LOCKED != 0 {
        return "true".to_string();
    }
    let invalidated = blk.load_volatile(I8, "@PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED");
    let index_bit = blk.and(I8, &invalidated, INDEX_INVALIDATED_I8);
    blk.icmp_eq(I8, &index_bit, "0")
}

/// The i1 "the whole summary byte is clear" test (no index on the default
/// chain AND both prototypes unmodified): the constant `true` when both
/// facts hold, else the byte.
pub(crate) fn emit_default_chain_pristine(blk: &mut LlBlock) -> String {
    if chain_facts() == INDEX_CHAIN_LOCKED | METHODS_UNWRITTEN {
        return "true".to_string();
    }
    let invalidated = blk.load_volatile(I8, "@PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED");
    blk.icmp_eq(I8, &invalidated, "0")
}

/// `GC_ARRAY_CUSTOM_PROTO` (bit 6 of a `GC_TYPE_ARRAY` header's `_reserved`
/// word). MUST match perry-runtime `gc/types.rs`.
pub(crate) const GC_ARRAY_CUSTOM_PROTO_I16: &str = "64";

/// Emit the i1 "the receiver's prototype chain is the pristine default one"
/// test for a `GC_TYPE_ARRAY` receiver whose `_reserved` word is `reserved`
/// (an `i16` already loaded by the caller's header guard).
pub(crate) fn emit_array_default_prototype_chain(blk: &mut LlBlock, reserved: &str) -> String {
    let globally_clean = emit_default_chain_index_clean(blk);
    let custom_proto_bit = blk.and(I16, reserved, GC_ARRAY_CUSTOM_PROTO_I16);
    let own_proto_default = blk.icmp_eq(I16, &custom_proto_bit, "0");
    blk.and(I1, &globally_clean, &own_proto_default)
}

/// `PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED`'s index bit (runtime
/// `array::INDEX_INVALIDATED`): an index on the default chain. The other bit
/// (`ARRAY_METHODS_MODIFIED`, #11915) only concerns the method admission
/// below, so an index guard masks it out.
pub(crate) const INDEX_INVALIDATED_I8: &str = "1";

/// [`emit_array_default_prototype_chain`] for an inline array METHOD body
/// (`push`/`pop`): the receiver's chain is the default one AND
/// `%Array.prototype%` / `%Object.prototype%` are unmodified (#11915,
/// `builtin_proto`), so the method the inline body implements is the one the
/// receiver would read. The summary byte the admission already loads carries
/// both facts (`ARRAY_METHODS_MODIFIED` mirrors the Array byte), so the whole
/// byte is tested: no new load, no new branch, no new bytes.
pub(crate) fn emit_array_method_admission(blk: &mut LlBlock, reserved: &str) -> String {
    let globally_clean = emit_default_chain_pristine(blk);
    let custom_proto_bit = blk.and(I16, reserved, GC_ARRAY_CUSTOM_PROTO_I16);
    let own_proto_default = blk.icmp_eq(I16, &custom_proto_bit, "0");
    blk.and(I1, &globally_clean, &own_proto_default)
}

/// `ArrayHeader.named`'s byte offset (perry-runtime `array/header.rs`, object
/// model §6a): null until the array owns a property beyond its elements.
pub(crate) const ARRAY_NAMED_OFFSET: &str = "8";

/// Emit the i1 "the array owns a property beyond its elements" test for a
/// live `GC_TYPE_ARRAY` head whose address is the i64 `arr_addr`. Every such
/// property (a named or symbol key, an index-key descriptor, a non-writable
/// `length`) lives in the array's named layout object; an inline element or
/// length fast path admits a null `named` and leaves anything else to the
/// runtime, which reads the layout's element-kind fact exactly
/// (`array_has_element_descriptors`).
pub(crate) fn emit_array_has_named_layout(blk: &mut LlBlock, arr_addr: &str) -> String {
    let named_addr = blk.add(crate::types::I64, arr_addr, ARRAY_NAMED_OFFSET);
    let named_ptr = blk.inttoptr(crate::types::I64, &named_addr);
    let named = blk.load(crate::types::I64, &named_ptr);
    blk.icmp_ne(crate::types::I64, &named, "0")
}

/// Emit the i1 "the live `GC_TYPE_ARRAY` head at the i64 `arr_addr` finds the
/// `@@iterator` of its birth prototype": it owns no property beyond its
/// elements and nothing replaced its prototype.
pub(crate) fn emit_array_iterates_as_born(blk: &mut LlBlock, arr_addr: &str) -> String {
    let reserved_addr = blk.sub(crate::types::I64, arr_addr, "6");
    let reserved_ptr = blk.inttoptr(crate::types::I64, &reserved_addr);
    let reserved = blk.load(I16, &reserved_ptr);
    let custom = blk.and(I16, &reserved, GC_ARRAY_CUSTOM_PROTO_I16);
    let birth_proto = blk.icmp_eq(I16, &custom, "0");
    let named = emit_array_has_named_layout(blk, arr_addr);
    let no_own = blk.xor(I1, &named, "true");
    blk.and(I1, &birth_proto, &no_own)
}

/// `PERRY_ARRAY_METHOD_TIERS=0` (`off`, `false`) keeps the by-name Array
/// method tiers that run the builtin without resolving the method on the
/// receiver, as before this switch existed:
///
/// * `pop` on a local, parameter or module-binding receiver
///   (`Expr::ArrayPop`) and the slow arm of the inline `pop` call
///   `js_array_pop_f64_site`, which tests the prototype but no own `pop`
///   (default: the checked entry `js_array_m_pop0`);
/// * a folded Array node whose receiver is annotated but not proven an Array
///   (a module binding read inside a function) is guarded by the global
///   install flag, which no Array arms (default: the Array header test);
/// * the guard's question for a receiver that is no Array is "may it own the
///   name" (`js_receiver_may_own_named_method`), which answers no for an
///   ordinary object (default: `js_array_method_needs_get`);
/// * `findLast`, `findLastIndex`, `with`, `entries`, `keys` and `values` on a
///   proven Array reach their direct arm unguarded.
///
/// Read per call, like `PERRY_PUSH_METHOD_TIERS`; a compile-cache input.
pub(crate) use perry_hir::fact_flags::array_method_tiers as method_tiers_enabled;

/// The runtime question behind an Array site's guard: with the switch on,
/// THE Array-site predicate (`js_array_method_needs_get`: also yes for an
/// ordinary object behind the annotation).
pub(crate) fn array_guard_predicate() -> &'static str {
    if method_tiers_enabled() {
        "js_array_method_needs_get"
    } else {
        "js_receiver_may_own_named_method"
    }
}

/// `arr.pop()`'s runtime entry on the boxed receiver `recv_box` whose unboxed
/// address is `handle`: the checked entry `js_array_m_pop0` (the receiver's
/// own proof, else the real `Get`), or with the switch off the site entry
/// that only tests the prototype.
pub(crate) fn emit_array_pop_call(blk: &mut LlBlock, recv_box: &str, handle: &str) -> String {
    if method_tiers_enabled() {
        blk.call(
            crate::types::DOUBLE,
            "js_array_m_pop0",
            &[(crate::types::DOUBLE, recv_box)],
        )
    } else {
        blk.call(
            crate::types::DOUBLE,
            "js_array_pop_f64_site",
            &[(crate::types::I64, handle)],
        )
    }
}

/// Branch to `plain_label` when the NaN-boxed `recv` is a live, unforwarded
/// `GC_TYPE_ARRAY` head that owns no named property and reads its methods from
/// the unmodified `%Array.prototype%` (so `recv.<method>` IS the realm's
/// builtin), else to `other_label`, where the caller performs the real `Get`.
/// The receiver is only annotated an Array, so the header is read behind the
/// heap-pointer band test (the test `class_field_push` makes).
pub(crate) fn emit_plain_array_method_branch(
    ctx: &mut super::FnCtx<'_>,
    recv: &str,
    plain_label: &str,
    other_label: &str,
) {
    use crate::types::I64;
    let hdr = ctx.new_block("arrmethod.header");
    let hdr_label = ctx.block_label(hdr);
    let heap_limit =
        crate::target_layout::heap_addr_upper_bound_exclusive(ctx.target_triple).to_string();
    let handle = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(recv);
        let tag = blk.lshr(I64, &bits, "48");
        let pointer = blk.icmp_eq(I64, &tag, "32765");
        let handle = blk.and(I64, &bits, "281474976710655");
        let above = blk.icmp_ugt(I64, &handle, super::receiver_range::HANDLE_BAND_TOP_LITERAL);
        let below = blk.icmp_ult(I64, &handle, &heap_limit);
        let range = blk.and(I1, &above, &below);
        let heap = blk.and(I1, &pointer, &range);
        blk.cond_br(&heap, &hdr_label, other_label);
        handle
    };
    ctx.current_block = hdr;
    let blk = ctx.block();
    let ptr = blk.inttoptr(I64, &handle);
    let kind_ptr = blk.gep(I8, &ptr, &[(I64, "-8")]);
    let kind = blk.load(I8, &kind_ptr);
    let array = crate::target_layout::emit_gc_type_is_array(blk, I8, &kind);
    let flags_ptr = blk.gep(I8, &ptr, &[(I64, "-7")]);
    let flags = blk.load(I8, &flags_ptr);
    let forwarded = blk.and(I8, &flags, "128");
    let live = blk.icmp_eq(I8, &forwarded, "0");
    let reserved_ptr = blk.gep(I8, &ptr, &[(I64, "-6")]);
    let reserved = blk.load(I16, &reserved_ptr);
    let has_named = emit_array_has_named_layout(blk, &handle);
    let no_own = blk.xor(I1, &has_named, "true");
    let default_proto = emit_array_method_admission(blk, &reserved);
    let plain = blk.and(I1, &array, &live);
    let method = blk.and(I1, &no_own, &default_proto);
    let ok = blk.and(I1, &plain, &method);
    blk.cond_br(&ok, plain_label, other_label);
}

/// Does any code of the program define an element descriptor on an array
/// (`patched_builtins::ARRAY_ELEMENT_DESCRIPTORS`)? Without one no array has
/// element descriptors and the per-read query is not emitted at all.
pub(crate) fn program_writes_element_descriptors() -> bool {
    crate::program_patched_proto_methods()
        .iter()
        .any(|name| name == perry_hir::patched_builtins::ARRAY_ELEMENT_DESCRIPTORS)
}

/// Closed World excludes indexed descriptors in programs which never obtain
/// a descriptor writer. Otherwise query the receiver's layout element kind.
pub(crate) fn emit_array_element_descriptors(blk: &mut LlBlock, arr_addr: &str) -> String {
    if !program_writes_element_descriptors() {
        return "false".to_owned();
    }
    let kind = blk.call(
        crate::types::I32,
        "perry_array_element_kind",
        &[(crate::types::I64, arr_addr)],
    );
    blk.icmp_ne(crate::types::I32, &kind, "0")
}

/// Emit the i1 "an ordinary, unforwarded `GC_TYPE_ARRAY` with no element
/// descriptors" test for the live heap handle `handle` (an i64 address the
/// caller has already placed in the heap-pointer band): the receiver guard of
/// every inline element read. A call-free region reads the dense slots of an
/// array admitted by it.
pub(crate) fn emit_ordinary_array_admission(blk: &mut LlBlock, handle: &str) -> String {
    let word = super::index_get::guarded_array::emit_array_guard_word(blk, handle);
    super::index_get::guarded_array::emit_array_guard_word_ok(blk, &word, handle)
}

/// `bits - POINTER_TAG - 2 MiB`, compared unsigned against this span, holds
/// exactly for a heap-pointer-tagged value above the runtime-id band: the
/// precondition of reading the header behind it.
pub(crate) const HEAP_POINTER_BAND_BASE_I64: &str = super::receiver_range::RECEIVER_BIAS_LITERAL;
/// The span of the band that [`HEAP_POINTER_BAND_BASE_I64`] biases into.
pub(crate) const HEAP_POINTER_BAND_SPAN_I64: &str = super::receiver_range::RECEIVER_SPAN_LITERAL;
