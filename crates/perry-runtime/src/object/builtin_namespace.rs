//! `Pristine(namespace)`: the shadow bit of a builtin namespace (#12643).
//!
//! Lowering binds a direct namespace call (`Math.max(a, b)`,
//! `Object.keys(o)`, `JSON.stringify(v)`, `console.log(x)`) to its intrinsic.
//! When non-constant dynamic code can reach the global scope, that code may
//! replace the member or the namespace itself, so the site is guarded: it
//! loads the namespace's holder from its agent slot
//! (`AGENT_PTR_INTRINSIC_PROTO + BUILTIN_PROTO_FAMILIES + i`, the same block
//! as the prototype families of `builtin_proto`) and tests bit 30 of its
//! layout word. Clear: the intrinsic arm. Set: the generic call, which reads
//! `globalThis[name][member]` and calls it.
//!
//! # The holder
//!
//! The object holding the namespace's own members: the namespace object
//! itself (`Math`, `JSON`, `Reflect`, `Atomics`, `Intl`, `console`), or a
//! constructor's property bag (`Object`, `Array`, `Number`, ... statics live
//! in `ClosureHeader::props`, an ordinary object). [`seal_namespaces`] seals
//! each holder as intrinsic family `BUILTIN_PROTO_FAMILIES + i` and the realm
//! global as [`GLOBAL_FAMILY`] once the realm is populated; from then on the
//! ordinary write funnels (`builtin_proto::note_write` and the value-store
//! hook) report every write, define, delete and relink of a holder here.
//!
//! # Who sets the bit
//!
//! * a write of any kind to a holder sets the holder's own bit;
//! * a value store into the realm global's slot of a namespace name, and any
//!   structural change of the global after which `globalThis[name]` is no
//!   longer a data property naming the namespace (a delete, an accessor, a
//!   redefinition), set that namespace's bit: the binding is part of the
//!   fact, and the global's other writes leave every namespace alone.
//!
//! The bit is never cleared (restoring a member does not reopen the fact),
//! survives restamps (`layout_desc::carry_shadow`), and nothing else records
//! anything. A holder whose word cannot carry the bit (not a site-matchable
//! layout) has its slot pointed at `PERRY_PATCHED_INTRINSIC`, whose word is
//! shadowed: its sites take the generic arm.

use super::ObjectHeader;
use crate::codegen_abi::LayoutWord;

/// The first namespace family (namespace `i` is `FIRST + i`).
pub(crate) const FIRST: usize = crate::codegen_abi::BUILTIN_PROTO_FAMILIES;
/// Number of builtin namespaces.
pub(crate) const COUNT: usize = crate::codegen_abi::BUILTIN_NAMESPACES.len();
/// The realm global's sealed family: its writes are attributed to namespaces.
pub(crate) const GLOBAL_FAMILY: usize = FIRST + COUNT;
/// `console`'s intrinsic family: the one sealed namespace holder the program
/// may still patch (DEC 250: it leaves the lock set, keeps its shadow bit).
/// It is also the one builtin namespace that is a native-module namespace
/// object: its member writes land in the override table
/// (`native_module::native_namespace_prop_override_store`), which reports them
/// here by this family.
pub(crate) const CONSOLE_FAMILY: usize = FIRST + console_index();
const fn console_index() -> usize {
    let mut i = 0;
    while i < COUNT {
        if matches!(
            crate::codegen_abi::BUILTIN_NAMESPACES[i].as_bytes(),
            b"console"
        ) {
            return i;
        }
        i += 1;
    }
    panic!("console is a builtin namespace");
}
const _: () = assert!(GLOBAL_FAMILY as u64 <= super::meta_flags::OBJECT_META_SEALED_FAMILY_MASK);
const _: () = assert!(FIRST + COUNT == crate::codegen_abi::INTRINSIC_DATA_VIEW_PROTO);

/// The holder of namespace `i`'s members, named by its agent slot.
#[inline(always)]
fn holder(i: usize) -> *const ObjectHeader {
    crate::agent_ptrs::intrinsic_proto(FIRST + i)
}

