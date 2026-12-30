//! wpfacts slice 2 contract witness: the run-time check of one elided
//! field access (design 6.1).
//!
//! The zero-guard tier (`perry-codegen` `expr/wpfacts_access.rs`) lowers a
//! field read or write whose receiver the whole-program facts prove to a
//! bare slot load/store. Compiled with `PERRY_CHECK_CONTRACTS=1`, every such
//! site first calls this function with what it relied on: the receiver's
//! class set (F4), the key's birth slot (F3), the value kind (F2). The
//! function re-derives each from the runtime's own view of the object and
//! aborts, naming the site, when one does not hold. It reads only and runs
//! no user code (its key-list read goes through the runtime's array-length
//! helper, so the GC effects table classes it `Reenters`).
//!
//! Always compiled (not behind `contract-checks`): a program built with the
//! prebuilt runtime (`PERRY_NO_AUTO_OPTIMIZE`) must link its witnesses too.
//! Release codegen never calls it.

use crate::StringHeader;
use crate::object::ObjectHeader;

const TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;
const SHORT_STRING_TAG: u64 = 0x7FF9_0000_0000_0000;
const INTERNAL_WORD_TAG: u64 = 0x7FFE_0000_0000_0000;
const BIGINT_TAG: u64 = 0x7FFA_0000_0000_0000;
const JS_HANDLE_TAG: u64 = 0x7FFB_0000_0000_0000;
const TAG_MARKER: u64 = 0x7FFC_0000_0000_0000;

const K_NUM: u32 = 1;
const K_STR: u32 = 2;
const K_BOOL: u32 = 4;
const K_NULL: u32 = 8;
const K_UNDEF: u32 = 16;
const K_BIGINT: u32 = 32;
const K_SYMBOL: u32 = 64;
const K_OBJ: u32 = 128;

/// `flags` bits (must match `perry-codegen` `expr/wpfacts_access.rs`).
pub const WPF_STORE: u32 = 1;
pub const WPF_NULLABLE: u32 = 2;
/// The site reads the slot as a raw double (F64 lane, number-only kind).
pub const WPF_RAW_F64: u32 = 4;
/// The key may be absent (a reserved or declared key, `FieldProof::
/// maybe_absent`): the site pairs the load with the hole compare, whose miss
/// is the generic read, so a hole at the key's slot is part of the claim.
pub const WPF_MAYBE_ABSENT: u32 = 8;

/// Use the same numeric classification as runtime value dispatch.
fn is_plain_f64(bits: u64) -> bool {
    crate::JSValue::from_bits(bits).is_number()
}

/// The kind bit of a NaN-boxed value (compiler `KindFact::mask` layout).
fn kind_of(bits: u64) -> u32 {
    match bits & TAG_MASK {
        _ if crate::value::is_reference_bits(bits) => {
            if unsafe { crate::symbol::js_is_symbol(f64::from_bits(bits)) } != 0 {
                K_SYMBOL
            } else {
                K_OBJ
            }
        }
        JS_HANDLE_TAG => K_OBJ,
        STRING_TAG | SHORT_STRING_TAG => K_STR,
        // A slot word of an I32 lane or an at-rest Array (`layout_slot`): the
        // Number it stores. No JS value is in the `0x7FFE` band (P3 B4b).
        INTERNAL_WORD_TAG if crate::layout_slot::is_i32_word(bits) => K_NUM,
        // Any other internal word.
        INTERNAL_WORD_TAG => K_OBJ,
        BIGINT_TAG => K_BIGINT,
        TAG_MARKER => match bits & 0xFF {
            2 => K_NULL,
            3 | 4 => K_BOOL,
            _ => K_UNDEF,
        },
        _ => K_NUM,
    }
}

fn string_bytes(ptr: *const StringHeader) -> Option<Vec<u8>> {
    if !crate::value::addr_class::is_above_handle_band(ptr as usize) {
        return None;
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = crate::string::string_data(ptr);
        Some(std::slice::from_raw_parts(data, len).to_vec())
    }
}

/// The bytes of a key in an object's key list, without materializing or
/// interning anything (heap string or SSO immediate).
fn key_value_bytes(bits: u64) -> Option<Vec<u8>> {
    let bits = crate::value::flat_string_bits(bits);
    match bits & TAG_MASK {
        STRING_TAG => string_bytes((bits & POINTER_MASK) as *const StringHeader),
        SHORT_STRING_TAG => {
            let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            let n = crate::JSValue::from_bits(bits).short_string_to_buf(&mut buf);
            Some(buf[..n].to_vec())
        }
        _ => None,
    }
}

static CHECKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static REPORT: std::sync::Once = std::sync::Once::new();

extern "C" fn report_at_exit() {
    eprintln!(
        "perry: wpfacts elided-site witnesses: {} checks, 0 violations",
        CHECKS.load(std::sync::atomic::Ordering::Relaxed)
    );
}

/// The text a witness call names its site with: an interned string the
/// compiler wrote (`file:line:col`, the lowering, what it expected).
fn site_text(site: u64) -> String {
    string_bytes(site as usize as *const StringHeader)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_else(|| format!("{site:#x}"))
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn violate(site: u64, what: &str, detail: String) -> ! {
    eprintln!(
        "perry: wpfacts false proof at {}: {what} ({detail})",
        site_text(site)
    );
    std::process::abort();
}

/// What a value is, for a violation report: its tag, and for an object its
/// class id and ShapeId.
fn describe(bits: u64) -> String {
    if bits & TAG_MASK != POINTER_TAG {
        return format!("bits {bits:#018x} (kind {:#x})", kind_of(bits));
    }
    let addr = (bits & POINTER_MASK) as usize;
    unsafe {
        if crate::value::addr_class::is_handle_band(addr)
            || crate::value::addr_class::try_read_tracked_gc_header_of_type(
                addr,
                crate::gc_object_type_pat!(),
            )
            .is_none()
        {
            return format!("pointer {addr:#x}, not an ordinary object");
        }
        let h = &*(addr as *const ObjectHeader);
        format!(
            "object {addr:#x} class_id {} shape_id {}",
            h.class_id, h.parent_class_id
        )
    }
}

macro_rules! field_failure {
    ($site:ident, $key:ident, $name:ident, $predicate:literal, $detail:expr_2021 $(,)?) => {{
        if !$site.is_legacy() {
            $name = String::from_utf8_lossy($key).into_owned();
        }
        $site.fail($predicate, $detail)
    }};
}

macro_rules! check_field {
    ($obj:expr_2021, $value:expr_2021, $key:expr_2021, $cids:expr_2021, $ncids:expr_2021, $slot:expr_2021, $off:expr_2021, $kind_mask:expr_2021, $flags:expr_2021, $site:expr_2021 $(,)?) => {{
        let obj = $obj;
        let value = $value;
        let key = $key;
        let cids = $cids;
        let ncids = $ncids;
        let slot = $slot;
        let off = $off;
        let kind_mask = $kind_mask;
        let flags = $flags;
        let site = $site;
    let (site, flags, slot, off, kind_mask) = (
        site,
        flags as u32,
        slot as u32,
        off as u32,
        kind_mask as u32,
    );
    if CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 && site.is_legacy() {
        REPORT.call_once(|| {
            if std::env::var_os("PERRY_CONTRACTS_REPORT").is_some() {
                unsafe {
                    libc::atexit(report_at_exit);
                }
            }
        });
    }
    let bits = obj.to_bits();
    let site = site.receiver(bits);
    let mut key_name = if site.is_legacy() {
        String::from_utf8_lossy(key).into_owned()
    } else {
        String::new()
    };
    if bits & TAG_MASK != POINTER_TAG {
        let k = kind_of(bits);
        if flags & WPF_NULLABLE != 0 && (k == K_NULL || k == K_UNDEF) {
            // The site kept its receiver test; nothing was elided here.
            return 0;
        }
        field_failure!(site, key, key_name,
            "F4 receiver set",
            format!(".{key_name}: receiver bits {bits:#018x} are not an object"),
        );
    }
    let addr = (bits & POINTER_MASK) as usize;
    let cid = unsafe {
        if crate::value::addr_class::is_handle_band(addr)
            || crate::value::addr_class::try_read_tracked_gc_header_of_type(
                addr,
                crate::gc_object_type_pat!(),
            )
            .is_none()
        {
            field_failure!(site, key, key_name,
                "F4 receiver set",
                format!(".{key_name}: receiver {addr:#x} is not an ordinary object"),
            );
        }
        (*(addr as *const ObjectHeader)).class_id
    };
    let word = unsafe { (*(addr as *const ObjectHeader)).parent_class_id };
    // The site's whole proven receiver set: a private `[ncids x i32]`
    // constant the check build emits next to the site (never truncated).
    let ids: &[u32] = if ncids <= 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(cids as usize as *const u32, ncids as usize) }
    };
    // The receiver is a proven class by its class id, or by its layout word:
    // a literal family keeps its late keys and names class 0, so its objects
    // carry the family descriptor word of the proven class instead, or, after
    // an out-of-order optional fill, a sibling of it (the same keys at the
    // same slots in another order, and what the object steps to from there).
    //
    // R-DEL-HOLE (FAM-SLOT) and R-WORD-UNSTABLE: a class with a literal
    // family is admitted by the family alone, with or without the object's
    // overflow table. The facts claim its late and deleted keys' slots for an
    // object that stays on the family for life (a delete writes the hole, no
    // slot moves), and a slot selector gives such a class its default arm,
    // which tests nothing: the receiver must really be that template's
    // object. An object that carries the class id on an ordinary record was
    // born off the family (its delete compacts, its late keys take the next
    // free slot) and is refused.
    // The siblings are asked last: a shape seen for the first time is walked.
    let admitted = ids.iter().any(|&c| {
        crate::object::layout_desc::word_is_class_family_layout(word, c)
            || (c == cid && !crate::object::layout_desc::class_has_literal_family(c))
    }) || ids.iter().any(|&c| is_on_class(cid, word, c));
    if !admitted {
        field_failure!(site, key, key_name,
            "F4 receiver set",
            format!(".{key_name}: receiver class_id {cid} not in {ids:?}"),
        );
    }
    // F3: the key lives at the claimed slot of the object's real layout.
    let (keys, live) = unsafe { crate::object::object_keys_and_live_slot_count(addr as *const _) };
    if slot >= live || slot >= keys.count() {
        field_failure!(site, key, key_name,
            "F3 slot",
            format!(
                ".{key_name}: slot {slot} beyond the layout (live {live}, keys {}) of class_id {cid}",
                keys.count()
            ),
        );
    }
    // Slot k is the storage of the key whose position maps to k: family
    // layouts (`layout_families::assign_slots`) permute slots against key
    // positions, so the key at position k need not live in slot k.
    //
    // Once an overflow orders the object, its key list is the table's, whose
    // positions are entries, not storage slots: slot k belongs to the live
    // entry that references it, and to no key when none does (a deleted
    // layout key's slot holds the hole, R-DEL-HOLE). The position of an entry
    // says nothing about the slot of a key added out of the layout's order
    // (a computed add of a late key's name).
    let at = unsafe {
        let t = crate::object::overflow::table(addr as *const ObjectHeader);
        if t.is_null() {
            (0..keys.count())
                .find(|&p| keys.storage_slot(p) == slot)
                .map_or(crate::value::TAG_HOLE, |p| keys.get(p).bits())
        } else {
            (0..(*t).length)
                .find(|&i| crate::object::overflow::fixed_slot_of(t, i) == Some(slot))
                .map_or(crate::value::TAG_HOLE, |i| *crate::object::overflow::key_at(t, i))
        }
    };
    let key_matches = if site.is_legacy() {
        key_value_bytes(at).as_deref() == Some(key)
    } else {
        key_matches(at, key)
    };
    // F3 is "slot k is the key's own storage word". Once an overflow orders
    // the object (`object::overflow`), a key added out of the layout's order
    // keeps its fixed slot through an appended entry that references it,
    // while the layout's own entry at k stays a tombstone: the claim holds
    // when the key's live entry references slot k. A possibly absent key
    // (reserved or declared) read behind the hole compare may also find the
    // hole at k, where the layout names it or no key (a tombstone).
    let slot_ref = || unsafe {
        let t = crate::object::overflow::table(addr as *const ObjectHeader);
        !t.is_null()
            && crate::object::overflow::find_bytes(t, key)
                .and_then(|i| crate::object::overflow::fixed_slot_of(t, i))
                == Some(slot)
    };
    // `ObjectKeys::get` reads a tombstone (`TAG_HOLE`) as `undefined`, which
    // is never a key.
    let no_key = at == crate::value::TAG_HOLE || at == crate::value::TAG_UNDEFINED;
    let absent_hole = || {
        flags & WPF_MAYBE_ABSENT != 0 && value.to_bits() == crate::value::TAG_HOLE && no_key
    };
    if !key_matches && !slot_ref() && !absent_hole() {
        field_failure!(site, key, key_name,
            "F3 slot",
            format!(
                ".{key_name}: slot {slot} of class_id {cid} holds key {:?}",
                key_value_bytes(at).map(|b| String::from_utf8_lossy(&b).into_owned())
            ),
        );
    }
    // F2: the value read or written is inside the claimed kind; the value in
    // the slot is the one the site saw.
    let in_slot = unsafe { *crate::object::header::object_slot_at(addr as *mut ObjectHeader, off) };
    let vbits = value.to_bits();
    if flags & WPF_RAW_F64 != 0 {
        // A raw-f64 read: the slot must hold a plain double.
        if !is_plain_f64(vbits) {
            field_failure!(site, key, key_name,
                "F2 kind (raw f64)",
                format!(".{key_name}: slot holds tagged bits {vbits:#018x}"),
            );
        }
    }
    if in_slot != vbits && flags & WPF_STORE == 0 {
        field_failure!(site, key, key_name,
            "F3 slot",
            format!(".{key_name}: loaded {vbits:#018x}, slot now {in_slot:#018x}"),
        );
    }
    let k = kind_of(in_slot);
    if k & kind_mask == 0 {
        field_failure!(site, key, key_name,
            "F2 kind",
            format!(".{key_name}: value {in_slot:#018x} (kind {k:#x}) outside mask {kind_mask:#x}"),
        );
    }
    0
    }};
}

