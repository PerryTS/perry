use super::*;

/// [`perry_probe_get`] for a site that has not tested its receiver (the
/// outlined read, `codegen::full_outline_ic_enabled`): any value bits. A
/// primitive answers a property its intrinsic prototype holds
/// ([`builtin_receiver`]); `TAG_HOLE` for `undefined`, `null` and a native
/// handle.
///
/// # Safety
/// As [`perry_probe_get`], with `obj_bits` any NaN-boxed value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_probe_get_value(
    dir: *const u8,
    obj_bits: u64,
    key_bits: u64,
    hash: u64,
) -> f64 {
    if obj_bits & TAG_MASK != POINTER_TAG {
        /// Object model step 2c: may a family constructor's run of stores, from the
        /// store of key position `pos` (atom hash `hash`) on, fill `obj`'s hole slots
        /// in place, as plain adds in key order? Codegen asks once per run: between
        /// two points where user code can run, nothing can change the answer, so the
        /// run's stores (its keys at increasing positions of the family, `expr/
        /// layout_read.rs`) are plain slot stores while it holds. It holds when
        ///
        /// * `obj` is a family object of class `class_id` (the constructor's) or of
        ///   a family descending from it, at its layout word without the shadow bit
        ///   (no overflow), extensible, not a prototype, and its key at `pos` is the
        ///   store's (codegen gives every such layout the run's keys at the same
        ///   positions and slots);
        /// * from `pos` on, no key is present after a hole (a present key's store
        ///   overwrites it; a hole's is an add with every later key a hole, so in
        ///   key order, and so is every later add of the run); `order_known`
        ///   (nonzero) when codegen proves it: no code since the birth could have
        ///   stored a key;
        /// * no prototype of `obj` intercepts an add of any of the family's keys
        ///   ([`chain_admits_family`]): one record read per hop.
        ///
        /// Its keys then also read as plain data: no accessor on the chain names
        /// one, which is what lets the run read `this.k` without ending it.
        ///
        /// GC leaf: no allocation, no collection, no user code, no throw.
        ///
        /// # Safety
        /// `dir` as for [`perry_probe_get`]; `obj_bits` any NaN-boxed value.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn perry_family_run_admits(
            dir: *const u8,
            obj_bits: u64,
            hash: u64,
            pos: u32,
            order_known: u32,
            class_id: u32,
        ) -> i32 {
            if obj_bits & TAG_MASK != POINTER_TAG {
                return 0;
            }
            let payload = (obj_bits & POINTER_MASK) as usize;
            if payload < perry_abi::RECEIVER_HANDLE_FLOOR {
                return 0;
            }
            let obj = payload as *mut ObjectHeader;
            let word = (*obj).parent_class_id;
            if word & crate::object::overflow::SHADOW_BIT != 0 {
                note_run(1);
                return 0;
            }
            let Some(d) = crate::object::layout_desc::family_desc_of(obj) else {
                note_run(1);
                return 0;
            };
            if !crate::object::layout_desc::family_descends(d, class_id) {
                note_run(2);
                return 0;
            }
            if pos >= d.key_count
                || d.keys.is_null()
                || (*(*d.keys.add(pos as usize)).atom).hash != hash
                || d.slot_count > crate::object::object_inline_capacity(obj)
            {
                note_run(3);
                return 0;
            }
            const _: () = assert!(
                crate::codegen_abi::OBJ_FLAGS_REFUSE_FAMILY_RUN
                    == crate::gc::OBJ_FLAG_FROZEN
                        | crate::gc::OBJ_FLAG_SEALED
                        | crate::gc::OBJ_FLAG_NO_EXTEND
                        | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES
            );
            let gc = crate::gc::header_from_trusted_user_ptr(obj as *const u8);
            if (*gc)._reserved & crate::codegen_abi::OBJ_FLAGS_REFUSE_FAMILY_RUN != 0 {
                note_run(4);
                return 0;
            }
            // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
            if !meta.is_null()
                && ((*meta).overflow != 0
                    || (*meta).flags & crate::object::OBJECT_META_FLAG_IS_PROTOTYPE != 0)
            {
                note_run(4);
                return 0;
            }
            // The order: from `pos` on, no key is present after a hole. The run's
            // store of a present key overwrites it; of a hole, adds it while
            // every later key is a hole, in key order. A run that starts before
            // any code since the birth could run (`order_known`, the
            // constructors' inert prologue) knows it.
            if order_known == 0 {
                let keys = std::slice::from_raw_parts(d.keys, d.key_count as usize);
                // R-HOLES-TRAIL: the property key before `pos` is present (a
                // fill past a hole is out of order).
                if pos != 0
                    && !crate::object::key_attrs::entry_is_private(keys[pos as usize - 1].attrs)
                    && *crate::object::header::object_slot_at(
                        obj,
                        u32::from(keys[pos as usize - 1].off),
                    ) == TAG_HOLE
                {
                    note_run(5);
                    return 0;
                }
                let mut hole = false;
                if keys[pos as usize..].iter().any(|k| {
                    let present =
                        *crate::object::header::object_slot_at(obj, u32::from(k.off)) != TAG_HOLE;
                    let after_hole = present && hole;
                    hole |= !present;
                    after_hole
                }) {
                    note_run(5);
                    if crate::object::layout_desc::family_diag_pairs_on() {
                        crate::object::layout_desc::note_out_of_order_pair(obj, pos);
                    }
                    return 0;
                }
            }
            let r = record_of(dir, LayoutWord(word));
            if r.is_null() {
                note_run(7);
                return 0;
            }
            let admits = chain_admits_family(dir, obj, r, d);
            note_run(if admits { 0 } else { 6 });
            i32::from(admits)
        }

        /// [`perry_family_run_admits`] for an ordinary function constructor's
        /// run of `this.k = v` stores: may the run, from the store of key
        /// position `pos` of constructor layout `desc` on, write each key's slot
        /// in place? It holds when `obj` carries exactly the layout its birth
        /// from `desc` gave it (`function_family_birth::function_birth_record`:
        /// no key added, deleted or redefined since, no overflow), extensible
        /// and not a prototype; every key from `pos` on is a plain optional
        /// slot of its own position with no slot representation; from `pos` on
        /// no key is present after a hole; and no prototype intercepts an add
        /// of any of the layout's keys ([`chain_admits_family`]). The run's
        /// stores then fill holes in key order, or overwrite present data.
        ///
        /// GC leaf: no allocation, no collection, no user code, no throw.
        ///
        /// # Safety
        /// `dir` as for [`perry_probe_get`]; `desc` a function constructor
        /// layout descriptor of this image; `obj_bits` any NaN-boxed value.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn perry_function_run_admits(
            dir: *const u8,
            desc: *const crate::object::layout_desc::PerryLayoutDesc,
            obj_bits: u64,
            pos: u32,
        ) -> i32 {
            if obj_bits & TAG_MASK != POINTER_TAG {
                return 0;
            }
            let payload = (obj_bits & POINTER_MASK) as usize;
            if payload < perry_abi::RECEIVER_HANDLE_FLOOR {
                return 0;
            }
            let Some(gc) = crate::value::addr_class::try_read_gc_header(payload) else {
                return 0;
            };
            if crate::gc_type_is_not_object!(gc.obj_type)
                || gc._reserved & crate::codegen_abi::OBJ_FLAGS_REFUSE_FAMILY_RUN != 0
            {
                return 0;
            }
            let obj = payload as *mut ObjectHeader;
            let d = &*desc;
            if d.variant != crate::codegen_abi::LAYOUT_VARIANT_FUNCTION_CONSTRUCTOR
                || pos >= d.key_count
                || d.keys.is_null()
            {
                return 0;
            }
            // The common refusal first: a receiver no birth from `desc` made
            // (a method's object literal or class instance) has another word
            // than its prototype's birth holder names. The equal word is the
            // whole record test: it is the record registered from `d` (its
            // `key_count` keys, all optional); a fill keeps it, any add,
            // delete, redefinition or overflow moves it.
            let Some(prototype) =
                crate::object::function_family_birth::function_birth_prototype(obj, d)
            else {
                return 0;
            };
            // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj));
            if !meta.is_null()
                && ((*meta).overflow != 0
                    || (*meta).flags
                        & (crate::object::OBJECT_META_FLAG_IS_PROTOTYPE
                            | crate::object::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER)
                        != 0)
            {
                return 0;
            }
            if d.slot_count > crate::object::object_inline_capacity(obj) {
                return 0;
            }
            let keys = std::slice::from_raw_parts(d.keys, d.key_count as usize);
            // R-HOLES-TRAIL: the key before `pos` is present.
            if pos != 0
                && *crate::object::header::object_slot_at(
                    obj,
                    u32::from(keys[pos as usize - 1].off),
                ) == TAG_HOLE
            {
                return 0;
            }
            let mut hole = false;
            for (i, k) in keys.iter().enumerate().skip(pos as usize) {
                if k.attrs != crate::codegen_abi::LAYOUT_KEY_OPTIONAL
                    || k.slot != i as u32
                    || (i < 32 && (d.rep >> (2 * i)) & 0b11 != 0)
                {
                    return 0;
                }
                let present =
                    *crate::object::header::object_slot_at(obj, u32::from(k.off)) != TAG_HOLE;
                if present && hole {
                    return 0;
                }
                hole |= !present;
            }
            // The prototype's desc intercepts no key but `__proto__`, which no
            // family layout names (`ChainDesc::store_clear`): every key of `d`
            // adds. Otherwise the hop walk answers.
            let pd = super::chain_glue::desc_of(prototype);
            if !pd.is_null() && (*pd).store_clear {
                return 1;
            }
            let r = record_of(dir, LayoutWord((*obj).parent_class_id));
            i32::from(!r.is_null() && chain_admits_family(dir, obj, r, d))
        }

        /// `PERRY_PROBE_VERIFY`: the witness of a compiled family slot access
        /// ([`verify::slot`]), emitted only by a compile with the knob set.
        /// GC leaf.
        ///
        /// # Safety
        /// `obj_bits` is the address (or NaN-boxed pointer) of a live object
        /// whose layout word the site just tested.
        #[unsafe(no_mangle)]
        #[inline(never)]
        pub unsafe extern "C" fn perry_family_slot_verify(obj_bits: u64, key_bits: u64, slot: u32) {
            verify::slot(obj_bits, key_bits, slot);
        }

        /// Does any prototype of `obj` (record `r`, a family object of descriptor
        /// `d`) hold an accessor, a non-writable or a private property named like
        /// one of `d`'s keys, or is the chain one the records cannot answer? `true`
        /// when none does. Each hop is decided by its layout word: its record's
        /// attribute summary (a hop with no such entry, the common class prototype
        /// of methods, costs that one test), else the hashes of its blocking entries
        /// that its key index lists, each one probe of `d`'s hash index. A hop with
        /// an overflow (the shadow bit) answers from the overflow's entries. GC leaf.
        unsafe fn chain_admits_family(
            dir: *const u8,
            obj: *const ObjectHeader,
            r: *const ShapeRecord,
            d: &crate::object::layout_desc::PerryLayoutDesc,
        ) -> bool {
            let (mut cur, mut rc) = (obj, r);
            for _ in 0..MAX_HOPS {
                // The builtin prototypes are static layouts: `%Object.prototype%` is
                // a hop like any other, its list complete and its link null.
                if !walks_from(cur, rc) {
                    return false;
                }
                let next = match prototype_of(dir, cur, rc) {
                    Next::Object(p) => p,
                    Next::End => return true,
                    Next::Unknown => return false,
                };
                // A desc whose chain intercepts no key but `__proto__`
                // (`ChainDesc::store_clear`), which no family layout names
                // (codegen `function_families::plan` asserts it), answers every key
                // of `d` at once.
                let pd = super::chain_glue::desc_of(next);
                if !pd.is_null() && (*pd).store_clear {
                    return true;
                }
                let w = (*next).parent_class_id;
                // An unwritten `%Object.prototype%` (its sealed layout's word, no
                // shadow bit) ends the chain and holds one accessor, `__proto__`,
                // which no family layout names.
                if w < crate::object::layout_desc::UNSHADOWED_WORD_END
                    && object_prototype(dir) == Some(next)
                {
                    return true;
                }
                let rn = record_of(dir, LayoutWord(w));
                if rn.is_null() {
                    return false;
                }
                let t = if w & crate::object::overflow::SHADOW_BIT != 0 {
                    crate::object::overflow::table(next)
                } else {
                    std::ptr::null_mut()
                };
                if !if t.is_null() {
                    hop_admits_family(rn, d)
                } else {
                    overflow_admits_family(t, d)
                } {
                    return false;
                }
                cur = next;
                rc = rn;
            }
            false
        }

        /// [`chain_admits_family`]'s test of one hop's record `rn`.
        #[inline(always)]
        unsafe fn hop_admits_family(
            rn: *mut ShapeRecord,
            d: &crate::object::layout_desc::PerryLayoutDesc,
        ) -> bool {
            use crate::object::key_attrs::{
                ENTRY_ACCESSOR_MASK, ENTRY_NON_WRITABLE, ENTRY_PRIVATE, SUMMARY_BLOCKS_STORE,
                SUMMARY_PRIVATE, keys_entry,
            };
            if (*rn).summary() & (SUMMARY_BLOCKS_STORE | SUMMARY_PRIVATE) == 0 {
                return true;
            }
            let word = probe_word(rn);
            if word == 0 || word & PROBE_DECLINE != 0 {
                return false;
            }
            let table = (word & !PROBE_FLAGS) as *const KeyIndex;
            if !table.is_null() {
                let n = (*table).nblocks;
                if n == BLOCKS_UNKNOWN {
                    return false;
                }
                let blocks = KeyIndex::blocks(table);
                return (0..n as usize).all(|i| !desc_holds_hash(d, *blocks.add(i)));
            }
            // A short list the probe scans: its blocking entries by their words.
            let keys = (*rn).keys as usize as *const crate::array::ArrayHeader;
            let words = crate::array::array_elements_ptr(keys) as *const u64;
            for p in 0..(*rn).logical_key_count {
                let bits = *words.add(p as usize);
                if bits == TAG_HOLE
                    || keys_entry(keys, p)
                        & (ENTRY_ACCESSOR_MASK | ENTRY_NON_WRITABLE | ENTRY_PRIVATE)
                        == 0
                {
                    continue;
                }
                match key_word_hash(bits) {
                    Some(h) if !desc_holds_hash(d, h) => {}
                    _ => return false,
                }
            }
            true
        }

        /// [`hop_admits_family`] for a hop with an overflow (`t`), which holds every
        /// own key's attributes in its entries: its attribute summary, else, asked
        /// from `d`'s side, each of `d`'s keys against the table's hash index (a
        /// prototype that gained hundreds of methods costs the handful of `d`'s
        /// keys, not its length). A table no longer than `d`'s key list, or one
        /// that ever held a private name (no index bucket names one), is scanned:
        /// its blocking entries' hashes against `d`'s index.
        #[cold]
        unsafe fn overflow_admits_family(
            t: *const crate::object::overflow::Table,
            d: &crate::object::layout_desc::PerryLayoutDesc,
        ) -> bool {
            use crate::object::key_attrs::{
                ENTRY_ACCESSOR_MASK, ENTRY_NON_WRITABLE, ENTRY_PRIVATE, SUMMARY_BLOCKS_STORE,
                SUMMARY_PRIVATE,
            };
            if (*t).summary & u32::from(SUMMARY_BLOCKS_STORE | SUMMARY_PRIVATE) == 0 {
                return true;
            }
            const BLOCKING: u8 = ENTRY_ACCESSOR_MASK | ENTRY_NON_WRITABLE | ENTRY_PRIVATE;
            if (*t).summary & u32::from(SUMMARY_PRIVATE) == 0
                && !d.keys.is_null()
                && (*t).length > d.key_count
            {
                // A blocking entry named like key `k` of `d` is on the chain of
                // `k`'s hash (`overflow::any_on_hash_chain`); an entry there whose
                // key has no hash declines, as the scan does.
                let keys = std::slice::from_raw_parts(d.keys, d.key_count as usize);
                return !keys.iter().any(|k| {
                    let h = (*k.atom).hash;
                    crate::object::overflow::any_on_hash_chain(t, h, BLOCKING, |key| {
                        key_word_hash(key).is_none_or(|kh| kh == h)
                    })
                });
            }
            for i in 0..(*t).length {
                let key = *crate::object::overflow::key_at(t, i);
                if key == TAG_HOLE
                    || (*crate::object::overflow::attrs_at(t, i) as u8) & BLOCKING == 0
                {
                    continue;
                }
                match key_word_hash(key) {
                    Some(h) if !desc_holds_hash(d, h) => {}
                    _ => return false,
                }
            }
            true
        }

        /// Does descriptor `d` hold a key whose atom hash is `hash`? One probe of
        /// its immutable hash index. Equal hashes answer yes, so a hash collision
        /// declines a run, never admits a wrong one.
        #[inline(always)]
        unsafe fn desc_holds_hash(
            d: &crate::object::layout_desc::PerryLayoutDesc,
            hash: u64,
        ) -> bool {
            if d.index.is_null() {
                return true;
            }
            let mask = d.index_mask as u64;
            let mut at = hash & mask;
            for _ in 0..=mask {
                let pos = *d.index.add(at as usize);
                if pos == u32::MAX {
                    return false;
                }
                if pos < d.key_count && (*(*d.keys.add(pos as usize)).atom).hash == hash {
                    return true;
                }
                at = (at + 1) & mask;
            }
            true
        }

        return builtin_receiver::primitive_get(dir, obj_bits, key_bits, hash);
    }
    let payload = (obj_bits & POINTER_MASK) as usize;
    if payload < perry_abi::RECEIVER_HANDLE_FLOOR {
        return hole();
    }
    perry_probe_get(
        dir,
        (payload - perry_abi::RECEIVER_HANDLE_FLOOR) as i64,
        key_bits,
        hash,
    )
}