/// The name of the builtin namespace whose members the object `obj` holds as
/// its own (`Math`, `JSON`, `console`, ...), from the family it was sealed
/// under. A constructor's holder is its property bag, which no store names.
///
/// # Safety
/// `obj` is a live `ObjectHeader`.
#[inline]
pub(crate) unsafe fn namespace_name(obj: *const ObjectHeader) -> Option<&'static str> {
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if meta.is_null() {
        return None;
    }
    let flags = (*meta).flags;
    if flags & super::meta_flags::OBJECT_META_FLAG_SEALED_INTRINSIC == 0 {
        return None;
    }
    let i = super::builtin_proto::sealed_family(flags).checked_sub(FIRST)?;
    crate::codegen_abi::BUILTIN_NAMESPACES.get(i).copied()
}

/// Is the slot of namespace `i` still a real holder (not a stand-in)?
#[inline]
fn holder_is_live(p: *const ObjectHeader) -> bool {
    !std::ptr::eq(
        p.cast::<u64>(),
        crate::agent_ptrs::PERRY_PRISTINE_PROTO.as_ptr(),
    ) && !std::ptr::eq(
        p.cast::<u64>(),
        crate::agent_ptrs::PERRY_PATCHED_INTRINSIC.as_ptr(),
    )
}

/// `Pristine(namespace i)`: the holder's word is below `UNSHADOWED_WORD_END`.
#[inline(always)]
pub(crate) fn pristine(i: usize) -> bool {
    // SAFETY: the slot names a live holder of this agent or a static stand-in.
    unsafe { crate::codegen_abi::is_unshadowed_record_word((*holder(i)).parent_class_id) }
}

/// The holder of a namespace VALUE: an ordinary object is its own holder, a
/// function its property bag (null when it has none).
unsafe fn holder_of_value(bits: u64) -> *mut ObjectHeader {
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        return std::ptr::null_mut();
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if crate::closure::is_closure_ptr(addr) {
        return crate::closure::props::bag_of(addr);
    }
    match crate::value::addr_class::try_read_gc_header(addr) {
        Some(h) if crate::gc_type_is_object!(h.obj_type) => addr as *mut ObjectHeader,
        _ => std::ptr::null_mut(),
    }
}

/// `obj`'s own keys and inline bound from its LAYOUT id: an overflow (which
/// a dynamic key add installs on the global) hides the shape record from
/// `object_keys_and_live_slot_count`, not the layout's keys.
unsafe fn layout_keys(obj: *const ObjectHeader) -> (super::ObjectKeys, u32) {
    let id = super::layout_desc::layout_id_of_word((*obj).parent_class_id);
    match super::shapes::shape_record_for_word(LayoutWord(id)) {
        Some(record) => (
            super::object_keys_from_shape_record(obj, record),
            record.live_inline_slot_count(),
        ),
        None => (super::ObjectKeys::NONE, 0),
    }
}

/// `obj[name]` as an own data value, without running user code: `None` when
/// `obj` holds no such key or holds an accessor.
pub(super) unsafe fn own_data(obj: *const ObjectHeader, name: &[u8]) -> Option<u64> {
    let (keys, live) = layout_keys(obj);
    if keys.is_null() {
        return None;
    }
    let pos = super::keys_find_property_slot_by_bytes(keys, keys.count(), name)?;
    if super::key_attrs::key_is_accessor_at(keys.arr(), pos) {
        return None;
    }
    let bits =
        super::field_get_set::object_key_field_at_with_keys(obj, keys.arr(), pos, live).bits();
    (bits != crate::value::TAG_HOLE).then_some(bits)
}

/// Is `bits` the value of an own data property of `obj`?
pub(super) unsafe fn holds_value(obj: *const ObjectHeader, bits: u64) -> bool {
    let (keys, live) = layout_keys(obj);
    !keys.is_null()
        && (0..keys.count()).any(|pos| {
            !super::key_attrs::key_is_accessor_at(keys.arr(), pos)
                && super::field_get_set::object_key_field_at_with_keys(obj, keys.arr(), pos, live)
                    .bits()
                    == bits
        })
}