/// One elided field access. `cids` points at the site's `ncids` proven
/// receiver class ids (a private `[ncids x i32]` constant); `slot` names the key, `off` is the
/// byte offset from the object the access used. Returns 0.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wpfacts_check_field(
    obj: f64,
    value: f64,
    key: i64,
    cids: i64,
    ncids: i64,
    slot: i32,
    off: i32,
    kind_mask: i32,
    flags: i32,
    site: i64,
) -> i32 {
    let key = string_bytes(key as usize as *const StringHeader).unwrap_or_default();
    check_field!(
        obj,
        value,
        &key,
        cids,
        ncids,
        slot,
        off,
        kind_mask,
        flags,
        Witness::legacy(site),
    )
}

macro_rules! check_call {
    ($callee:expr_2021, $argc:expr_2021, $site:expr_2021) => {{
        let (callee, argc, site) = ($callee, $argc, $site);
        let site = site.callee(callee.to_bits());
        CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let bits = callee.to_bits();
        if bits & TAG_MASK != POINTER_TAG {
            site.fail(
                "callee set",
                format!("callee bits {bits:#018x} are not a function object"),
            );
        }
        let closure = (bits & POINTER_MASK) as usize as *const crate::closure::ClosureHeader;
        let Some(info) = crate::closure::closure_info(closure) else {
            site.fail(
                "callee set",
                format!("callee {closure:p} is not a function object"),
            );
        };
        let params = info.plain_params();
        if params == crate::codegen_abi::NOT_PLAIN || i64::from(params) > argc {
            site.fail(
                "call form",
                format!("the body declares {params} plain parameters, the site passes {argc}"),
            );
        }
        info
    }};
}