/// The canonical word and hash of a computed property key, as a site key
/// would carry them: a property atom or a symbol as it is; a short or plain
/// string as its text's property atom when one exists. `None` for anything
/// else (a number, an object whose ToPropertyKey runs user code, a text no
/// atom names).
#[inline(always)]
pub(super) unsafe fn computed_key(key_bits: u64) -> Option<(u64, u64)> {
    computed_key_in(super::super::ordinary_dir_addr(), key_bits)
}

/// [`computed_key`] with the agent's directory in hand (`dir`, or
/// `PERRY_EMPTY_SHAPE_DIR`, whose index is null: every string key then takes
/// the complete resolution).
#[inline(always)]
pub(super) unsafe fn computed_key_in(dir: *const u8, key_bits: u64) -> Option<(u64, u64)> {
    match key_leaf(dir, key_bits) {
        Some(resolved) => Some(resolved),
        None => computed_key_complete(dir, key_bits),
    }
}

/// [`computed_key`] for the keys the atom index answers without a call: a
/// property atom whose text does not start with a digit (an index-like text
/// starts with one), a heap string through its key word, a short string by
/// its word. `None` for everything else, resolved or not:
/// [`computed_key_complete`] decides those. A leaf, so an entry whose other
/// outcomes are tail calls saves no register for it.
#[inline(always)]
pub(super) unsafe fn key_leaf(dir: *const u8, key_bits: u64) -> Option<(u64, u64)> {
    if crate::value::is_heap_string_bits(key_bits) {
        let s = (key_bits & POINTER_MASK) as *const crate::StringHeader;
        if s.is_null() {
            return None;
        }
        if crate::string::is_property_atom(s) {
            // The byte at the payload's start is inside the allocation for
            // every length (an atom keeps its hash after its text); an empty
            // text whose padding byte reads as a digit only takes the
            // complete resolution.
            if (*crate::string::string_data(s)).wrapping_sub(b'0') < 10 {
                return None;
            }
            return Some((key_bits, crate::string::property_atom_hash(s)));
        }
        let word = (*s).refcount;
        if word < crate::string::KEY_WORD_MIN {
            return None;
        }
        let (a, h) = crate::string::key_word_atom_indexed(super::super::dir_atoms(dir), s, word);
        if a.is_null() {
            return None;
        }
        return Some((STRING_TAG | a as u64, h));
    }
    if crate::value::is_short_string_bits(key_bits) {
        let (len, data) = crate::value::short_string_parts(key_bits);
        if len == 0 || len as usize > crate::value::SHORT_STRING_MAX_LEN {
            return None;
        }
        if (data & 0xFF).wrapping_sub(b'0' as u64) < 10 {
            return None;
        }
        let mut h: u64 = 0xcbf29ce484222325;
        let mut rest = data;
        for _ in 0..len {
            h = (h ^ (rest & 0xFF)).wrapping_mul(0x100000001b3);
            rest >>= 8;
        }
        let a = crate::string::short_key_atom_indexed(super::super::dir_atoms(dir), len, data, h);
        if a.is_null() {
            return None;
        }
        return Some((STRING_TAG | a as u64, h));
    }
    None
}

