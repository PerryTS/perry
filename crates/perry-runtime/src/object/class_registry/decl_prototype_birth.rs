//! A declared class's prototype object is born in its final shape.
//!
//! `C.prototype` of a declared class is built once per class per agent, on
//! first demand (`state::class_decl_prototype_value`). Its own keys are a fact
//! of the class: `constructor`, then each ClassBody method in definition
//! order, every one `{ writable, !enumerable, configurable }`, each method
//! slot a function object of the method's own body (its closure-convention
//! entry; a ConstFn lane when that body is a permanent image), linked to the
//! parent's prototype. So the shape it ends in is known before the object
//! exists, exactly as a per-evaluation class's prototype template is
//! (`field_get_set/class_object_template.rs`), except that a declared class
//! needs no first build to record it: its static declaration already holds
//! every fact.
//!
//! The birth is therefore one allocation, N slot stores and ONE stamp of the
//! final property shape, which names the link. Publishing the class link then
//! gives the holder the existing private prototype lineage, like any marked
//! chain hop. There is no birth-to-final
//! key-add chain, no attribute claim per key, no relink restamp and no
//! ConstFn relearn, and none of the by-name stores the general path makes
//! (each of which asks whether the object is a class prototype).
//!
//! Accessor pairs carry their key attributes in the final shape too. A class
//! with a method lacking an entry, a method named `constructor`, or a parent without stable
//! identity, takes the general path, which builds the same object key by key.

use super::*;
use crate::codegen_abi::ShapeId;
use crate::object::native_module::MethodBody;

/// The attribute entry of a ClassBody method and of `constructor`:
/// `{ writable: true, enumerable: false, configurable: true }`.
const METHOD_ENTRY: u8 = crate::object::key_attrs::ENTRY_NON_ENUMERABLE;

/// A static request describes a particular parent edge. Read its candidate
/// from the shape when seeded, or from the class's immutable family when no
/// guard needed a seed. Both are existing semantic data, not learned facts.
/// Missing proof takes ordinary prototype birth. This check cannot allocate.
pub(super) fn static_parent_matches(class_id: u32, requested: ShapeId, parent_bits: u64) -> bool {
    use crate::object::shapes::{
        PROTO_ID_CLASS, PROTO_ID_DEFAULT, PROTO_ID_MIXED, shape_record_by_id,
    };
    let declaration = super::declarations::class_declaration(class_id);
    let family_parent = if declaration.is_some_and(|d| !d.instance_layout.is_null()) {
        let Some((_, family)) = crate::object::layout_desc::family_of_class(class_id) else {
            return false;
        };
        // SAFETY: family_of_class validated this program's descriptor and
        // compared its candidate parent with the actual runtime parent.
        Some(unsafe { (*family).parent_class_id })
    } else {
        None
    };
    let candidate = if let Some(shape) = shape_record_by_id(requested) {
        match shape.proto_id() {
            PROTO_ID_DEFAULT => 0,
            pid if (PROTO_ID_CLASS..PROTO_ID_MIXED).contains(&pid) => pid as u32,
            _ => return false,
        }
    } else if let Some(parent) = family_parent {
        parent
    } else {
        return false;
    };
    if family_parent.is_some_and(|parent| parent != candidate)
        || get_parent_class_id(class_id).unwrap_or(0) != candidate
    {
        return false;
    }
    // This indexed identity word is the canonical declaration holder (or
    // this realm's Object.prototype). A fresh evaluation of the same class
    // template, a replaced .prototype, and extends null cannot pass it.
    let canonical = if candidate == 0 {
        // DEFAULT has no identity-word cell. Read the existing intrinsic
        // roots directly: the parent resolver already materialized them.
        // A shape-only sentinel (no constructor) cannot prove this edge.
        // Under a host with more than the published realm, the class's
        // creation realm names it (as for its parent resolution).
        #[cfg(feature = "native-host-objects")]
        if let Some(proto) =
            crate::object::global_this::host_core_intrinsics::creation_realm_object_prototype(
                super::state::class_realm_owner(class_id),
            )
        {
            return crate::value::POINTER_TAG | (proto as u64 & crate::value::POINTER_MASK)
                == parent_bits;
        }
        let ctor = crate::object::OBJECT_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire);
        let proto =
            crate::object::OBJECT_INTRINSIC_PROTO_PTR.load(std::sync::atomic::Ordering::Acquire);
        if ctor == 0 || proto == 0 {
            return false;
        }
        crate::value::POINTER_TAG | (proto as u64 & crate::value::POINTER_MASK)
    } else {
        super::prototype_objects::class_holder_word_selected(candidate)
    };
    canonical == parent_bits && crate::value::JSValue::from_bits(canonical).is_pointer()
}