/// `globalThis[name]` as a data value (see [`own_data`]).
unsafe fn global_data_binding(global: *const ObjectHeader, name: &str) -> Option<u64> {
    own_data(global, name.as_bytes())
}

/// Seal every namespace holder of THIS thread's realm and the realm global
/// (`builtin_proto::seal_realm`, under its builtin-definition scope). A `vm`
/// realm's namespaces are its own and are never published. A namespace the
/// global does not bind yet (a phase-B name of a two-phase realm) is sealed
/// when its phase binds it ([`seal_namespace_value`]).
pub(crate) fn seal_namespaces(global: *mut ObjectHeader) {
    if !super::global_this::is_thread_realm_global(global) {
        return;
    }
    // SAFETY: the populated realm global, under the caller's no-move scope.
    unsafe {
        for (i, name) in crate::codegen_abi::BUILTIN_NAMESPACES.iter().enumerate() {
            let Some(bits) = global_data_binding(global, name) else {
                continue;
            };
            // An unborn lazy constructor's holder is sealed by its birth.
            let addr = (bits & crate::value::POINTER_MASK) as usize;
            if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
                && crate::closure::is_closure_ptr(addr)
                && super::global_this::is_unborn_lazy_constructor(addr)
            {
                continue;
            }
            seal_namespace(i, bits);
        }
        super::builtin_proto::seal_object_family(global, GLOBAL_FAMILY);
    }
}

/// Seal the holder of namespace `i`, whose value is `bits`, and publish it.
///
/// # Safety
/// `bits` is the namespace's live value (or no pointer), under the caller's
/// no-move scope.
#[inline(always)]
unsafe fn seal_namespace(i: usize, bits: u64) {
    let name = crate::codegen_abi::BUILTIN_NAMESPACES[i];
    // A constructor without statics has no bag yet: give it one, so
    // a later write lands in a sealed holder.
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr(addr)
    {
        crate::closure::props::ensure_key_store(addr);
    }
    let obj = holder_of_value(bits);
    if obj.is_null() {
        return;
    }
    super::builtin_proto::seal_object_family(obj, FIRST + i);
    if contract_mode() {
        snapshot_members(i, obj);
    }
    trace(name, "sealed", (*obj).parent_class_id);
    if std::ptr::eq(
        holder(i).cast::<u64>(),
        crate::agent_ptrs::PERRY_PATCHED_INTRINSIC.as_ptr(),
    ) {
        // The program rebound the global name before this (lazy) birth:
        // the namespace stays withdrawn.
    } else if super::shapes::is_site_matchable_layout_word((*obj).parent_class_id) {
        crate::agent_ptrs::publish_intrinsic_proto(FIRST + i, obj);
    } else {
        // Its word cannot carry the bit: never pristine.
        crate::agent_ptrs::publish_patched_intrinsic(FIRST + i);
    }
}

/// Seal the holder of the builtin namespace `name` of THIS thread's realm,
/// whose value is `bits`, before the realm global binds it: phase B of a
/// two-phase realm, whose namespaces the realm seal (phase A) did not see.
/// No-op for a name that is no builtin namespace. The caller is the
/// population (a builtin definition, in its no-move window).
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.seal_namespace_value")
)]
#[cold]
#[inline(never)]
pub(crate) fn seal_namespace_value(name: &str, bits: u64) {
    if let Some(i) = crate::codegen_abi::BUILTIN_NAMESPACES
        .iter()
        .position(|listed| *listed == name)
    {
        // SAFETY: the just-built namespace value, in the population's window.
        unsafe { seal_namespace(i, bits) };
    }
}

