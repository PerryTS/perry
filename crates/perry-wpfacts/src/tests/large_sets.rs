//! A set of more than `SMALL_MAX` members (`pts::words`) answers as a plain
//! ordered set does: insert, membership, length, order, equality, and a
//! shared set that a copy of it outgrows.
use crate::pts::{Pts, SetTable};
use std::collections::BTreeSet;

fn lcg(seed: &mut u64) -> u32 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*seed >> 33) as u32
}

fn check(p: &Pts, want: &BTreeSet<u32>, what: &str) {
    assert_eq!(p.len(), want.len(), "{what}: length");
    let mut got = vec![9u32];
    p.sorted_into(&mut got);
    assert_eq!(got[0], 9, "{what}: the buffer keeps what it held");
    assert!(got[1..].iter().eq(want), "{what}: members, ascending");
    for t in want.iter().flat_map(|&t| [t, t ^ 1, t ^ 64, t ^ (1 << 20)]) {
        assert_eq!(p.contains_tok(t), want.contains(&t), "{what}: {t}");
    }
}

#[test]
fn a_large_set_is_the_plain_set() {
    let mut seed = 11u64;
    // Dense, as the ids of one library are, to one member a word.
    for bits in [8u32, 12, 17, 32] {
        let (mut p, mut want) = (Pts::default(), BTreeSet::new());
        for t in [0, 63, 64, u32::MAX >> (32 - bits)] {
            assert_eq!(p.insert(t), want.insert(t));
        }
        for _ in 0..3000 {
            let t = lcg(&mut seed).rotate_left(1) >> (32 - bits);
            assert_eq!(p.insert(t), want.insert(t), "{bits} bits: {t}");
        }
        assert!(p.is_large());
        check(&p, &want, &format!("{bits} bits"));
    }
}

#[test]
fn a_shared_large_set_grows_by_a_copy() {
    let mut table = SetTable::default();
    let first: BTreeSet<u32> = (0..400).map(|i| i * 37).collect();
    let mut a = Pts::default();
    for &t in &first {
        a.insert(t);
    }
    let a = table.intern(a);
    // A new word before, between and after the held ones, and a held word.
    for new in [vec![1], vec![40_000], vec![38, 5, 99_999]] {
        let want: BTreeSet<u32> = first.iter().copied().chain(new.clone()).collect();
        let b = table.extend(a.clone(), &new);
        check(&b, &want, "grown");
        check(&a, &first, "the shared set");
        assert_eq!(table.extend(a.clone(), &new).set_id(), b.set_id());
        // As many members, in other words: another set.
        let mut other = want.clone();
        other.remove(&(37 * 399));
        other.insert(37 * 399 + 1);
        let mut c = Pts::default();
        for &t in &other {
            c.insert(t);
        }
        assert_ne!(table.intern(c).set_id(), b.set_id());
    }
}
