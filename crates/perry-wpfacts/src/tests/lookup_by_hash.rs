//! Two lookups that replaced an ordered search answer as that search did:
//! `Pts::min_where` (the first match among the sorted members) and
//! `members::static_realm_entry` (a realm declaration by name).
use crate::pts::{Pts, SetTable};

fn set(members: &[u32]) -> Pts {
    let mut p = Pts::default();
    for &t in members {
        p.insert(t);
    }
    p
}

/// The first match of a search over the sorted members.
fn first_sorted(p: &Pts, keep: impl Fn(u32) -> bool) -> Option<u32> {
    let mut v = Vec::new();
    p.sorted_into(&mut v);
    v.into_iter().find(|&t| keep(t))
}

/// Every predicate the test asks: one member, a class of members, the
/// members from a bound on, all and none.
fn check(p: &Pts, what: &str) {
    let mut members = Vec::new();
    p.sorted_into(&mut members);
    for &t in &members {
        assert_eq!(p.min_where(|x| x == t), Some(t), "{what}: only {t}");
        assert_eq!(p.min_where(|x| x >= t), Some(t), "{what}: from {t}");
    }
    for d in 1..8 {
        let keep = |x: u32| x % 8 == d;
        assert_eq!(
            p.min_where(keep),
            first_sorted(p, keep),
            "{what}: {d} mod 8"
        );
    }
    assert_eq!(
        p.min_where(|_| true),
        members.first().copied(),
        "{what}: all"
    );
    assert_eq!(p.min_where(|_| false), None, "{what}: none");
}

#[test]
fn min_where_is_the_first_sorted_match() {
    let mut table = SetTable::default();
    // Not in ascending order, and on both sides of the hashed storage's size.
    for n in [0u32, 1, 2, 3, 40, 1000] {
        let members: Vec<u32> = (0..n).map(|i| (i * 7919 + 13) % 100_003).collect();
        let private = set(&members);
        assert_eq!(private.set_id(), None);
        check(&private, &format!("private {n}"));
        let interned = table.intern(private);
        assert_eq!(interned.set_id().is_some(), n > 1);
        check(&interned, &format!("interned {n}"));
    }
}

/// `Model::rest_template_tok` keeps an answer under the id of the interned
/// set it was found in: a set that grows, in place or by a copy, has another
/// id, and no id comes back.
#[test]
fn a_grown_set_has_a_new_id() {
    let mut table = SetTable::default();
    let mut p = table.intern(set(&[5, 9]));
    let mut seen = vec![p.set_id().expect("interned")];
    for t in (0..300).map(|i| 1000 - i) {
        let shared = (t % 2 == 0).then(|| p.clone());
        p = table.extend(p, &[t]);
        let id = p.set_id().expect("interned");
        assert!(!seen.contains(&id), "id {id} again");
        assert_eq!(p.min_where(|x| x > 9), Some(t));
        seen.push(id);
        if let Some(old) = shared {
            assert_eq!(old.set_id(), Some(seen[seen.len() - 2]));
            table.release(old);
        }
    }
    table.clear();
    assert_eq!(p.set_id(), None, "no id outlives the table");
}

#[test]
fn every_realm_name_answers_as_the_ordered_search() {
    let realm = crate::native_effects::realm();
    let ordered = |name: &str| realm.binary_search_by_key(&name, |e| e.name).ok();
    let hashed = |name: &str| {
        crate::builtins::members::static_realm_entry(name)
            .map(|e| realm.iter().position(|r| std::ptr::eq(r, e)).unwrap())
    };
    for (i, e) in realm.iter().enumerate() {
        assert_eq!(hashed(e.name), Some(i), "{}", e.name);
        for miss in [format!("{}.", e.name), format!("%{}", e.name)] {
            assert_eq!(hashed(&miss), ordered(&miss), "{miss}");
        }
    }
    assert_eq!(hashed(""), ordered(""));
}