/// One elided call (FVA): a call through a value or a field whose callee
/// set the facts prove, lowered to a direct call of a body or to one
/// `info.code` load and an indirect call. The callee must be a live function
/// object whose body is plain (no rest, no `arguments`) and declares at most
/// `argc` parameters (the arguments the site passes, padded). Returns the
/// body's info: the site compares it with the proven bodies' infos and calls
/// [`perry_wpfacts_check_call_miss`] when it is none of them.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wpfacts_check_call(
    callee: f64,
    argc: i64,
    site: i64,
) -> *const crate::closure::JsFunctionInfo {
    check_call!(callee, argc, Witness::legacy(site))
}

/// The callee's body is none of the proven set (`perry_wpfacts_check_call`).
#[unsafe(no_mangle)]
pub extern "C" fn perry_wpfacts_check_call_miss(
    info: *const crate::closure::JsFunctionInfo,
    site: i64,
) -> i32 {
    violate(
        site as u64,
        "callee set",
        format!("body info {info:p} is not a proven body"),
    );
}

/// Is an object with class id `cid` and layout word `word` one of class
/// `class`, on the layout the facts give it?
fn is_on_class(cid: u32, word: u32, class: u32) -> bool {
    crate::object::layout_desc::word_is_on_class_family(word, class)
        || (class == cid && !crate::object::layout_desc::class_has_literal_family(class))
}