/// The keyed store's first test (DESIGN_R §3): the key's recorded atom
/// ([`key_leaf`]). `None` is no hit: the keyed store leaves for its
/// complete resolution ([`keyed_complete`]) before the leaf
/// body, so no key is resolved twice. No call.
///
/// # Safety
/// Any value bits; `dir` is this agent's shape directory or the empty one.
#[inline(always)]
pub(crate) unsafe fn keyed_leaf(dir: *const u8, key_bits: u64) -> Option<(u64, u64)> {
    key_leaf(dir, key_bits)
}

/// The keyed store's add for an overflowed receiver whose overflow does
/// not hold `key` ([`super::OwnSet::OverflowMiss`]: the leaf checked the
/// receiver and probed its table). The overflow owns every current own key,
/// so `key` is absent when the layout does not name it either (a deleted
/// layout key is re-added as a reference to its slot, by the complete
/// store), and the add is [`append_admitted`]'s question.
///
/// # Safety
/// `obj` is the leaf's overflowed receiver, `r` its record.
pub(crate) unsafe fn keyed_overflow_append(
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key: u64,
    hash: u64,
) -> bool {
    own_position(r as *mut ShapeRecord, key, hash) == Err(true)
        && append_admitted(super::super::ordinary_dir_addr(), obj, r, key, hash)
}