/// Build class `class_id`'s prototype object in its final shape, linked to
/// `parent_bits` (the parent prototype, NaN-boxed, or `TAG_NULL`), and make it
/// the class's prototype link. `None` (nothing allocated, nothing linked) when
/// the class's prototype is not one its declaration fully describes.
///
/// `class_id` is the prototype's identity id; the caller has minted its class
/// function object and found no prototype linked.
pub(super) fn decl_prototype_born_final(class_id: u32, parent_bits: u64) -> Option<f64> {
    // A class with a computed member installs in ClassBody order as its
    // definition names them (`declarations.rs`): the general path.
    if super::declarations::class_has_computed_members(class_id) {
        return None;
    }
    // Refusing the compiled identity does not invalidate the ordinary born-
    // final builder: it can still derive a shape from the actual parent bits,
    // as it did before a static candidate existed. Preserve that allocation
    // path instead of rebuilding every member through transient key shapes.
    let mut requested = super::declarations::class_birth_layout_request(class_id)
        .filter(|r| static_parent_matches(class_id, r.identity, parent_bits));
    let members = class_prototype_member_names(class_id);
    if members.iter().any(|m| {
        is_constructor_name(&m.name)
            || (!m.accessor
                && m.at
                    .method_index()
                    .and_then(|index| class_method_entry_at(class_id, index))
                    .is_none())
    }) {
        return None;
    }
    // Known-symbol members follow the string members, each at its first
    // definition (`static_prototype::collect` names the same slots).
    let symbols = super::declarations::class_declared_symbol_members(class_id);
    if symbols.iter().any(|s| s.mixed) {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let parent = scope.root_nanbox_u64(parent_bits);
    // The link's identity is the parent's stable serial: mark it as a
    // prototype first (what every link does to its target), before this
    // object exists. A parent with no serial gets a fresh identity per link,
    // which the general path's funnel mints.
    let serial = if parent_bits == crate::value::TAG_NULL {
        Some(crate::object::proto_validity::NULL_PROTOTYPE_SERIAL)
    } else {
        let value = crate::value::JSValue::from_bits(parent_bits);
        if !value.is_pointer() {
            return None;
        }
        // SAFETY: a live prototype value, rooted in `parent`.
        unsafe {
            crate::object::proto_validity::mark_object_as_prototype(
                value.as_pointer::<ObjectHeader>() as usize,
            )
        }
    };
    serial?;

    // The values, in key order: the constructor (the class's pinned function
    // object), then one entry-backed function object per method (cached and
    // kept by the class holder; rooted here too across the allocations
    // below).
    let ctor = class_constructor_ref_value(class_id);
    let mut values = crate::gc::RootedSlice::with_capacity(members.len() + 1);
    values.push(scope.root_nanbox_f64(ctor));
    let mut entries = vec![METHOD_ENTRY];
    for member in &members {
        let name = &member.name;
        if member.accessor {
            let (pair, entry) = decl_accessor_pair_value(class_id, member.at, name)?;
            values.push(scope.root_nanbox_f64(pair));
            entries.push(entry);
            continue;
        }
        let f = class_prototype_method_value_at(class_id, name, member.at.method_index());
        drop_request_without_lane(&mut requested, f);
        values.push(scope.root_nanbox_f64(f));
        entries.push(METHOD_ENTRY);
    }
    let mut symbol_entries = Vec::with_capacity(symbols.len());
    for s in &symbols {
        // SAFETY: a declared symbol: well-known or registered, never freed.
        let display = unsafe { crate::symbol::symbol_function_name(s.sym) };
        if s.accessor {
            let (pair, entry) = decl_accessor_pair_value(class_id, s.at, display.as_bytes())?;
            values.push(scope.root_nanbox_f64(pair));
            symbol_entries.push(entry);
        } else {
            let m = super::declarations::class_method_decl_at(class_id, s.at.method_index()?)?;
            // The entry is this member's own body: it is named `[desc]`.
            let f = crate::object::native_module::class_method_declaration_value_bytes(
                class_method_home_word(class_id),
                display.as_bytes(),
                MethodBody {
                    body: m.code as usize,
                    params: m.param_count,
                    synthetic: m.has_synthetic_arguments(),
                    rest: m.has_rest(),
                    entry: m.entry as usize,
                },
                false,
            );
            drop_request_without_lane(&mut requested, f);
            values.push(scope.root_nanbox_f64(f));
            symbol_entries.push(METHOD_ENTRY);
        }
        crate::symbol::note_symbol_key_installed(s.sym);
    }

    // The canonical key list with its attribute entries. R-CLASS-PROTO-IMAGE:
    // the compiler's image cell of exactly these keys, linked as is;
    // otherwise one edge per key.
    let proof = crate::object::canonical_keys::SharedLayout::shape_cache_entry();
    let imaged = image_key_list(class_id, &members, &symbols, &entries, &symbol_entries);
    let list = scope.root_raw_mut_ptr::<crate::ArrayHeader>(
        imaged.map_or(std::ptr::null_mut(), |keys| keys.as_ptr()),
    );
    let mut cur = imaged.unwrap_or(crate::object::canonical_keys::CanonicalKeys::EMPTY);
    let (entries, symbol_entries) = if imaged.is_some() {
        (Vec::new(), Vec::new())
    } else {
        (entries, symbol_entries)
    };
    for (name, entry) in std::iter::once(b"constructor".as_slice())
        .chain(members.iter().map(|m| m.name.as_slice()))
        .zip(entries)
    {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        // SAFETY: the parent list is rooted in `list`; `extend_key_with_entry`
        // roots its operands across its allocation.
        let next = list.with_mut_ptr(|arr: *mut crate::ArrayHeader| unsafe {
            crate::object::canonical_keys::extend_key_with_entry(
                &proof,
                cur.rooted_at(arr),
                key,
                entry,
            )
        });
        list.set_raw_mut_ptr(next.as_ptr());
        cur = next;
    }
    for (s, entry) in symbols.iter().zip(symbol_entries) {
        let key = crate::JSValue::pointer(s.sym as *const u8);
        // SAFETY: as above; a symbol key allocates nothing it does not root.
        let next = list.with_mut_ptr(|arr: *mut crate::ArrayHeader| unsafe {
            crate::object::canonical_keys::extend_slot(
                &proof,
                cur.rooted_at(arr),
                crate::object::canonical_keys::Appended::Slot(key),
                entry,
            )
        });
        list.set_raw_mut_ptr(next.as_ptr());
        cur = next;
    }
    let count = cur.len();
    if count as usize != values.len() {
        // A duplicate name cannot come from a declaration; refuse rather
        // than stamp a shape whose keys miss a value.
        return None;
    }

    // The object and its values, then the one stamp. Its [[Prototype]] is a
    // fact of that shape (the identity names the parent); a fresh object has
    // no meta record to mirror it in. It is fresh and unobserved, so the link
    // is not prototype surgery and invalidates nothing.
    // Born old and never-move (O3): every site memo that answers from this
    // holder is admitted from its first prime.
    let proto = scope.root_raw_mut_ptr(crate::object::object_alloc_prototype_old(
        super::state::holder_id(class_id),
        count,
    ));
    if proto.with_mut_ptr::<ObjectHeader, _>(|p| p.is_null()) {
        return None;
    }
    if requested.is_some() {
        proto.with_mut_ptr::<ObjectHeader, _>(|p| unsafe {
            crate::object::proto_validity::mark_object_as_prototype(p as usize)
        });
    }
    let parent_bits = parent.get_nanbox_u64();
    let ok = proto.with_mut_ptr(|p: *mut ObjectHeader| unsafe {
        for (slot, value) in values.iter().enumerate() {
            crate::object::slot_store::store_object_field_slot(
                p,
                slot,
                value.get_nanbox_f64().to_bits(),
            );
        }
        let proto_id = if requested.is_some() {
            match get_parent_class_id(class_id) {
                Some(parent) if parent != 0 => {
                    crate::object::shapes::PROTO_ID_CLASS | u64::from(parent)
                }
                _ => crate::object::shapes::PROTO_ID_DEFAULT,
            }
        } else {
            crate::object::shapes::object_proto_id_for(p, parent_bits)
        };
        let stamped = list.with_mut_ptr::<crate::ArrayHeader, _>(|keys| {
            crate::object::shapes::stamp_linked_final_shape_requested(
                p,
                cur.rooted_at(keys),
                count,
                proto_id,
                parent_bits,
                // Slot 0 is `constructor` (a class function object, no lane);
                // a method slot names its body when that body is a permanent
                // image (the stamp asks each slot).
                |slot| {
                    let i = slot as usize;
                    slot != 0
                        && match members.get(i - 1) {
                            Some(m) => !m.accessor,
                            None => !symbols[i - 1 - members.len()].accessor,
                        }
                },
                requested,
            )
        });
        if stamped {
            crate::object::descriptor_state::note_attrs_born_with_keys(p as usize);
        }
        stamped
    });
    // The stamp refuses only facts this builder never produces; the object
    // stays unlinked and unreachable, and the general path builds another.
    if !ok {
        return None;
    }
    crate::gc::runtime_shade_external_edge(parent_bits);
    proto.with_mut_ptr::<ObjectHeader, _>(|p| {
        super::state::class_decl_prototype_object_root_store(class_id, p)
    });
    #[cfg(test)]
    BORN_FINAL_BUILDS.with(|n| n.set(n.get() + 1));
    Some(proto.with_mut_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64)))
}