/// Can `value` be an object of class `class` (1 or 0)? This is a claim about
/// the value alone, not about its layout: an object of a literal family that
/// left the family names no class, so it is accepted for any such class.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wpfacts_is_class_object(value: f64, class: i32) -> i32 {
    use crate::object::layout_desc::{class_has_literal_family, word_is_off_families};
    let bits = value.to_bits();
    if bits & TAG_MASK != POINTER_TAG {
        return 0;
    }
    let addr = (bits & POINTER_MASK) as usize;
    if crate::value::addr_class::is_handle_band(addr)
        || unsafe {
            crate::value::addr_class::try_read_tracked_gc_header_of_type(
                addr,
                crate::gc_object_type_pat!(),
            )
        }
        .is_none()
    {
        return 0;
    }
    let (cid, word) = unsafe {
        let h = &*(addr as *const ObjectHeader);
        (h.class_id, h.parent_class_id)
    };
    let class = class as u32;
    let left_family = cid == 0 && class_has_literal_family(class) && word_is_off_families(word);
    i32::from(is_on_class(cid, word, class) || left_family)
}

/// A site whose lowering checked its proof inline (a method switch over the
/// proven receiver classes, a static call's guard, a dispatch-tower layout
/// recheck) found a value outside it: `value` is what it found.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wpfacts_check_miss(value: f64, site: i64) -> i32 {
    violate(site as u64, "inline check", describe(value.to_bits()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_handles_have_object_kind() {
        assert_eq!(kind_of(crate::JSValue::handle(1).bits()), K_OBJ);
    }

    #[test]
    fn native_handles_are_not_plain_f64() {
        assert!(!is_plain_f64(crate::JSValue::handle(1).bits()));
    }

    #[test]
    fn raw_f64_plain_bits() {
        for v in [
            0.0,
            -0.0,
            1.5,
            -1.5,
            -1e300,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NAN,
        ] {
            assert!(is_plain_f64(v.to_bits()), "{v} ({:#018x})", v.to_bits());
        }
        assert!(is_plain_f64(f64::MIN.to_bits()));
        for tag in [
            SHORT_STRING_TAG,
            BIGINT_TAG,
            JS_HANDLE_TAG,
            TAG_MARKER,
            POINTER_TAG,
            INTERNAL_WORD_TAG,
            STRING_TAG,
        ] {
            assert!(!is_plain_f64(tag | 0x1234), "{tag:#018x}");
            assert!(!is_plain_f64(tag | POINTER_MASK), "{tag:#018x}");
        }
    }
    /// A `C.prototype` ref word (`CLASS_PROTOTYPE_REF_FLAG`, bit 32) for class
    /// 5, and a `0x7FFE` word with high payload bits: neither is an int32
    /// Number, and a top-16-only test reads both as one.
    const PROTO_REF_5: u64 = 0x7FFE_0001_0000_0005;
    const HIGH_BITS: u64 = 0x7FFE_00FF_0000_0001;

    #[test]
    fn a_non_number_0x7ffe_word_is_not_k_num() {
        assert_eq!(kind_of(0x7FFE_0000_0000_0003), K_NUM);
        assert_eq!(kind_of(PROTO_REF_5), K_OBJ);
        assert_eq!(kind_of(HIGH_BITS), K_OBJ);
    }
}

/// Raw metadata ABI used only by the compile-time verification mode.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn perry_verify_facts_field(
    obj: f64,
    value: f64,
    key: i64,
    key_len: i64,
    cids: i64,
    ncids: i64,
    slot: i32,
    off: i32,
    kind_mask: i32,
    flags: i32,
    site: i64,
    site_len: i64,
) -> i32 {
    zzz_perry_verify_facts_field(
        obj, value, key, key_len, cids, ncids, slot, off, kind_mask, flags, site, site_len,
    )
}