/// A write reached a sealed holder or the realm global
/// (`builtin_proto::note_sealed_write`). `field` is the inline or spill slot
/// a value store is about to write.
///
/// # Safety
/// `obj` is the live sealed object being written.
#[cold]
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn note_write(
    obj: *mut ObjectHeader,
    family: usize,
    field: Option<usize>,
    site: &'static str,
) {
    if super::own_override::in_builtin_definition() {
        return;
    }
    if family < GLOBAL_FAMILY {
        withdraw(family - FIRST, site);
        return;
    }
    // The realm global: only a namespace binding matters.
    let (keys, _) = layout_keys(obj);
    // A value store names one slot: read the key that owns it once, instead
    // of searching the global's (long) key list for every namespace name.
    // Every global write lands here, so that search would be per-store work.
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let stored_name = match field {
        Some(slot) => property_key_text_of_slot(keys, slot, &mut sso),
        None => None,
    };
    for (i, name) in crate::codegen_abi::BUILTIN_NAMESPACES.iter().enumerate() {
        if !pristine(i) {
            continue;
        }
        // A namespace that is also a lazy family has no holder until its
        // birth: the global binds its unborn constructor.
        let live = holder_is_live(holder(i));
        let unborn_ctor = if live {
            0
        } else {
            unborn_namespace_constructor(name)
        };
        if !live && unborn_ctor == 0 {
            continue;
        }
        let rebound = match field {
            // A value store: the slot of `name`, about to take a new value.
            Some(_) => stored_name
                .is_some_and(|text| crate::string::key_bytes_equal(text, name.as_bytes())),
            // A structural change (key add or delete, descriptor, overflow,
            // relink): does the global still bind `name` to the namespace?
            // A funnel that reports before mutating sees the binding intact;
            // the publication after the change is reported again.
            None => match global_data_binding(obj, name) {
                Some(bits) if live => !std::ptr::eq(holder_of_value(bits), holder(i)),
                Some(bits) => bits != crate::value::js_nanbox_pointer(unborn_ctor as i64).to_bits(),
                None => true,
            },
        };
        if rebound && live {
            withdraw(i, site);
        } else if rebound {
            // Rebound before its birth: withdrawn now, and its birth keeps
            // it withdrawn (`seal_namespace` publishes no pristine holder
            // over the patched stand-in).
            crate::agent_ptrs::publish_patched_intrinsic(FIRST + i);
            trace(name, site, 0);
        }
    }
}

/// The realm's bound, unborn constructor of namespace `name` when it is a
/// lazy family that has not been born yet, else 0.
fn unborn_namespace_constructor(name: &str) -> usize {
    let Some(identity) = crate::object::BuiltinConstructorIdentity::for_name(name) else {
        return 0;
    };
    if crate::array::intrinsic_prototype_addr_if_bound(identity) != 0 {
        return 0;
    }
    crate::array::intrinsic_constructor_addr_if_bound(identity)
}

