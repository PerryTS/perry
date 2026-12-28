//! When a Map keeps its side indexes, and how an entry gets into them.
use super::*;

/// The side indexes from the entries: exact for a large map, empty for a small
/// one (`used <= SIDE_TABLE_THRESHOLD`), whose lookups scan. No lookup of a
/// small map reads an index, so it keeps none; the insert that makes the map
/// large builds them here.
#[inline(never)]
pub(super) unsafe fn rebuild_indexes(map: *mut MapHeader) {
    let Some(store) = (*map).store.as_mut() else {
        return;
    };
    store.numeric.clear();
    store.strings.clear();
    let before = hash_index_bytes(&store.pointers);
    store.pointers.clear();
    note_index_bytes_changed(before, hash_index_bytes(&store.pointers));
    let used = (*map).used;
    if used > SIDE_TABLE_THRESHOLD {
        let entries = entries_ptr(map);
        let key = |i: u32| ptr::read(entries.add(i as usize * 2));
        // The keys of a map are mostly of one kind: size that kind's index
        // once instead of growing it on the way.
        let last = key(used - 1).to_bits();
        let before = store.index_bytes();
        if is_safe_numeric_key(last) {
            if store.numeric.dense.is_none() {
                store.numeric.hashed.reserve(used as usize);
            }
        } else if is_string_like(last) {
            store.strings.reserve(used as usize);
        } else {
            store.pointers.reserve(used as usize);
        }
        note_index_bytes_changed(before, store.index_bytes());
        for i in 0..used {
            let key = key(i);
            let bits = key.to_bits();
            if bits == MAP_HOLE_KEY_BITS {
                continue;
            }
            if is_safe_numeric_key(bits) {
                store.numeric.insert(NumericKey(bits), i);
            } else if is_string_like(bits) {
                store.index_string_key(bits, i);
            } else {
                store.index_pointer_key(key, i);
            }
        }
    }
    // Array tokens, too, exist for a large map only (#13792).
    rebuild_array_tokens(map);
}

impl MapStore {
    /// The content hash names an entry offset, not a pointer, so no GC move
    /// makes it stale.
    #[inline(always)]
    pub(super) unsafe fn index_string_key(&mut self, key_bits: u64, index: u32) {
        if let Some(h) = string_content_hash(key_bits) {
            self.strings.insert(string_bucket_hash(h), index);
        }
    }

