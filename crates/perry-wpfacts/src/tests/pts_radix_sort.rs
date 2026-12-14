//! `pts::sort_u32` (the radix sort of a hashed set's members) gives exactly
//! the comparison sort's order, and `Pts::sorted_into` of a hashed set is
//! its members ascending.
use crate::pts::{sort_u32, Pts};

fn lcg(seed: &mut u64) -> u32 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*seed >> 33) as u32
}

#[test]
fn radix_sort_equals_comparison_sort() {
    let mut seed = 7u64;
    for round in 0..400 {
        let len = [0usize, 1, 2, 127, 128, 129, 300, 2047, 2048, 5000, 20000][round % 11];
        let bits = [4u32, 11, 12, 16, 22, 23, 31, 32][round % 8];
        let v: Vec<u32> = (0..len)
            .map(|_| {
                if bits == 32 {
                    lcg(&mut seed)
                } else {
                    lcg(&mut seed) & ((1u32 << bits) - 1)
                }
            })
            .collect();
        let mut a = v.clone();
        let mut b = v;
        sort_u32(&mut a);
        b.sort_unstable();
        assert_eq!(a, b, "len {len} bits {bits}");
    }
    let mut edge = vec![u32::MAX, 0, 1 << 22, (1 << 22) - 1, 1 << 11, u32::MAX - 1];
    edge.extend((0..200).rev());
    let mut want = edge.clone();
    want.sort_unstable();
    sort_u32(&mut edge);
    assert_eq!(edge, want);
}

#[test]
fn hashed_set_sorted_into_is_ascending() {
    let mut p = Pts::default();
    let mut seed = 11u64;
    let mut all = Vec::new();
    for _ in 0..5000 {
        let t = lcg(&mut seed) & 0x3f_ffff;
        if p.insert(t) {
            all.push(t);
        }
    }
    assert!(p.is_hashed());
    all.sort_unstable();
    let mut got = vec![9u32];
    p.sorted_into(&mut got);
    assert_eq!(got[0], 9);
    assert_eq!(&got[1..], &all[..]);
    let mut m = Vec::new();
    p.members_into(&mut m);
    m.sort_unstable();
    assert_eq!(m, all);
}
