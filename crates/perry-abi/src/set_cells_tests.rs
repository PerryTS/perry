use super::*;

fn position_of(index: &OwnedSetIndex, hash: u32, slot: u32) -> Option<usize> {
    let buckets = index.buckets();
    let mask = buckets.len() - 1;
    let mut pos = hash as usize & mask;
    while buckets[pos].index != SET_INDEX_EMPTY {
        if buckets[pos].hash == hash && buckets[pos].index == slot {
            return Some(pos);
        }
        pos = (pos + 1) & mask;
    }
    None
}

#[test]
fn an_index_holds_twice_its_size_in_power_of_two_buckets_and_at_least_16() {
    assert_eq!(OwnedSetIndex::new(0).buckets().len(), 16);
    assert_eq!(OwnedSetIndex::new(9).buckets().len(), 32);
    let index = OwnedSetIndex::new(9);
    assert_eq!(
        index.byte_len(),
        core::mem::size_of::<OwnedSetIndex>() + 32 * 8
    );
}

#[test]
fn a_set_gets_an_index_only_once_it_outgrows_the_scan() {
    let small = (0..SMALL_SET_SCAN_MAX).map(|slot| (slot * 7, slot));
    assert!(OwnedSetIndex::from_insertions(small).is_none());

    // Born sized for the crossing size, as a heap birth is: 32 buckets, not 16.
    let born = OwnedSetIndex::from_insertions((0..9).map(|slot| (slot, slot))).unwrap();
    assert_eq!(born.buckets().len(), 32);

    let index = OwnedSetIndex::from_insertions((0..12).map(|slot| (slot * 7, slot))).unwrap();
    assert_eq!(index.live_len(), 12);
    assert_eq!(index.occupied_len(), 12);
    assert_eq!(index.buckets().len(), 32);
    for slot in 0..12 {
        assert!(position_of(&index, slot * 7, slot).is_some());
    }
}

#[test]
fn colliding_hashes_probe_to_the_next_free_bucket() {
    let mut index = OwnedSetIndex::new(0);
    index.insert_hash(3, 10);
    index.insert_hash(3, 11);
    index.insert_hash(19, 12);
    assert_eq!(position_of(&index, 3, 10), Some(3));
    assert_eq!(position_of(&index, 3, 11), Some(4));
    assert_eq!(position_of(&index, 19, 12), Some(5));
}

#[test]
fn a_removed_bucket_is_a_tombstone_that_keeps_probes_going_and_is_reused() {
    let mut index = OwnedSetIndex::new(0);
    index.insert_hash(3, 10);
    index.insert_hash(3, 11);
    index.remove_bucket(3);
    assert_eq!(index.live_len(), 1);
    assert_eq!(index.occupied_len(), 2);
    assert_eq!(position_of(&index, 3, 11), Some(4));

    index.insert_hash(3, 12);
    assert_eq!(position_of(&index, 3, 12), Some(3));
    assert_eq!(index.live_len(), 2);
    assert_eq!(index.occupied_len(), 2);
}

#[test]
fn a_full_index_doubles_and_a_tombstoned_one_rehashes_in_place() {
    // 11 entries fill a 16-bucket index to just below three quarters.
    let mut grown = OwnedSetIndex::new(0);
    for slot in 0..11 {
        grown.insert_hash(slot, slot);
    }
    assert_eq!(grown.buckets().len(), 16);
    grown.insert_hash(11, 11);
    assert_eq!(grown.buckets().len(), 32);
    assert_eq!((grown.live_len(), grown.occupied_len()), (12, 12));
    for slot in 0..12 {
        assert!(position_of(&grown, slot, slot).is_some());
    }

    let mut rehashed = OwnedSetIndex::new(0);
    for slot in 0..11 {
        rehashed.insert_hash(slot, slot);
    }
    for pos in 0..6 {
        rehashed.remove_bucket(pos);
    }
    rehashed.insert_hash(11, 11);
    assert_eq!(rehashed.buckets().len(), 16);
    assert_eq!((rehashed.live_len(), rehashed.occupied_len()), (6, 6));
    for slot in 6..12 {
        assert!(position_of(&rehashed, slot, slot).is_some());
    }
}

#[test]
fn a_cloned_index_owns_the_same_buckets_and_tombstones() {
    let mut index = OwnedSetIndex::from_insertions((0..10).map(|slot| (slot * 5, slot))).unwrap();
    index.remove_bucket(position_of(&index, 0, 0).unwrap());
    let clone = index.clone_owned();
    assert_ne!(clone.buckets().as_ptr(), index.buckets().as_ptr());
    assert_eq!((clone.live_len(), clone.occupied_len()), (9, 10));
    for (a, b) in clone.buckets().iter().zip(index.buckets()) {
        assert_eq!((a.hash, a.index), (b.hash, b.index));
    }
}

#[test]
fn every_key_bit_reaches_the_bucket_hash() {
    let base = 0x0123_4567_89ab_cdefu64;
    assert_eq!(set_string_index_hash(base), set_index_mix(base));
    for bit in 0..64 {
        assert_ne!(
            set_index_mix(base ^ 1 << bit),
            set_index_mix(base),
            "bit {bit}"
        );
    }
}

#[test]
fn a_string_digest_covers_every_byte_and_its_length() {
    for len in 1..=24 {
        let bytes: alloc::vec::Vec<u8> = (0..len as u8).map(|b| b.wrapping_mul(37) | 1).collect();
        let digest = string_content_hash(&bytes);
        for at in 0..len {
            let mut changed = bytes.clone();
            changed[at] ^= 0x40;
            assert_ne!(string_content_hash(&changed), digest, "len {len} byte {at}");
        }
    }
    assert_ne!(string_content_hash(b"a"), string_content_hash(b"a\0"));
    assert_ne!(string_content_hash(b""), string_content_hash(b"\0"));
}