    /// An object, symbol or bigint key, in the GC-rebuilt pointer index (#6084).
    #[inline(always)]
    pub(super) unsafe fn index_pointer_key(&mut self, key: f64, index: u32) {
        let before = hash_index_bytes(&self.pointers);
        self.pointers.insert(MapPtrKey(key), index);
        note_index_bytes_changed(before, hash_index_bytes(&self.pointers));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::string::js_string_from_bytes;

    /// Lookups of a small map scan, so it keeps no index. The entry past the
    /// small extent indexes every live key, a squeeze back to it drops them.
    #[test]
    fn an_index_covers_all_keys_of_a_large_map_and_none_of_a_small_one() {
        let string = |i: u32| {
            let text = format!("a heap string key {i}");
            boxed_heap_string_key(js_string_from_bytes(text.as_ptr(), text.len() as u32))
        };
        let object = |_: u32| {
            let map = js_map_alloc(1);
            crate::value::js_nanbox_pointer(map as i64)
        };
        let keys: Vec<f64> = (0..12)
            .map(|i| match i % 3 {
                0 => i as f64,
                1 => string(i),
                _ => object(i),
            })
            .collect();
        let indexed = |map: *mut MapHeader, key: f64| {
            test_map_numeric_index_contains(map, key)
                || test_map_string_index_contains(map, key)
                || test_map_ptr_index_contains(map, key)
        };
        let map = js_map_alloc(4);
        for (i, &key) in keys[..8].iter().enumerate() {
            js_map_set(map, key, i as f64);
            assert!(!keys.iter().any(|&k| indexed(map, k)), "entry {i}");
            assert_eq!(unsafe { (*(*map).store).index_bytes() }, 0);
        }
        // Deleted while small: the crossing must not index it.
        assert_eq!(js_map_delete(map, keys[1]), 1);
        for (i, &key) in keys.iter().enumerate().skip(8) {
            js_map_set(map, key, i as f64);
        }
        for (i, &key) in keys.iter().enumerate() {
            assert_eq!(indexed(map, key), i != 1, "key {i}");
            let want = if i == 1 {
                TAG_UNDEFINED
            } else {
                (i as f64).to_bits()
            };
            assert_eq!(js_map_get(map, key).to_bits(), want, "key {i}");
        }
        for &key in &keys[4..] {
            js_map_delete(map, key);
        }
        unsafe { compact_if_holey(map) };
        assert!(!keys.iter().any(|&k| indexed(map, k)));
        for i in [0, 2, 3] {
            assert_eq!(js_map_get(map, keys[i]), i as f64);
        }
    }
    /// Every insert entry grows a map from small to large with all its keys.
    #[test]
    fn a_map_filled_through_the_string_entries_finds_every_key() {
        let string = |i: u32| {
            let text = format!("a heap string key {i}");
            js_string_from_bytes(text.as_ptr(), text.len() as u32)
        };
        let keys: Vec<_> = (0..20).map(string).collect();
        // The entry that makes the map large comes through the string entry,
        // through the general one, or both take turns.
        for turn in 0..3 {
            let map = js_map_alloc(4);
            for (i, &key) in keys.iter().enumerate() {
                if turn == 0 || (turn == 2 && i % 2 == 0) {
                    js_map_set_string_i32(map, key, i as i32);
                } else {
                    js_map_set(map, boxed_heap_string_key(key), i as f64);
                }
                for (k, &key) in keys[..=i].iter().enumerate() {
                    let got = js_map_get(map, boxed_heap_string_key(key));
                    assert_eq!(got, k as f64, "turn {turn}, key {k} of {}", i + 1);
                }
            }
            assert_eq!(js_map_size(map), 20);
        }
    }

    /// A key deleted from a map just past the small extent is gone, and the
    /// same key can come back.
    #[test]
    fn a_key_deleted_at_any_size_is_gone_and_can_return() {
        let string = |i: u32| {
            let text = format!("a heap string key {i}");
            boxed_heap_string_key(js_string_from_bytes(text.as_ptr(), text.len() as u32))
        };
        let object = |_: u32| crate::value::js_nanbox_pointer(js_map_alloc(1) as i64);
        let number = |i: u32| f64::from(i) + 0.5;
        let whole = |i: u32| f64::from(i);
        let kinds: [&dyn Fn(u32) -> f64; 4] = [&string, &object, &number, &whole];
        for (kind, key) in kinds.iter().enumerate() {
            for size in 6..=11 {
                let keys: Vec<f64> = (0..size).map(key).collect();
                for gone in 0..keys.len() {
                    let map = js_map_alloc(4);
                    for (i, &key) in keys.iter().enumerate() {
                        js_map_set(map, key, i as f64);
                    }
                    let what = format!("kind {kind}, key {gone} of {size}");
                    assert_eq!(js_map_delete(map, keys[gone]), 1, "{what}");
                    assert_eq!(js_map_has(map, keys[gone]), 0, "{what}");
                    assert_eq!(js_map_delete(map, keys[gone]), 0, "{what}");
                    js_map_set(map, keys[gone], 77.0);
                    assert_eq!(js_map_size(map), size, "{what}");
                    for (i, &key) in keys.iter().enumerate() {
                        let want = if i == gone { 77.0 } else { i as f64 };
                        assert_eq!(js_map_get(map, key), want, "{what}, get {i}");
                    }
                }
            }
        }
    }

    /// Squeezing the deleted entries out leaves no old position in the index.
    #[test]
    fn a_squeezed_large_map_indexes_only_the_new_positions() {
        let map = js_map_alloc(4);
        let keys: Vec<f64> = (0..20)
            .map(|i| {
                let text = format!("a heap string key {i}");
                boxed_heap_string_key(js_string_from_bytes(text.as_ptr(), text.len() as u32))
            })
            .collect();
        for &key in &keys {
            js_map_set(map, key, 1.0);
        }
        for &key in &keys[..10] {
            js_map_delete(map, key);
        }
        unsafe {
            compact_map_entries(map);
            assert_eq!((*map).used, 10);
            for (new, &key) in keys[10..].iter().enumerate() {
                let hash = string_bucket_hash(string_content_hash(key.to_bits()).unwrap());
                let at = |offset: u32| {
                    let strings = &(*(*map).store).strings;
                    strings.find(hash, |i| i == offset).is_some()
                };
                assert!(at(new as u32), "key {new} at its new position");
                assert!(!at(new as u32 + 10), "key {new} at its old position");
            }
        }
    }

    /// An insert into a full map squeezes its deleted entries out first, which
    /// can make a large map small between the lookup and the append.
    #[test]
    fn an_insert_that_squeezes_the_map_keeps_every_key() {
        let key = |i: usize| {
            let text = format!("a heap string key {i}");
            boxed_heap_string_key(js_string_from_bytes(text.as_ptr(), text.len() as u32))
        };
        for full in [16, 32] {
            for gone in 0..=full {
                let map = js_map_alloc(full as u32);
                for i in 0..full {
                    js_map_set(map, key(i), i as f64);
                }
                for i in 0..gone {
                    assert_eq!(js_map_delete(map, key(i)), 1);
                }
                for new in full..full + 12 {
                    js_map_set(map, key(new), new as f64);
                    let what = format!("{gone} of {full} deleted, then key {new}");
                    assert_eq!(js_map_size(map) as usize, new + 1 - gone, "{what}");
                    for i in 0..gone {
                        assert_eq!(js_map_has(map, key(i)), 0, "{what}, key {i}");
                    }
                    for i in gone..=new {
                        assert_eq!(js_map_get(map, key(i)), i as f64, "{what}, key {i}");
                    }
                }
            }
        }
    }

    /// The index keeps 32 hash bits: keys of one length can share them and
    /// still be different keys, up to 8 bytes too.
    #[test]
    fn keys_that_share_their_index_hash_stay_apart() {
        let hash = |text: &str| {
            string_bucket_hash(crate::codegen_abi::string_content_hash(text.as_bytes()))
        };
        for len in [8, 12] {
            let mut seen = std::collections::HashMap::new();
            let mut pairs = Vec::new();
            for n in 0u32.. {
                let text = format!("{n:0len$}");
                if let Some(first) = seen.insert(hash(&text), text.clone()) {
                    pairs.push((first, text));
                    if pairs.len() == 2 {
                        break;
                    }
                }
            }
            let value = |text: &str| {
                boxed_heap_string_key(js_string_from_bytes(text.as_ptr(), text.len() as u32))
            };
            let map = js_map_alloc(16);
            for i in 0..16 {
                js_map_set(map, value(&format!("filler {i}")), -1.0);
            }
            for (i, (first, second)) in pairs.iter().enumerate() {
                assert_eq!(hash(first), hash(second));
                js_map_set(map, value(first), i as f64);
                assert_eq!(js_map_has(map, value(second)), 0, "{second} is not {first}");
                assert_eq!(js_map_get(map, value(second)).to_bits(), TAG_UNDEFINED);
                js_map_set(map, value(second), i as f64 + 10.0);
                assert_eq!(js_map_get(map, value(first)), i as f64);
                assert_eq!(js_map_get(map, value(second)), i as f64 + 10.0);
                assert_eq!(js_map_delete(map, value(first)), 1);
                assert_eq!(js_map_has(map, value(first)), 0);
                assert_eq!(js_map_get(map, value(second)), i as f64 + 10.0);
            }
            assert_eq!(js_map_size(map), 18);
        }
    }
}