/// The text of the string property key whose storage slot is `slot`, or
/// `None` when no such key is listed (a symbol or private key, or no key).
/// Scanned back to front like `keys_find_slot_by_bytes`, so a repeated name
/// answers with its most-derived position.
///
/// # Safety
/// `keys` is the live global's key view, under the caller's no-move scope;
/// `sso` outlives the returned text.
unsafe fn property_key_text_of_slot(
    keys: super::ObjectKeys,
    slot: usize,
    sso: &mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Option<&[u8]> {
    if keys.is_null() {
        return None;
    }
    let arr = keys.arr();
    let (slots, len) = super::keys_array_dense_slots(arr);
    if slots.is_null() {
        return None;
    }
    let count = (keys.count() as usize).min(len);
    // A list without slot words stores each key at its own position.
    let (words, written) = super::key_attrs::storage_slot_words(arr);
    let pos = if words.is_null() {
        (slot < count).then_some(slot)?
    } else {
        (0..count).rev().find(|&p| {
            let slot_of = if p < written {
                super::key_attrs::slot_of_word(*words.add(p), p as u32)
            } else {
                p as u32
            };
            slot_of as usize == slot
        })?
    };
    if super::key_attrs::entry_is_private(super::key_attrs::keys_entry(arr, pos as u32)) {
        return None;
    }
    let key = crate::JSValue::from_bits((*slots.add(pos)).to_bits());
    crate::string::js_string_key_bytes(key, sso)
}

/// Set namespace `i`'s bit (or point its slot at the patched stand-in when its
/// holder's word cannot carry it).
#[cold]
#[inline(never)]
unsafe fn withdraw(i: usize, site: &'static str) {
    let p = holder(i) as *mut ObjectHeader;
    if !holder_is_live(p) {
        return;
    }
    let fresh = pristine(i);
    super::shadow::set_bit(p);
    if pristine(i) {
        crate::agent_ptrs::publish_patched_intrinsic(FIRST + i);
    }
    if fresh {
        trace(
            crate::codegen_abi::BUILTIN_NAMESPACES[i],
            site,
            (*p).parent_class_id,
        );
    }
}

/// `PERRY_BUILTIN_PROTO_TRACE=1`: each holder's sealed word and each first
/// withdrawal with its funnel. A program that patches nothing prints only the
/// seals.
#[cold]
#[inline(never)]
fn trace(name: &str, what: &str, word: u32) {
    // SAFETY: a NUL-terminated literal; `getenv` only reads the environment.
    if unsafe { libc::getenv(c"PERRY_BUILTIN_PROTO_TRACE".as_ptr()) }.is_null() {
        return;
    }
    eprintln!("[builtin-namespace] {name} {what} word={word:#x}");
}

/// A guarded namespace site's generic arm, where the callee is read (before
/// the arguments): `globalThis[name]`, the call's `this`.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_builtin_namespace_value(family: u64) -> f64 {
    let family = family as usize;
    let name = match family.checked_sub(FIRST) {
        Some(i) if i < COUNT => crate::codegen_abi::BUILTIN_NAMESPACES[i],
        _ => return f64::from_bits(crate::value::TAG_UNDEFINED),
    };
    let global = crate::object::js_get_global_this();
    // SAFETY: the realm global; the name is a static literal.
    unsafe { super::method_call::spec_get_value(global, name.as_bytes()) }
}

/// The generic arm's callee: `ns[member]` (a nullish `ns` throws node's
/// TypeError). The arm then evaluates the arguments and calls the value with
/// `ns` as `this` (`js_method_call_value`).
///
/// # Safety
/// `member_ptr` holds `member_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_builtin_namespace_member(
    ns: f64,
    member_ptr: *const u8,
    member_len: usize,
) -> f64 {
    super::method_call::spec_get_value(ns, std::slice::from_raw_parts(member_ptr, member_len))
}

/// Contract mode (decision 129 §4.5): a guarded namespace site whose test
/// admitted the intrinsic arm calls this first (`PERRY_CHECK_CONTRACTS` at
/// compile time). A clear bit must mean `globalThis[name]` still names the
/// namespace and `member` is the function the realm sealed (contract runs
/// record it, [`snapshot_members`]) and not an accessor; a member the runtime
/// answers by native dispatch, as on `console`, is absent.
#[unsafe(no_mangle)]
pub extern "C" fn js_builtin_namespace_contract_check(
    family: u64,
    member_ptr: *const u8,
    member_len: usize,
) {
    let family = family as usize;
    if !(FIRST..GLOBAL_FAMILY).contains(&family) {
        return;
    }
    let i = family - FIRST;
    if !pristine(i) {
        violated(i, b"", "the site ran the intrinsic arm with the bit set");
    }
    let p = holder(i);
    if !holder_is_live(p) {
        // Not sealed yet: nothing can have reached the namespace.
        return;
    }
    let name = crate::codegen_abi::BUILTIN_NAMESPACES[i];
    // SAFETY: the realm global and a live holder; `member` is the site's
    // static name.
    unsafe {
        let global = crate::object::js_get_global_this();
        let global = (global.to_bits() & crate::value::POINTER_MASK) as *const ObjectHeader;
        match global_data_binding(global, name) {
            Some(bits) if std::ptr::eq(holder_of_value(bits), p) => {}
            _ => violated(i, b"", "globalThis no longer binds the namespace"),
        }
        let member = std::slice::from_raw_parts(member_ptr, member_len);
        let (keys, _) = layout_keys(p);
        let present = !keys.is_null()
            && super::keys_find_property_slot_by_bytes(keys, keys.count(), member).is_some();
        let now = match own_data(p, member) {
            Some(bits) => function_identity(bits),
            None if present => violated(i, member, "the member is an accessor"),
            None => None,
        };
        let sealed = SNAPSHOT.with(|s| {
            s.borrow()
                .iter()
                .find(|(f, name, _)| *f == i && name.as_slice() == member)
                .and_then(|(_, _, born)| match born {
                    Born::Function(id) => Some(*id),
                    _ => None,
                })
        });
        // A sealed function member must still be that function; a data
        // member (or one the realm never had) is not checked here.
        if let Some(sealed) = sealed
            && now != Some(sealed)
        {
            violated(i, member, "the member is not the function the realm sealed");
        }
    }
}

