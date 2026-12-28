use super::*;

fn keys(s: &str) -> Vec<Key> {
    s.chars().map(|c| Key::Str(c.to_string())).collect()
}

/// (moves, inserts, removes) the plan costs.
fn cost(old: &str, new: &str) -> (usize, usize, usize) {
    let plan = plan(&keys(old), &keys(new));
    assert_eq!(plan.reuse.len(), new.chars().count());
    (
        plan.moved.iter().filter(|m| **m).count(),
        plan.reuse.iter().filter(|r| r.is_none()).count(),
        plan.dispose.len(),
    )
}

#[test]
fn longest_increasing_picks_a_maximal_run() {
    for (seq, len) in [
        (vec![], 0),
        (vec![3], 1),
        (vec![0, 1, 2, 3], 4),
        (vec![3, 2, 1, 0], 1),
        (vec![2, 0, 1, 3], 3),
        (vec![5, 1, 6, 2, 7, 3], 3),
    ] {
        let picked = longest_increasing(&seq);
        assert_eq!(picked.len(), len, "{seq:?}");
        assert!(
            picked
                .windows(2)
                .all(|w| w[0] < w[1] && seq[w[0]] < seq[w[1]])
        );
    }
}

#[test]
fn plans_cost_the_minimal_native_ops() {
    for (old, new, expected) in [
        ("abc", "abcd", (0, 1, 0)),
        ("abc", "xabc", (0, 1, 0)),
        ("abc", "bc", (0, 0, 1)),
        ("abc", "ab", (0, 0, 1)),
        ("abcd", "acbd", (1, 0, 0)),
        ("abcd", "dcba", (3, 0, 0)),
        ("abc", "xyz", (0, 3, 3)),
        ("abc", "", (0, 0, 3)),
        ("", "abc", (0, 3, 0)),
        ("abcde", "eabcd", (1, 0, 0)),
        ("abc", "axbc", (0, 1, 0)),
    ] {
        assert_eq!(cost(old, new), expected, "{old} -> {new}");
    }
}

#[test]
fn duplicate_keys_make_the_second_occurrence_a_new_row() {
    let p = plan(&keys("ab"), &keys("bab"));
    assert_eq!(p.reuse, [Some(1), Some(0), None]);
    assert!(p.dispose.is_empty());
    let p = plan(&keys("aab"), &keys("ba"));
    assert_eq!(p.reuse, [Some(2), Some(0)]);
    assert_eq!(p.dispose, [1]);
}

#[test]
fn keys_compare_by_value() {
    let n = |v: f64| Key::of(v);
    assert_eq!(n(0.0), n(-0.0));
    assert_eq!(n(f64::NAN), n(-f64::NAN));
    assert_ne!(n(1.0), n(2.0));
}
