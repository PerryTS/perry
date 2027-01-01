use super::*;

/// The walks find a listed atom by its address, and a text made at run time
/// by the atom table: an atom in a list that the table does not name is a
/// property that `obj[text]` answers `undefined` for. Every way of adding a
/// key ends in a list, so this holds for all of them.
#[cfg(any(test, debug_assertions))]
pub(super) unsafe fn assert_atom_is_tabled(bits: u64, hash: u64) {
    if !crate::value::is_heap_string_bits(bits) {
        return;
    }
    let atom = (bits & POINTER_MASK) as *const crate::StringHeader;
    let text =
        std::slice::from_raw_parts(crate::string::string_data(atom), (*atom).byte_len as usize);
    let tabled = crate::string::atom_lookup(text, hash);
    assert!(
        tabled == Some(atom),
        "a key list holds an atom of {:?} that the atom table does not name ({tabled:?})",
        String::from_utf8_lossy(text)
    );
}

pub(super) unsafe fn derive_word(rec: &ShapeRecord) -> u64 {
    let count = rec.logical_key_count;
    if !positional_layout(rec) {
        return PROBE_READY | PROBE_DECLINE;
    }
    let checked = if rec.summary()
        & (crate::object::key_attrs::SUMMARY_ACCESSOR | crate::object::key_attrs::SUMMARY_PRIVATE)
        != 0
    {
        PROBE_ATTRS
    } else {
        0
    };
    let keys = rec.keys as usize as *const crate::array::ArrayHeader;
    if count == 0 {
        return PROBE_READY | PROBE_ATOMS | checked;
    }
    if keys.is_null() || !super::super::keys_prefix_is_immutable(keys) {
        return PROBE_READY | PROBE_DECLINE;
    }
    let words = crate::array::array_elements_ptr(keys) as *const u64;
    // Canonical words and their hashes: an atom or symbol as it is; a short
    // or plain string as its text's program atom when one exists (a site key
    // is one), else as a TEXT entry indexed under its text's hash, which the
    // cold path compares by text (an atom of that text may be created later:
    // a computed key interns one). So every list of strings and symbols
    // proves absence.
    let mut atoms = true;
    let mut aliased = false;
    let mut canon: Vec<(u64, Option<u64>, bool)> = Vec::with_capacity(count as usize);
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    for i in 0..count as usize {
        let bits = *words.add(i);
        if bits == TAG_HOLE {
            canon.push((bits, None, false));
            continue;
        }
        if let Some(h) = key_word_hash(bits) {
            #[cfg(any(test, debug_assertions))]
            assert_atom_is_tabled(bits, h);
            canon.push((bits, Some(h), false));
            continue;
        }
        let v = crate::JSValue::from_bits(bits);
        let Some(text) = crate::string::js_string_key_bytes(v, &mut sso) else {
            atoms = false;
            canon.push((bits, None, false));
            continue;
        };
        let h = crate::object::key_bytes_hash(text.as_ptr(), text.len());
        aliased = true;
        match crate::string::atom_lookup(text, h) {
            Some(a) if crate::string::is_program_atom(a) => {
                canon.push((STRING_TAG | a as u64, Some(h), false))
            }
            // A TEXT entry: no program atom names the text yet. Its index
            // entry answers a site key by text, so the list still proves
            // absence. A receiver whose reads answer beyond its list (a native
            // alias, a namespace, an exotic read receiver) is not walked from
            // (`inherited::walks_from`); that is decided by its kind and meta,
            // never by how its keys were spelled (DEC 243(5)).
            _ => canon.push((bits, Some(h), true)),
        }
    }
    let flags = PROBE_READY | checked | if atoms { PROBE_ATOMS } else { 0 };
    // A list with accessor or private entries is always indexed: its
    // entries carry which positions a hit may read with one load. So is one
    // that reads a key with one load the unindexed scan cannot
    // (`POSBOUND` is 0 for a list with optional keys, which the probe reads as holes): a
    // key stored at another slot than its position, or at its position past
    // the bound.
    // A function family record is always indexed: its entries are [`INFO_ENTRY`].
    let info = rec.object_kind().is_function_layout();
    let slotted = |i: usize| match canon[i] {
        (w, Some(_), false) if w == *words.add(i) => inline_slot(rec, keys, i as u32),
        _ => None,
    };
    // A data key stored past the inline slots ([`SPILL_LOAD`]): recorded by
    // a list indexed for another reason, never a reason to index one. A
    // function family record's entries stay [`INFO_ENTRY`].
    let spilled = |i: usize| match canon[i] {
        (w, Some(_), false) if !info && w == *words.add(i) => spill_slot(rec, keys, i as u32),
        _ => None,
    };
    let unbounded = |i: usize| {
        i as u32 >= rec.position_bound_raw()
            && (direct_position(rec, keys, i as u32) || slotted(i).is_some())
    };
    // POSBOUND's raw loads cannot serve an encoded slot. The index already
    // expresses which other slots can be loaded or written directly.
    if count <= SCAN_KEYS
        && !aliased
        && checked == 0
        && !info
        && rec.i32_lanes() == 0
        && !(0..count as usize).any(unbounded)
    {
        return flags;
    }
    // At most a quarter of the buckets hold a key: a lookup's first bucket
    // decides it (a hit, or an empty bucket proving the key absent) for all
    // but a few keys, and only those continue to the collision loop
    // (`indexed::continued`, out of line). A list's index is derived once and
    // shared by every receiver of the record.
    // A function-layout list holds runtime atoms under their own words, the
    // precondition of its one reader (`own_store::family_list_position`).
    debug_assert!(!info || (!aliased && canon.iter().all(|&(_, h, text)| h.is_some() && !text)));
    let buckets = (count as usize * 4).next_power_of_two();
    // The blocking entries' hashes (`KeyIndex::blocks`), every one of them.
    let mut blocking: Vec<u64> = Vec::new();
    let mut unknown = false;
    // `(position, index word)` of each public accessor, by position: its
    // pair's storage slot, the same for every receiver, with
    // [`PAIR_SPILLED`] past the inline slots ([`ACCESSOR_ENTRY`]). An
    // accessor blocks a store, so the blocking pass below reads every
    // accessor's attributes once.
    let mut accessor_slots: Vec<(u32, u64)> = Vec::new();
    if rec.summary()
        & (crate::object::key_attrs::SUMMARY_BLOCKS_STORE
            | crate::object::key_attrs::SUMMARY_PRIVATE)
        != 0
    {
        use crate::object::key_attrs::{ENTRY_ACCESSOR_MASK, ENTRY_NON_WRITABLE, ENTRY_PRIVATE};
        for (i, (w, h, text)) in canon.iter().enumerate() {
            if *w == TAG_HOLE {
                continue;
            }
            let entry = crate::object::key_attrs::keys_entry(keys, i as u32);
            if entry & (ENTRY_ACCESSOR_MASK | ENTRY_NON_WRITABLE | ENTRY_PRIVATE) == 0 {
                continue;
            }
            if entry & ENTRY_ACCESSOR_MASK != 0
                && entry & ENTRY_PRIVATE == 0
                && h.is_some()
                && !*text
                && *w == *words.add(i)
            {
                let slot = crate::object::key_attrs::key_storage_slot(keys, i as u32);
                if slot != NO_LOAD {
                    let spilled = if slot < rec.live_inline_slot_count {
                        0
                    } else {
                        PAIR_SPILLED
                    };
                    accessor_slots.push((i as u32, u64::from(slot) | spilled));
                }
            }
            match h {
                Some(h) => blocking.push(*h),
                None => {
                    unknown = true;
                    blocking.clear();
                    break;
                }
            }
        }
    }
    let layout = index_layout(count as usize, buckets, blocking.len());
    let table = std::alloc::alloc(layout) as *mut KeyIndex;
    if table.is_null() {
        std::alloc::handle_alloc_error(layout);
    }
    (*table).mask = (buckets - 1) as u32;
    (*table).count = count;
    (*table)._pad = 0;
    (*table).nblocks = if unknown {
        BLOCKS_UNKNOWN
    } else {
        blocking.len() as u32
    };
    let accessor_slotted = |i: usize| {
        accessor_slots
            .binary_search_by_key(&(i as u32), |&(pos, _)| pos)
            .ok()
            .map(|at| accessor_slots[at].1)
    };
    let block_out = KeyIndex::blocks(table) as *mut u64;
    for (i, h) in blocking.iter().enumerate() {
        *block_out.add(i) = *h;
    }
    let out = (*table).words.as_mut_ptr();
    for (i, _) in canon.iter().enumerate() {
        // An alias entry's word is its program atom; a TEXT entry's is its
        // text's hash, so a bucket compares the text only for a key of the
        // same hash.
        *out.add(i) = match canon[i] {
            (_, Some(h), true) => h,
            (w, _, _) if w != *words.add(i) => w,
            // A function-layout record's entries load nothing: the word is
            // the key itself, which its one reader compares
            // (`own_store::family_list_position`).
            (w, _, _) if info => w,
            _ => match slotted(i) {
                Some(slot) => u64::from(slot),
                None if spilled(i).is_some() => u64::from(spilled(i).unwrap_or(0) | SPILL_LOAD),
                None if !accessor_slots.is_empty() => accessor_slotted(i).unwrap_or(0),
                None => 0,
            },
        };
    }
    // A store may write a key's slot when no entry of the list blocks one,
    // else when the key's own entry is plain writable data.
    let store_plain = |i: usize| {
        rec.summary()
            & (crate::object::key_attrs::SUMMARY_BLOCKS_STORE
                | crate::object::key_attrs::SUMMARY_PRIVATE)
            == 0
            || crate::object::key_attrs::entry_is_plain_writable_data(
                crate::object::key_attrs::keys_entry(keys, i as u32),
            )
    };
    let slots = KeyIndex::buckets(table) as *mut u32;
    for b in 0..buckets {
        *slots.add(b) = u32::MAX;
    }
    for (i, (_, h, text)) in canon.iter().enumerate() {
        let Some(h) = h else {
            continue;
        };
        let mut b = *h as usize & (buckets - 1);
        while *slots.add(b) != u32::MAX {
            b = (b + 1) & (buckets - 1);
        }
        let alias = canon[i].0 != *words.add(i);
        let direct = direct_position(rec, keys, i as u32);
        let inline = !direct && slotted(i).is_some();
        let slot_entry = inline || (!direct && spilled(i).is_some());
        let write = (direct || inline) && store_plain(i);
        *slots.add(b) = i as u32
            | if *text { TEXT_ENTRY } else { 0 }
            | if alias { ALIAS_ENTRY } else { 0 }
            | if write { WRITE_ENTRY } else { 0 }
            | if info && !direct && !slot_entry {
                INFO_ENTRY
            } else {
                0
            }
            | if direct {
                DIRECT_ENTRY
            } else if slot_entry {
                SLOT_ENTRY
            } else if !accessor_slots.is_empty() && accessor_slotted(i).is_some() {
                ACCESSOR_ENTRY
            } else {
                0
            };
    }
    table as u64 | flags
}