/// Facts verification: why a call proven to run the realm's own
/// `<namespace>.<member>` would not, if it would not, and what the call reads
/// (`undefined` for a member that is gone). `value` is the callee's value, or
/// `undefined` where the call reads the member. Other members may have
/// changed, so the shadow bit does not answer this.
///
/// The realm's own member may be data (`Object.name`, `Math.PI`): the proven
/// call then throws, so it is the member's value that has to be the realm's.
pub(crate) fn replaced_member(
    family: usize,
    member: &[u8],
    value: f64,
) -> Option<(&'static str, u64)> {
    if !(FIRST..GLOBAL_FAMILY).contains(&family) {
        return None;
    }
    let i = family - FIRST;
    let p = holder(i);
    if !holder_is_live(p) {
        // Not sealed yet: nothing can have reached the namespace.
        return None;
    }
    let value = value.to_bits();
    // SAFETY: a live holder.
    let now = if value == crate::value::TAG_UNDEFINED {
        unsafe { own_data(p, member) }
    } else {
        Some(value)
    };
    SNAPSHOT.with(|s| {
        let s = s.borrow();
        let sealed = s
            .iter()
            .find(|(f, name, _)| *f == i && name.as_slice() == member)
            .map(|(_, _, born)| born);
        match (sealed, now) {
            (Some(born), Some(now)) => born.replaced_by(now).map(|why| (why, now)),
            (Some(_), None) => Some((
                "the member is deleted or an accessor",
                crate::value::TAG_UNDEFINED,
            )),
            // A member the runtime answers by native dispatch (`console`): a
            // value on the holder is the program's unless the runtime
            // provides it.
            (None, Some(now)) => {
                (!crate::builtin_write_guard::is_builtin_function(f64::from_bits(now)))
                    .then_some(("the member is not the runtime's function", now))
            }
            (None, None) => None,
        }
    })
}

#[cold]
fn violated(i: usize, member: &[u8], why: &str) -> ! {
    eprintln!(
        "[contract] Pristine({}) violated at .{}: {why}",
        crate::codegen_abi::BUILTIN_NAMESPACES[i],
        String::from_utf8_lossy(member)
    );
    std::process::abort();
}

/// Namespace, member and value at sealing.
type SealedMember = (usize, Vec<u8>, Born);

/// Contract runs (`PERRY_CHECK_CONTRACTS` in the environment) and
/// facts-verification builds record every member at sealing ([`Born`]), so a
/// site's check can compare the member it is about to bypass with the one the
/// realm installed. Never consulted by anything but
/// [`js_builtin_namespace_contract_check`] and [`replaced_member`].
// Inlined into each seal (the realm seal's loop and phase B's one-namespace
// seal), so that the realm seal stays the one function it was.
#[inline(always)]
fn contract_mode() -> bool {
    // A facts-verification build compares members too ([`replaced_member`]).
    if crate::layout_slot::verifying() {
        return true;
    }
    // SAFETY: a NUL-terminated literal; `getenv` only reads the environment.
    let v = unsafe { libc::getenv(c"PERRY_CHECK_CONTRACTS".as_ptr()) };
    // SAFETY: a non-null `getenv` result is a NUL-terminated string.
    !v.is_null()
        && !matches!(
            unsafe { std::ffi::CStr::from_ptr(v) }.to_bytes(),
            b"" | b"0"
        )
}