#[unsafe(no_mangle)]
#[inline(never)]
pub(crate) unsafe extern "C" fn zzz_perry_verify_facts_field(
    obj: f64,
    value: f64,
    key: i64,
    key_len: i64,
    cids: i64,
    ncids: i64,
    slot: i32,
    off: i32,
    kind_mask: i32,
    flags: i32,
    site: i64,
    site_len: i64,
) -> i32 {
    check_field!(
        obj,
        value,
        std::slice::from_raw_parts(key as usize as *const u8, key_len as usize),
        cids,
        ncids,
        slot,
        off,
        kind_mask,
        flags,
        Witness::raw(site, site_len),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_call(
    callee: f64,
    argc: i64,
    site: i64,
    site_len: i64,
) -> *const crate::closure::JsFunctionInfo {
    zzz_perry_verify_facts_call(callee, argc, site, site_len)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn zzz_perry_verify_facts_call(
    callee: f64,
    argc: i64,
    site: i64,
    site_len: i64,
) -> *const crate::closure::JsFunctionInfo {
    check_call!(callee, argc, Witness::raw(site, site_len))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_call_miss(
    info: *const crate::closure::JsFunctionInfo,
    site: i64,
    site_len: i64,
) -> i32 {
    Witness::raw(site, site_len)
        .callee(info as usize as u64)
        .fail("callee set", String::new())
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_miss(value: f64, site: i64, site_len: i64) -> i32 {
    Witness::raw(site, site_len)
        .receiver(value.to_bits())
        .fail_static(describe(value.to_bits()))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_entry(site: i64, site_len: i64) {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Witness::raw(site, site_len).fail("inactive body", "body entered".into())
}

/// The kind bit (`perry_hir::ValueKinds`) of a value, for the witness of what
/// a read or call evaluates to. It allocates nothing and runs no code.
fn value_kind_bit(value: f64) -> u32 {
    let bits = value.to_bits();
    match kind_of(bits) {
        K_BOOL if bits & 0xFF == 4 => 1 << 2,
        K_BOOL => 1 << 7,
        K_OBJ => {
            let is = |v: f64| v.to_bits() == crate::value::TAG_TRUE;
            if crate::builtins::arithmetic::js_value_typeof_tag(value)
                == crate::builtins::arithmetic::ValueTypeofTag::Function as u32
            {
                1 << 8
            } else if is(crate::array::js_array_is_array(value)) {
                1 << 9
            } else if is(crate::object::js_util_types_is_typed_array(value)) {
                1 << 10
            } else {
                1 << 11
            }
        }
        primitive => primitive,
    }
}

/// A read or call evaluated to a value outside the kinds the facts give it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_value(value: f64, kinds: i64, site: i64, site_len: i64) {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let bit = value_kind_bit(value);
    if i64::from(bit) & kinds == 0 {
        Witness::raw(site, site_len).receiver(value.to_bits()).fail(
            "value kinds",
            format!("kind {bit:#x}, {}", describe(value.to_bits())),
        )
    }
}

/// Diagnostic startup only. Witnesses themselves neither inspect the environment
/// nor register process callbacks on the passing path.
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_init() {
    crate::layout_slot::set_verify();
    REPORT.call_once(|| {
        if std::env::var_os("PERRY_CONTRACTS_REPORT").is_some() {
            unsafe {
                libc::atexit(report_at_exit);
            }
        }
    });
}

/// Count one already-emitted inline predicate without allocating or collecting.
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_tick() {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

// Lifetime claims: only in the instrumented variant, with the collector's life
// hooks (`gc/diagnostic_hooks.rs`).
#[cfg(perry_gc_instruments)]
mod life;
#[cfg(perry_gc_instruments)]
mod life_measure;
#[cfg(perry_gc_instruments)]
mod life_regions;
/// LIFE I3: the census's fresh-header event and the region measurement.
#[cfg(perry_gc_instruments)]
pub(crate) use life_regions::{
    born as life_regions_born, evacuated as life_regions_evacuated, exit as life_regions_exit,
    on as life_regions_on,
};
pub(crate) mod records;
mod report;
use report::Witness;

fn key_matches(bits: u64, expected: &[u8]) -> bool {
    let bits = crate::value::flat_string_bits(bits);
    match bits & TAG_MASK {
        STRING_TAG => unsafe {
            let ptr = (bits & POINTER_MASK) as *const StringHeader;
            std::slice::from_raw_parts(crate::string::string_data(ptr), (*ptr).byte_len as usize)
                == expected
        },
        SHORT_STRING_TAG => {
            let mut buf = [0; crate::value::SHORT_STRING_MAX_LEN];
            let n = crate::JSValue::from_bits(bits).short_string_to_buf(&mut buf);
            buf.get(..n).is_some_and(|actual| actual == expected)
        }
        _ => false,
    }
}

#[cfg(test)]
mod reporting_tests;

// The family claim (`family_reach` never): only in the instrumented variant.
// Declared last, so that no line of this file moves in the default build.
#[cfg(perry_gc_instruments)]
pub(crate) mod family;

/// VFRECV1: the proven direct method call witness. Declared after every other item.
mod method;

/// A proven call of a built-in member, checked against the member it reads.
mod builtin_member;

/// VFPROM1: a native `promise<T>` settlement checked against its payload kind.
mod native_promise;
pub(crate) use native_promise::native_promise_settles;