/// Does record `r` name no key (an empty layout: the object's own keys are
/// exactly its table's entries)?
#[inline(always)]
pub(crate) unsafe fn names_no_key(r: *const ShapeRecord) -> bool {
    (*r).logical_key_count == 0
}

/// May key `key` (a property atom absent from the receiver, hash `hash`) be
/// added to `obj`, whose layout names no key (record `r`), as a plain
/// writable data entry of its table, with no note? The receiver facts of
/// [`append_admitted`], plus: no prototype role and no sealed intrinsic (the
/// table append writes no add note), and no class family (a family record
/// names its descriptor). The chain is answered by its end when it ends at
/// once: a null prototype admits every add; the realm default is
/// `%Object.prototype%`, which blocks no key but `__proto__` while it is the
/// sealed intrinsic on its immutable layout
/// (`descriptor_state::object_proto_may_intercept_any`, one word). Any other
/// prototype (`Object.create(P)`) is asked hop by hop from the current
/// layouts and tables ([`super::write::chain_admits_add`]): a setter, a
/// non-writable key or an exotic object on the chain declines. Reads only.
///
/// # Safety
/// `obj` is a live ordinary receiver, `r` its record, `key` a property atom
/// with hash `hash`.
#[inline(always)]
pub(crate) unsafe fn table_add_admitted(
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key: u64,
    hash: u64,
) -> bool {
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    table_add_admitted_meta(obj, r, key, hash, meta)
}

/// [`table_add_admitted`] with the receiver's meta (null when it has none)
/// already read.
#[inline(always)]
unsafe fn table_add_admitted_meta(
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key: u64,
    hash: u64,
    meta: *const crate::object::ObjectMeta,
) -> bool {
    if !names_no_key(r)
        || !crate::value::is_heap_string_bits(key)
        || hash == super::write::PROTO_KEY_HASH
        || (*obj).class_id == crate::object::NATIVE_MODULE_CLASS_ID
        || (*r).family_desc_index_plus_one() != 0
    {
        return false;
    }
    let first = *crate::string::string_data((key & POINTER_MASK) as *const crate::StringHeader);
    if first < b'a' && lead_refused(first, key) {
        return false;
    }
    let gc = crate::gc::header_from_trusted_user_ptr(obj as *const u8);
    if (*gc)._reserved
        & (crate::gc::OBJ_FLAG_FROZEN
            | crate::gc::OBJ_FLAG_SEALED
            | crate::gc::OBJ_FLAG_NO_EXTEND
            | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS
            | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES
            | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO)
        != 0
    {
        return false;
    }
    let id = crate::object::layout_desc::layout_id_of_word((*obj).parent_class_id);
    if id.wrapping_sub(super::super::SHAPE_ID_BASE) >= (2 << crate::codegen_abi::LAYOUT_BAND_SHIFT)
    {
        return false;
    }
    if !meta.is_null()
        && ((*meta).elements != 0
            || (*meta).flags
                & (crate::object::OBJECT_META_FLAG_IS_PROTOTYPE
                    | crate::object::meta_flags::OBJECT_META_FLAG_SEALED_INTRINSIC
                    | crate::object::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER
                    | crate::object::OBJECT_META_FLAG_NATIVE_ALIAS)
                != 0)
    {
        return false;
    }
    match (*r).proto_id {
        super::super::PROTO_ID_NULL => true,
        super::super::PROTO_ID_DEFAULT => {
            !crate::object::descriptor_state::object_proto_may_intercept_any()
        }
        _ => user_chain_admits_add(obj, r, key, hash),
    }
}

/// [`table_add_admitted`]'s chain below a prototype that is neither null nor
/// the realm default (`Object.create(P)`): every hop's current layout and
/// table ([`super::write::chain_admits_add`]). Out of line, so the default and
/// null arms keep a small frame.
#[inline(never)]
unsafe fn user_chain_admits_add(
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key: u64,
    hash: u64,
) -> bool {
    super::write::chain_admits_add(super::super::ordinary_dir_addr(), obj, r, key, hash)
}