/// R-CLASS-PROTO-IMAGE: the canonical key list of the prototype of
/// `class_id`, linked from the image cell the compiler emitted for its static
/// content, when that cell lists exactly the keys and attribute entries this
/// builder derives from the declaration: `constructor`, the string members in
/// `members` order, then `symbols`. The link answers the cell, or the list a
/// receiver published first for the same keys. `None` (nothing linked): no
/// cell (no permanent image, no static content), or any disagreement; the
/// caller then grows the list key by key.
fn image_key_list(
    class_id: u32,
    members: &[super::state::ProtoMember],
    symbols: &[super::declarations::DeclaredSymbolMember],
    entries: &[u8],
    symbol_entries: &[u8],
) -> Option<crate::object::canonical_keys::CanonicalKeys> {
    let declaration = super::declarations::class_declaration(class_id)?;
    let cell = declaration.prototype_image_keys;
    if declaration.prototype_keys.is_null() || cell.is_null() {
        return None;
    }
    let count = 1 + members.len() + symbols.len();
    if entries.len() != 1 + members.len() || symbol_entries.len() != symbols.len() {
        return None;
    }
    // SAFETY: codegen emits one key record per slot of the cell, and the cell
    // is an immutable image array (checked before its length is read).
    unsafe {
        if !crate::value::addr_class::realm::is_image_object(cell as usize)
            || (*cell).length as usize != count
        {
            return None;
        }
        let keys = std::slice::from_raw_parts(declaration.prototype_keys, count);
        for (i, key) in keys.iter().enumerate() {
            let entry = if i <= members.len() {
                entries[i]
            } else {
                symbol_entries[i - 1 - members.len()]
            };
            if key.atom.is_null() || key.slot as usize != i || key.attrs != entry {
                return None;
            }
            if i > members.len() {
                continue;
            }
            let atom = &*key.atom;
            let name: &[u8] = if i == 0 {
                b"constructor"
            } else {
                &members[i - 1].name
            };
            if atom.kind != crate::codegen_abi::ATOM_KIND_STRING
                || atom.string.is_null()
                || std::slice::from_raw_parts(
                    crate::string::string_data(atom.string),
                    (*atom.string).byte_len as usize,
                ) != name
            {
                return None;
            }
        }
        // Linking allocates nothing from the heap, as layout registration.
        let _no_gc = crate::gc::GcSuppressScope::new();
        if !crate::object::image_keys::prepare(keys, cell) {
            return None;
        }
        let slots = crate::array::array_elements_ptr(cell) as *const u64;
        for (i, s) in symbols.iter().enumerate() {
            if *slots.add(1 + members.len() + i)
                != crate::JSValue::pointer(s.sym as *const u8).bits()
            {
                return None;
            }
        }
        crate::object::canonical_keys::link_image_list(
            &crate::object::canonical_keys::SharedLayout::shape_cache_entry(),
            keys,
            cell,
        )
    }
}