thread_local! {
    /// (namespace, member, value) at sealing; checked runs only.
    static SNAPSHOT: std::cell::RefCell<Vec<SealedMember>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A member's value as the realm made it, in a form no collection changes.
enum Born {
    /// A function, by its static record ([`function_identity`]).
    Function(usize),
    /// A string, by its bytes.
    Text(Vec<u8>),
    /// A number, a boolean, `undefined` or `null`, by its bits.
    Immediate(u64),
    /// An object or a symbol. It may move, so only what a call of the member
    /// does with it is kept: it is no function, and the call throws.
    Uncallable,
}

impl Born {
    fn of(bits: u64) -> Self {
        let value = crate::JSValue::from_bits(bits);
        if let Some(id) = function_identity(bits) {
            Born::Function(id)
        } else if value.is_any_string() {
            Born::Text(string_bytes(bits))
        } else if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG {
            Born::Uncallable
        } else {
            Born::Immediate(bits)
        }
    }

    /// Why a member born as `self` is not the realm's own when it reads `now`.
    fn replaced_by(&self, now: u64) -> Option<&'static str> {
        let (own, why) = match self {
            Born::Function(id) => (
                function_identity(now) == Some(*id),
                "the member is not the function the realm made",
            ),
            Born::Text(text) => (
                crate::JSValue::from_bits(now).is_any_string() && string_bytes(now) == *text,
                "the member is not the string the realm made",
            ),
            Born::Immediate(bits) => (
                crate::object::js_object_is(f64::from_bits(*bits), f64::from_bits(now)).to_bits()
                    == crate::value::TAG_TRUE,
                "the member is not the value the realm made",
            ),
            Born::Uncallable => (
                function_identity(now).is_none(),
                "the member is a function where the realm made none",
            ),
        };
        (!own).then_some(why)
    }
}

/// The bytes of the string `bits`.
fn string_bytes(bits: u64) -> Vec<u8> {
    let s = crate::value::js_jsvalue_to_string(f64::from_bits(bits));
    if s.is_null() {
        return Vec::new();
    }
    // SAFETY: a live string, read before anything can collect.
    unsafe {
        std::slice::from_raw_parts(super::string_header_payload(s), (*s).byte_len as usize).to_vec()
    }
}

/// The static function record of a closure value (stable across moves).
fn function_identity(bits: u64) -> Option<usize> {
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let ptr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(ptr) {
        return None;
    }
    crate::closure::closure_info(ptr as *const crate::closure::ClosureHeader)
        .map(|info| info as *const crate::closure::JsFunctionInfo as usize)
}

/// Record namespace `i`'s members (checked runs).
// Inlined into the population (its one-pass copy and its phase copy), as it was
// when the population was its only caller.
#[inline(always)]
unsafe fn snapshot_members(i: usize, holder: *mut ObjectHeader) {
    let names =
        super::js_object_get_own_property_names(crate::value::js_nanbox_pointer(holder as i64));
    let names = (names.to_bits() & crate::value::POINTER_MASK) as *const crate::array::ArrayHeader;
    if names.is_null() {
        return;
    }
    let mut out = Vec::new();
    for k in 0..crate::array::js_array_length(names) {
        let name = crate::array::js_array_get_f64(names, k);
        let bytes = string_bytes(name.to_bits());
        if let Some(bits) = own_data(holder, &bytes) {
            out.push((i, bytes, Born::of(bits)));
        }
    }
    SNAPSHOT.with(|s| s.borrow_mut().extend(out));
}

#[cfg(test)]
#[path = "builtin_namespace_tests.rs"]
mod tests;