/// The keyed add of an overflowed receiver whose layout names no key
/// ([`super::OwnSet::OverflowMiss`] on an empty layout): the table owns every
/// own key and the leaf's probe of it missed, so the key is absent. With
/// [`table_add_admitted`], the entry is appended in place, or, when the table
/// is full, after it grows (`overflow::grow_append_plain`, the one allocation).
/// No migration (an empty layout has no slot). Answers the stored value;
/// `None` changes nothing.
///
/// # Safety
/// `obj` is the leaf's overflowed receiver, `r` its record, `key` a property
/// atom with hash `hash`.
#[inline(always)]
pub(crate) unsafe fn table_append(
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key: u64,
    hash: u64,
    value: f64,
) -> Option<f64> {
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if meta.is_null() || (*meta).overflow == 0 {
        return None;
    }
    let t = (*meta).overflow as usize as *mut crate::object::overflow::Table;
    if !table_add_admitted_meta(obj, r, key, hash, meta) {
        return None;
    }
    if (*t).length >= (*t).capacity {
        return Some(crate::object::overflow::grow_append_plain(
            obj, key, hash, value,
        ));
    }
    crate::object::overflow::append_plain(t, key, hash, super::store_bits(value));
    Some(value)
}

/// [`append_admitted`] for the keyed store's [`super::OwnSet::Absent`].
///
/// # Safety
/// As for [`append_admitted`].
pub(crate) unsafe fn keyed_add_admitted(
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key: u64,
    hash: u64,
) -> bool {
    append_admitted(super::super::ordinary_dir_addr(), obj, r, key, hash)
}

/// [`computed_key`] in full, for every key [`key_leaf`] does not answer.
#[inline(never)]
pub(super) unsafe fn computed_key_complete(dir: *const u8, key_bits: u64) -> Option<(u64, u64)> {
    if crate::value::is_heap_string_bits(key_bits) {
        let s = (key_bits & POINTER_MASK) as *const crate::StringHeader;
        if s.is_null() {
            return None;
        }
        if crate::string::is_property_atom(s) {
            let text =
                std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize);
            if index_like(text) {
                return None;
            }
            return Some((key_bits, crate::string::property_atom_hash(s)));
        }
        // A shared string that was a key before carries its key word (its
        // text's folded hash; never written for an index-like text): the
        // atom index is probed from the word, no bytes are hashed.
        let word = (*s).refcount;
        let (a, h) = if word >= crate::string::KEY_WORD_MIN {
            crate::string::key_word_atom(super::super::dir_atoms(dir), s, word)
        } else {
            heap_key_first(s)
        };
        if a.is_null() {
            return None;
        }
        return Some((STRING_TAG | a as u64, h));
    }
    if crate::value::is_short_string_bits(key_bits) {
        // A short string's word is its text: hash it from the word (the
        // FNV-1a of `key_bytes_hash`) and find its atom by a word compare.
        let (len, data) = crate::value::short_string_parts(key_bits);
        if len == 0 || len as usize > crate::value::SHORT_STRING_MAX_LEN {
            return computed_key_by_bytes(key_bits);
        }
        let mut h: u64 = 0xcbf29ce484222325;
        let mut rest = data;
        let mut digits = true;
        for _ in 0..len {
            let b = rest & 0xFF;
            h = (h ^ b).wrapping_mul(0x100000001b3);
            digits &= b.wrapping_sub(b'0' as u64) < 10;
            rest >>= 8;
        }
        if digits {
            return None;
        }
        let a = crate::string::short_key_atom(super::super::dir_atoms(dir), len, data, h);
        if a.is_null() {
            return None;
        }
        return Some((STRING_TAG | a as u64, h));
    }
    let h = key_word_hash(key_bits)?;
    Some((key_bits, h))
}

/// The key word and hash of a string value that [`computed_key`] finds no atom
/// for: the value itself. The walks take it like an atom. A key list compares
/// it by text with every entry that is no atom (`text_entry_matches`), an
/// overflow holds atoms only (`overflow::find_bytes`), and a prototype not
/// born yet is asked by the hash: a walk that misses proves absence. `None`
/// for an index-like text, for a name that begins with `#` (no list has the
/// members the complete read finds under it), and for any other value.
///
/// # Safety
/// Any value bits.
#[cold]
#[inline(never)]
pub(crate) unsafe fn unnamed_text_key(key_bits: u64) -> Option<(u64, u64)> {
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let text = crate::string::js_string_key_bytes(crate::JSValue::from_bits(key_bits), &mut sso)?;
    if index_like(text) || text.first() == Some(&b'#') {
        return None;
    }
    Some((
        key_bits,
        crate::object::key_bytes_hash(text.as_ptr(), text.len()),
    ))
}

/// [`computed_key`]'s first sight of plain heap string `s` as a key (no key
/// word yet, or a unique-owner string that never takes one): its atom and
/// hash by its bytes; null for an index-like text and for a text no atom
/// names.
#[cold]
#[inline(never)]
unsafe fn heap_key_first(s: *const crate::StringHeader) -> (*const crate::StringHeader, u64) {
    let text = std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize);
    if index_like(text) {
        return (std::ptr::null(), 0);
    }
    crate::string::key_first_atom(s)
}

/// [`computed_key`] for a string value by its bytes (the forms the word
/// arms above do not take).
#[cold]
#[inline(never)]
unsafe fn computed_key_by_bytes(key_bits: u64) -> Option<(u64, u64)> {
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let text = crate::string::js_string_key_bytes(crate::JSValue::from_bits(key_bits), &mut sso)?;
    if index_like(text) {
        return None;
    }
    let h = crate::object::key_bytes_hash(text.as_ptr(), text.len());
    let a = crate::string::atom_lookup(text, h)?;
    crate::string::is_property_atom(a).then_some((STRING_TAG | a as u64, h))
}

/// Is `key_bits` a string value whose text is a property key the keyed
/// probe resolves (not index-like)? Then a store may mint its atom
/// (`string::property_atom_from_value`) and ask the probe with it. Allocates
/// nothing.
///
/// # Safety
/// Any value bits.
#[cold]
#[inline(never)]
pub(crate) unsafe fn store_key_mintable(key_bits: u64) -> bool {
    if !crate::value::is_string_bits(key_bits) {
        return false;
    }
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    match crate::string::js_string_key_bytes(crate::JSValue::from_bits(key_bits), &mut sso) {
        Some(text) => !index_like(text),
        None => false,
    }
}

/// `obj[key]` for a computed `key` (a string or symbol value): the probe
/// with the key's atom, or `TAG_HOLE` for the site's complete keyed read.
///
/// # Safety
/// `dir` as for [`perry_probe_get`]; any value bits.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_probe_get_keyed(
    dir: *const u8,
    obj_bits: u64,
    key_bits: u64,
) -> f64 {
    if obj_bits & TAG_MASK != POINTER_TAG {
        return hole();
    }
    let payload = (obj_bits & POINTER_MASK) as usize;
    if payload < perry_abi::RECEIVER_HANDLE_FLOOR {
        return hole();
    }
    // The hit path is a leaf: the key from the atom index, then the probe's
    // own leaf; every other key is one tail call.
    let Some((key, hash)) = key_leaf(dir, key_bits) else {
        return get_keyed_resolving(dir, payload, key_bits);
    };
    probe_get(
        dir,
        (payload - perry_abi::RECEIVER_HANDLE_FLOOR) as i64,
        key,
        hash,
    )
}