/// A method body that is not a permanent image (a staticlib or dylib, or
/// `PERRY_CONSTFN_SHAPE=0`) gets no ConstFn lane: the stamp asks each slot,
/// as the general path's lane learning does, so both end in the same shape.
/// The compiler's static identity may name a lane on that slot, so the
/// builder then derives the identity from the actual parent bits instead.
fn drop_request_without_lane(
    requested: &mut Option<crate::codegen_abi::PublishedShape>,
    method: f64,
) {
    // SAFETY: `method` is a live value; reading its info allocates nothing.
    if requested.is_some()
        && unsafe { crate::object::field_rep_store::constfn_store_info(method.to_bits()) }.is_none()
    {
        *requested = None;
    }
}

/// The accessor pair value of the declared halves at `at`, named `name`,
/// and its key entry.
fn decl_accessor_pair_value(
    class_id: u32,
    at: super::declarations::DeclAt,
    name: &[u8],
) -> Option<(f64, u8)> {
    use crate::object::accessor_pair::{Accessor, pair_new};
    use crate::object::key_attrs as ka;
    let scope = crate::gc::RuntimeHandleScope::new();
    let (raw_get, raw_set) = class_own_accessor_ptrs_at(class_id, at)?;
    // The declared prototype belongs to the class's first evaluation.
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let home = |raw| super::borrowed_method::accessor_home(class_id, raw, undefined);
    let compiled = |raw| if home(raw).is_some() { 0 } else { raw };
    let get = scope.root_nanbox_f64(class_accessor_function_value_bytes(
        raw_get,
        false,
        false,
        name,
        None,
        home(raw_get),
    ));
    let set = scope.root_nanbox_f64(class_accessor_function_value_bytes(
        raw_set,
        true,
        false,
        name,
        class_own_setter_length_at(class_id, at),
        home(raw_set),
    ));
    // SAFETY: both halves are rooted across the pair's allocation; the pair
    // is returned before anything else allocates.
    let pair = unsafe {
        pair_new(Accessor {
            get: get.get_nanbox_f64().to_bits(),
            set: set.get_nanbox_f64().to_bits(),
            raw_get: compiled(raw_get),
            raw_set: compiled(raw_set),
            static_get: 0,
            static_set: 0,
        })
    };
    Some((
        crate::value::js_nanbox_pointer(pair as i64),
        METHOD_ENTRY
            | ka::ENTRY_ACCESSOR
            | if raw_get != 0 { ka::ENTRY_HAS_GET } else { 0 }
            | if raw_set != 0 { ka::ENTRY_HAS_SET } else { 0 },
    ))
}

#[cfg(test)]
thread_local! {
    /// Prototypes this thread built born-final (tests prove which path ran).
    pub(super) static BORN_FINAL_BUILDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Is `name` `constructor`? A fixed-size compare, which the optimizer inlines
/// as word compares.
#[inline]
fn is_constructor_name(name: &[u8]) -> bool {
    <&[u8; 11]>::try_from(name).is_ok_and(|name| name == b"constructor")
}