/// [`perry_probe_get_keyed`] for a key [`key_leaf`] does not answer.
#[inline(never)]
unsafe extern "C" fn get_keyed_resolving(dir: *const u8, payload: usize, key_bits: u64) -> f64 {
    let Some((key, hash)) = computed_key_complete(dir, key_bits) else {
        return unnamed_get(payload, key_bits);
    };
    probe_get(
        dir,
        (payload - perry_abi::RECEIVER_HANDLE_FLOOR) as i64,
        key,
        hash,
    )
}

/// `counts[word]` for a word no atom names: `undefined` when the walk proves
/// that no object of the chain has it, else the complete read's.
#[inline(never)]
unsafe fn unnamed_get(payload: usize, key_bits: u64) -> f64 {
    if let Some((bits, hash)) = unnamed_text_key(key_bits)
        && let lookup::Own::Absent =
            lookup::find(payload as *const ObjectHeader, lookup::Key { bits, hash })
    {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    hole()
}

/// What the own-slot leaf ([`own_slot_holds`]) found for one own key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnSlot {
    /// An own inline slot of the receiver holds the key.
    Holds,
    /// The receiver's word names no ordinary record (a function object, an
    /// array or another exotic): the caller's out-of-line no-record arm
    /// answers ([`no_record_presence`]), so neither this leaf nor a receiver
    /// with a record pays its tests.
    NoRecord,
    /// The leaf decides nothing: the presence walk answers.
    Unknown,
}

/// What a function object's family record proves about one own key
/// ([`own_store::family_own_presence`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    /// An own key of the receiver.
    Present,
    /// No own key of the receiver (the keyed family record lists every own
    /// key). Not absence on the chain.
    Absent,
    /// The record cannot say: the presence walk answers.
    Unknown,
}

/// Does the object `obj` hold `key` (a resolved key word) in an own inline
/// slot that is not a hole? The keyed read's own-slot arm asked for presence:
/// an unindexed ready list (no accessor, no private name), the key at a
/// position below the record's position bound, no overflow
/// ([`OwnSlot::Holds`]). A word with no ordinary record is
/// [`OwnSlot::NoRecord`]: the caller's no-record arm tells a function
/// object's family record or store from any other exotic, out of line, so
/// this leaf keeps no frame. [`OwnSlot::Unknown`] decides nothing: the
/// presence walk answers.
#[inline(always)]
pub(super) unsafe fn own_slot_holds(dir: *const u8, obj: *const ObjectHeader, key: u64) -> OwnSlot {
    if (*obj).class_id == crate::object::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID {
        return OwnSlot::Unknown;
    }
    let word = (*obj).parent_class_id;
    if word & crate::object::overflow::SHADOW_BIT != 0 {
        return OwnSlot::Unknown;
    }
    let r = record_of(dir, LayoutWord(word));
    if r.is_null() {
        return OwnSlot::NoRecord;
    }
    let probe = (*r).probe;
    if probe & (PROBE_READY | PROBE_DECLINE | PROBE_CHECKED) != PROBE_READY
        || probe & !PROBE_FLAGS != 0
    {
        return OwnSlot::Unknown;
    }
    // A list of no keys may have no key array at all: its bound is 0.
    let bound = (*r).position_bound_raw();
    if bound == 0 {
        return OwnSlot::Unknown;
    }
    let count = (*r).logical_key_count;
    let words = crate::array::array_elements_ptr((*r).keys as usize as *const _) as *const u64;
    let mut pos = 0u32;
    while pos < count {
        if *words.add(pos as usize) == key {
            break;
        }
        pos += 1;
    }
    // A miss leaves `pos == count`, and the bound never exceeds the count.
    if pos >= bound {
        return OwnSlot::Unknown;
    }
    if *((obj as *const u8).add(std::mem::size_of::<ObjectHeader>() + pos as usize * 8)
        as *const u64)
        == TAG_HOLE
    {
        return OwnSlot::Unknown;
    }
    OwnSlot::Holds
}

/// What the receiver of an [`OwnSlot::NoRecord`] is, for the has-own and
/// `in` operators' no-record arms ([`no_record_presence`]).
#[derive(Clone, Copy)]
pub(crate) enum NoRecord {
    /// A function object on its own family word: what its family record
    /// proves about the own key ([`own_store::family_own_presence`]).
    Family(Presence),
    /// A function object off its family word (a store, a built-in or a
    /// class): its store's walk answers ([`no_record_store_has`]).
    Store,
    /// Any other receiver: the presence walk answers nothing at its first
    /// hop, so the complete operation answers.
    Other,
}

/// [`own_slot_holds`]'s [`OwnSlot::NoRecord`] answered for the receiver of
/// a resolved [`keyed_presence_key`] (`obj_bits`, key `key`, hash `hash`):
/// the presence walk's first hop on a word with no ordinary record, taken
/// once (the family word test, then the closure test), so a class or a
/// store function goes to its store's walk with no second dispatch.
///
/// # Safety
/// `obj_bits`, `key` and `hash` as [`keyed_presence_key`] passed and
/// returned them; `dir` is this agent's shape directory or the empty one.
#[inline(always)]
pub(crate) unsafe fn no_record_presence(
    dir: *const u8,
    obj_bits: u64,
    key: u64,
    hash: u64,
) -> NoRecord {
    let obj = (obj_bits & POINTER_MASK) as usize as *const ObjectHeader;
    if crate::closure::shape::is_own_family_word((*obj).parent_class_id) {
        return NoRecord::Family(own_store::family_own_presence(dir, obj, key, hash));
    }
    if own_store::maybe_store_closure(obj) {
        NoRecord::Store
    } else {
        NoRecord::Other
    }
}

/// [`no_record_presence`] with this agent's directory, for the `in`
/// operator's no-record arm.
///
/// # Safety
/// As [`no_record_presence`].
#[inline(always)]
pub(crate) unsafe fn in_no_record_presence(obj_bits: u64, key: u64, hash: u64) -> NoRecord {
    no_record_presence(super::super::ordinary_dir_addr(), obj_bits, key, hash)
}

/// [`no_record_store_has`] on the chain with this agent's directory, for
/// the `in` operator's store arm.
///
/// # Safety
/// As [`no_record_store_has`].
#[inline(always)]
pub(crate) unsafe fn in_store_has(obj_bits: u64, key: u64, hash: u64) -> i32 {
    no_record_store_has::<false>(super::super::ordinary_dir_addr(), obj_bits, key, hash)
}

/// [`NoRecord::Store`]: the store's walk for the resolved key `key` (hash
/// `hash`), own only or on the chain (`OWN_ONLY`). The answers of
/// [`super::probe_has`]: 1 present, 0 absent, -1 the complete operation
/// answers.
///
/// # Safety
/// As [`no_record_presence`], which answered [`NoRecord::Store`].
#[inline(always)]
pub(crate) unsafe fn no_record_store_has<const OWN_ONLY: bool>(
    dir: *const u8,
    obj_bits: u64,
    key: u64,
    hash: u64,
) -> i32 {
    super::has::store_has::<OWN_ONLY>(
        dir,
        (obj_bits & POINTER_MASK) as usize as *const ObjectHeader,
        key,
        hash,
    )
}

/// The `in` leaf's answer ([`in_keyed_leaf`]).
#[derive(Clone, Copy)]
pub(crate) enum InLeaf {
    /// An own slot holds the key: present.
    Present,
    /// A receiver whose word names no ordinary record, the key resolved
    /// (its word and hash): the no-record arm answers, out of line
    /// ([`no_record_presence`]).
    NoRecord(u64, u64),
    /// The miss: the resolved key word and its hash for [`in_keyed_miss`],
    /// or `(0, 0)` when the leaf resolved nothing.
    Miss(u64, u64),
}

/// `key in obj` through the probe, the leaf half: the key resolved once by
/// [`key_leaf`]; an own key in a slot of the receiver answers
/// [`InLeaf::Present`] with no call; a receiver with no ordinary record is
/// [`InLeaf::NoRecord`]. Otherwise [`InLeaf::Miss`]: the resolved key
/// word and its hash for [`in_keyed_miss`], or `(0, 0)` when the leaf
/// resolved nothing (not a pointer receiver, or a key only the complete
/// resolution answers). The caller ends in ONE call that runs the walk, so a
/// miss pays one frame.
///
/// # Safety
/// Any value bits.
#[inline(always)]
pub(crate) unsafe fn in_keyed_leaf(obj_bits: u64, key_bits: u64) -> InLeaf {
    keyed_presence_leaf(super::super::ordinary_dir_addr(), obj_bits, key_bits)
}

/// [`in_keyed_leaf`] with the agent's directory in hand (`dir`, or
/// `PERRY_EMPTY_SHAPE_DIR`: its index and rows are empty, so the leaf
/// resolves no text key and holds no record). The own-slot answer is the
/// same for `in` and has-own: an own key is present for both.
///
/// # Safety
/// Any value bits; `dir` is this agent's shape directory or the empty one.
#[inline(always)]
pub(crate) unsafe fn keyed_presence_leaf(dir: *const u8, obj_bits: u64, key_bits: u64) -> InLeaf {
    let Some((key, hash)) = keyed_presence_key(dir, obj_bits, key_bits) else {
        return InLeaf::Miss(0, 0);
    };
    match keyed_own_slot(dir, obj_bits, key) {
        OwnSlot::Holds => InLeaf::Present,
        OwnSlot::NoRecord => InLeaf::NoRecord(key, hash),
        OwnSlot::Unknown => InLeaf::Miss(key, hash),
    }
}

/// [`keyed_presence_leaf`]'s first half: `obj_bits` a pointer above the
/// handle floor and the key resolved by [`key_leaf`], its key word and hash.
/// `None`: only the complete operation answers.
///
/// # Safety
/// Any value bits; `dir` is this agent's shape directory or the empty one.
#[inline(always)]
pub(crate) unsafe fn keyed_presence_key(
    dir: *const u8,
    obj_bits: u64,
    key_bits: u64,
) -> Option<(u64, u64)> {
    if obj_bits & TAG_MASK != POINTER_TAG
        || ((obj_bits & POINTER_MASK) as usize) < perry_abi::RECEIVER_HANDLE_FLOOR
    {
        return None;
    }
    key_leaf(dir, key_bits)
}

/// [`keyed_presence_leaf`]'s second half: what the own-slot leaf
/// ([`own_slot_holds`]) found for `key` on the receiver of a resolved
/// [`keyed_presence_key`].
///
/// # Safety
/// `obj_bits` and `key` as [`keyed_presence_key`] passed and returned them.
#[inline(always)]
pub(crate) unsafe fn keyed_own_slot(dir: *const u8, obj_bits: u64, key: u64) -> OwnSlot {
    own_slot_holds(
        dir,
        (obj_bits & POINTER_MASK) as usize as *const ObjectHeader,
        key,
    )
}

/// The miss of [`in_keyed_leaf`]: the presence walk for the resolved key
/// `key` (nonzero only when `obj_bits` is a pointer above the handle floor),
/// else [`super::probe_has`] in full. The answers of `probe_has`.
///
/// # Safety
/// Any value bits; `key` and `hash` from [`in_keyed_leaf`].
#[inline(always)]
pub(crate) unsafe fn in_keyed_miss(obj_bits: u64, key_bits: u64, key: u64, hash: u64) -> i32 {
    if key == 0 {
        return super::probe_has(obj_bits, key_bits, false);
    }
    let payload = (obj_bits & POINTER_MASK) as usize;
    super::probe_has_walk(
        super::super::ordinary_dir_addr(),
        payload,
        key,
        hash,
        true,
        false,
    )
}

/// What the keyed store probe ([`probe_store_keyed`]) did with
/// `obj[key] = value`.
pub(crate) enum KeyedStore {
    /// Stored: `key` is the receiver's own plain writable data property (an
    /// inline slot or an overflow entry), one barriered store.
    Stored,
    /// Nothing stored: the receiver's complete own list proves the key (this
    /// atom) absent, the receiver may grow and nothing on its prototype
    /// chain intercepts the add. The caller appends the atom to the
    /// receiver's overflow (a computed key makes no layout transition, §3.3).
    Append(*mut ObjectHeader, u64),
    /// Nothing stored: the complete store continues with this key (the key's
    /// atom: the same property, resolved once).
    Complete(u64),
    /// Nothing stored: the key has no atom (a text no atom names yet, an
    /// index-like text, or not a string or symbol at all).
    Unresolved,
}

/// `obj[key] = value` for a computed `key`: one key resolution, then the
/// store probe's plan for the receiver, for an overwrite and for an add
/// alike.
///
/// GC leaf: no allocation on the heap, no collection, no user code.
///
/// # Safety
/// Any value bits.
#[inline(always)]
pub(crate) unsafe fn probe_store_keyed(obj_bits: u64, key_bits: u64, value: f64) -> KeyedStore {
    let dir = super::super::ordinary_dir_addr();
    let Some((key, hash)) = computed_key_in(dir, key_bits) else {
        return KeyedStore::Unresolved;
    };
    probe_store_atom(dir, obj_bits, key, hash, value)
}

/// The keyed store's complete resolution, for a key [`keyed_leaf`] resolved no
/// atom for (the leaf is not run twice): the key's atom and hash, which
/// [`probe_store_atom`] continues from.
///
/// # Safety
/// As for [`keyed_leaf`].
#[inline(always)]
pub(crate) unsafe fn keyed_complete(dir: *const u8, key_bits: u64) -> Option<(u64, u64)> {
    computed_key_complete(dir, key_bits)
}

/// [`probe_store_keyed`] for a resolved key (`key`, its atom, and `hash`).
///
/// # Safety
/// Any value bits; `dir` is the agent's shape directory.
#[inline(always)]
pub(crate) unsafe fn probe_store_atom(
    dir: *const u8,
    obj_bits: u64,
    key: u64,
    hash: u64,
    value: f64,
) -> KeyedStore {
    match super::set_plan(dir, obj_bits, key, hash, value) {
        super::SetPlan::Stored(stored) if stored != 0 => KeyedStore::Stored,
        super::SetPlan::Add(obj, r, _) => {
            if append_admitted(dir, obj, r, key, hash) {
                KeyedStore::Append(obj, key)
            } else {
                KeyedStore::Complete(key)
            }
        }
        // A decline: an overflowed receiver whose overflow does not hold the
        // key is the same add.
        super::SetPlan::Stored(_) => match overflowed_append(dir, obj_bits, key, hash) {
            Some(obj) => KeyedStore::Append(obj, key),
            None => KeyedStore::Complete(key),
        },
    }
}

/// [`KeyedStore::Append`] for a receiver that has an overflow already: the
/// overflow owns every current own key, so a key it does not hold, which the
/// layout does not name either (a deleted layout key is re-added as a
/// reference to its slot, by the complete store), is absent, and the add is
/// [`append_admitted`]'s question. `None` for every other decline of the
/// store probe.
#[inline(never)]
unsafe fn overflowed_append(
    dir: *const u8,
    obj_bits: u64,
    key: u64,
    hash: u64,
) -> Option<*mut ObjectHeader> {
    if obj_bits & TAG_MASK != POINTER_TAG {
        return None;
    }
    let payload = (obj_bits & POINTER_MASK) as usize;
    if payload < perry_abi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    let obj = payload as *mut ObjectHeader;
    let word = (*obj).parent_class_id;
    if word & crate::object::overflow::SHADOW_BIT == 0 {
        return None;
    }
    let r = record_of(dir, LayoutWord(word));
    if r.is_null() || !(*r).kind_is(super::super::ShapeObjectKind::Ordinary) {
        return None;
    }
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if meta.is_null() || (*meta).overflow == 0 {
        return None;
    }
    let t = (*meta).overflow as usize as *mut crate::object::overflow::Table;
    if crate::object::overflow::find_hashed(t, key, hash).is_some()
        || own_position(r, key, hash) != Err(true)
    {
        return None;
    }
    append_admitted(dir, obj, r, key, hash).then_some(obj)
}

/// May `obj` (record `r`, whose complete own list proves `key` absent; no
/// overflow) take string atom `key` as a new own data property in its
/// overflow? The receiver facts the dynamic store asks
/// (`shape_store::try_dynamic_store`: an ordinary, extensible realm-default
/// or null-prototype bag with no descriptors and no exotic surface, a key
/// that is not `__proto__`, a private name or digit-led), read from the
/// header, the record and the meta the probe already holds, and the chain's
/// answer from the layouts ([`super::write::chain_admits_add`]). A family
/// object and a stable-tombstone receiver have their own add paths. `false`
/// decides nothing: the complete store asks again by name.
#[inline(never)]
unsafe fn append_admitted(
    dir: *const u8,
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key: u64,
    hash: u64,
) -> bool {
    if !crate::value::is_heap_string_bits(key) || hash == super::write::PROTO_KEY_HASH {
        return false;
    }
    let first = *crate::string::string_data((key & POINTER_MASK) as *const crate::StringHeader);
    if first < b'a' && lead_refused(first, key) {
        return false;
    }
    let gc = crate::gc::header_from_trusted_user_ptr(obj as *const u8);
    if (*gc)._reserved
        & (crate::gc::OBJ_FLAG_FROZEN
            | crate::gc::OBJ_FLAG_SEALED
            | crate::gc::OBJ_FLAG_NO_EXTEND
            | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS
            | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES
            | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO)
        != 0
        || (*obj).class_id == crate::object::NATIVE_MODULE_CLASS_ID
        || crate::object::layout_desc::is_family_object(obj)
        || !matches!(
            (*r).proto_id,
            super::super::PROTO_ID_DEFAULT | super::super::PROTO_ID_NULL
        )
    {
        return false;
    }
    let id = crate::object::layout_desc::layout_id_of_word((*obj).parent_class_id);
    if id.wrapping_sub(super::super::SHAPE_ID_BASE) >= crate::codegen_abi::LAYOUT_RECORD_SPAN {
        return false;
    }
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if !meta.is_null()
        && ((*meta).elements != 0
            || (*meta).flags
                & (crate::object::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER
                    | crate::object::OBJECT_META_FLAG_NATIVE_ALIAS)
                != 0)
    {
        return false;
    }
    super::write::chain_admits_add(dir, obj, r, key, hash)
}

/// The store twin of [`perry_probe_get_keyed`]: `obj[key] = value` for a
/// computed `key` (a string or symbol value), by the store probe
/// ([`perry_probe_set`]) with the key's atom. `true` when it stored; `false`
/// for everything the complete `[[Set]]` must do (an index-like or
/// uninterned key, and every decline of the store probe).
///
/// GC leaf: no allocation on the heap, no collection, no user code.
///
/// # Safety
/// `dir` as for [`perry_probe_get`]; any value bits.
pub(crate) unsafe fn probe_set_keyed(
    dir: *const u8,
    obj_bits: u64,
    key_bits: u64,
    value: f64,
) -> bool {
    let Some((key, hash)) = computed_key(key_bits) else {
        return false;
    };
    perry_probe_set(dir, obj_bits, key, hash, value) == 1
}

/// Whether a table admission refuses a name whose lead `first` sorts below
/// `a` (lower-case leads, the common case, are admitted by one compare): `#`
/// and digit names unread, a `_`-led name when it is a hidden runtime name.
/// The plain appends behind the admission write no
/// `key_attrs::TABLE_KEY_HIDDEN` bit.
#[inline(always)]
unsafe fn lead_refused(first: u8, key: u64) -> bool {
    first == b'#' || first.is_ascii_digit() || (first == b'_' && underscore_name_is_internal(key))
}

#[cold]
#[inline(never)]
unsafe fn underscore_name_is_internal(key: u64) -> bool {
    crate::object::key_attrs::key_name_bits(key) != 0
}
