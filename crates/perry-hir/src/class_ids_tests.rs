use super::*;

/// Number `classes` in a first walk, plan, and number `second` in the second.
fn named(first: &[(&str, &str)], second: &[(&str, &str)], band: Option<u32>) -> Vec<ClassId> {
    let ids = ClassIds::first_walk("entry");
    for (module, name) in first {
        ids.in_module(module).fresh(name);
    }
    let ids = ids.plan(band).expect("a first walk can be planned");
    second
        .iter()
        .map(|(module, name)| ids.in_module(module).fresh(name))
        .collect()
}

fn program(count: usize) -> Vec<(String, String)> {
    (0..count)
        .map(|i| (format!("m{}", i % 7), format!("C{i}")))
        .collect()
}

fn refs(classes: &[(String, String)]) -> Vec<(&str, &str)> {
    classes
        .iter()
        .map(|(module, name)| (module.as_str(), name.as_str()))
        .collect()
}

#[test]
fn a_sequential_numbering_counts_up() {
    let ids = ClassIds::sequential(91);
    let module = ids.in_module("m");
    assert_eq!([module.fresh("A"), module.fresh("A")], [91, 92]);
    assert_eq!(ids.given_since(1), [92]);
    ids.continue_after(40);
    assert_eq!(module.fresh("B"), 41);
    assert!(ids.plan(None).is_none());
}

#[test]
fn both_walks_give_a_class_one_id() {
    let classes = program(300);
    let classes = refs(&classes);
    let first = ClassIds::first_walk("entry");
    let ids: Vec<ClassId> = classes
        .iter()
        .map(|(module, name)| first.in_module(module).fresh(name))
        .collect();
    let second = named(&classes, &classes, None);
    // Only classes that meet in one slot may change places.
    let moved = ids.iter().zip(&second).filter(|(one, two)| one != two);
    assert!(moved.count() < 10);
    assert!(second.iter().all(|id| (1..BAND_LIMIT).contains(id)));
}

#[test]
fn named_ids_do_not_depend_on_the_order_of_the_walks() {
    let classes = program(300);
    let forward = refs(&classes);
    let backward: Vec<_> = forward.iter().rev().copied().collect();
    // A band this full makes most keys meet another one.
    for band in [None, Some(512)] {
        let one = named(&forward, &forward, band);
        let mut two = named(&backward, &backward, band);
        two.reverse();
        assert_eq!(one, two);
        let unique: std::collections::HashSet<_> = one.iter().collect();
        assert_eq!(unique.len(), one.len());
        assert!(one.iter().all(|id| *id != 0 && *id < 1 << 16));
    }
}

#[test]
fn a_new_class_moves_few_ids() {
    let classes = program(300);
    let old = refs(&classes);
    let before = named(&old, &old, None);
    let mut new = vec![("m3", "Added")];
    new.extend(&old);
    let after = named(&new, &new, None);
    let moved = before.iter().zip(&after[1..]).filter(|(a, b)| a != b);
    assert!(moved.count() <= 2);
}

#[test]
fn classes_of_one_name_differ_by_their_count() {
    let twice = [("m", "A"), ("m", "A"), ("n", "A")];
    let ids = named(&twice, &twice, None);
    assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
}

#[test]
fn a_class_of_the_second_walk_takes_a_free_slot() {
    let classes = program(100);
    let first = refs(&classes);
    let mut second = vec![("late", "Late")];
    second.extend(&first);
    let ids = named(&first, &second, Some(128));
    assert_eq!(ids[1..], named(&first, &first, Some(128))[..]);
    assert!(!ids[1..].contains(&ids[0]));
}

#[test]
fn a_full_band_counts_up_from_its_limit() {
    let classes = program(300);
    let ids = named(&refs(&classes), &refs(&classes), Some(256));
    let (inside, outside): (Vec<ClassId>, Vec<ClassId>) = ids.iter().partition(|id| **id < 256);
    assert_eq!(inside.len(), 255);
    let mut outside = outside;
    outside.sort_unstable();
    assert_eq!(outside, (1 << 16..(1 << 16) + 45).collect::<Vec<_>>());
}

#[test]
fn the_first_walk_counts_the_entry_modules_classes_up() {
    let ids = ClassIds::first_walk("entry");
    let entry = ids.in_module("entry");
    assert_eq!([entry.fresh("A"), entry.fresh("B")], [1, 2]);
    let other = ids.in_module("m").fresh("A");
    assert!(other > 2 && other < 1 << 16);
    assert_eq!(entry.fresh("C"), 3);
}

#[test]
fn a_new_class_leaves_the_first_walks_ids() {
    let number = |added: bool| {
        let ids = ClassIds::first_walk("entry");
        if added {
            ids.in_module("m3").fresh("Added");
        }
        let one = |(m, n): (String, String)| ids.in_module(&m).fresh(&n);
        program(300).into_iter().map(one).collect::<Vec<_>>()
    };
    let (before, after) = (number(false), number(true));
    let moved = before.iter().zip(&after).filter(|(a, b)| a != b);
    assert!(moved.count() <= 2);
}

/// Numbers `classes` with `ids` and gives the ids.
fn take(ids: &ClassIds, classes: &[(&str, &str)]) -> Vec<ClassId> {
    let one = |(m, n): &(&str, &str)| ids.in_module(m).fresh(n);
    classes.iter().map(one).collect()
}

#[test]
fn what_is_taken_back_was_never_given() {
    let classes = program(300);
    let classes = refs(&classes);
    let (early, late) = classes.split_at(100);
    let planned = |band| {
        let first = ClassIds::first_walk("m1");
        take(&first, early);
        first.plan(Some(band)).unwrap()
    };
    let numberings: [&dyn Fn() -> ClassIds; 5] = [
        &|| ClassIds::sequential(7),
        &|| ClassIds::first_walk("m1"),
        &|| planned(1024),
        &|| planned(128), // the late ones fill it
        &|| planned(256),
    ];
    for numbering in numberings {
        let (one, two) = (numbering(), numbering());
        take(&one, &classes[..50]);
        take(&two, &classes[..50]);
        take(&two, late);
        two.take_back(50);
        assert_eq!(two.given(), 50);
        assert_eq!(take(&one, &classes[50..]), take(&two, &classes[50..]));
    }
}

#[test]
fn a_sequential_numbering_repeats_what_starts_at_its_next_id() {
    let then = ClassIds::sequential(1);
    take(&then, &[("m", "A")]);
    take(&then, &[("m", "B"), ("m", "C")]);
    let taken = then.taken_since(1);
    assert_eq!(taken, TakenClassIds::Sequential(2..4));
    assert_eq!(then.taken_since(3), TakenClassIds::Sequential(4..4));
    let now = ClassIds::sequential(1);
    assert!(!now.gives_again(&taken));
    assert!(now.gives_again(&then.taken_since(3)));
    take(&now, &[("other", "X")]);
    assert!(now.gives_again(&taken));
    now.take_again(&taken);
    assert_eq!(now.taken_since(1), taken);
    assert_eq!(take(&now, &[("m", "D")]), [4]);
}

#[test]
fn a_named_numbering_repeats_what_gets_the_same_ids() {
    let work = [("m", "A"), ("m", "A"), ("m", "Late")];
    let plan = |first: &[(&str, &str)]| {
        let ids = ClassIds::first_walk("entry");
        take(&ids, first);
        ids.plan(None).unwrap()
    };
    let then = plan(&work[..2]);
    let ids = take(&then, &work);
    let taken = then.taken_since(0);
    // Another module's class does not move them.
    let now = plan(&[("n", "New"), work[0], work[1]]);
    take(&now, &[("n", "New")]);
    assert!(now.gives_again(&taken));
    assert_eq!(now.given(), 1);
    now.take_again(&taken);
    assert_eq!(now.given_since(1), ids);
    assert_eq!(now.taken_since(1), taken);
    // The same names now stand for the next classes of those names.
    assert!(!now.gives_again(&taken));
}

#[test]
fn a_class_whose_slot_went_to_another_key_is_not_repeated() {
    // In a band this small a new class displaces another one.
    let moved = (0..100).any(|i| {
        let name = format!("New{i}");
        let plan = |first: &[(&str, &str)]| {
            let ids = ClassIds::first_walk("entry");
            take(&ids, first);
            ids.plan(Some(4)).unwrap()
        };
        let then = plan(&[("m", "A")]);
        let ids = take(&then, &[("m", "A")]);
        let taken = then.taken_since(0);
        let now = plan(&[("n", &name), ("m", "A")]);
        let again = now.gives_again(&taken);
        assert_eq!(again, take(&now, &[("m", "A")]) == ids);
        !again
    });
    assert!(moved);
}

#[test]
fn the_last_class_id_below_the_bound_is_given() {
    let ids = ClassIds::sequential(CLASS_ID_END - 1);
    assert_eq!(ids.in_module("m.ts").fresh("Last"), 0x3FFF_FFFF);
}

#[test]
#[should_panic(expected = "class id 1073741824 is not below the bound 1073741824")]
fn a_class_id_at_the_bound_is_refused() {
    ClassIds::sequential(CLASS_ID_END)
        .in_module("m.ts")
        .fresh("Past");
}

#[test]
fn ids_an_older_build_took_past_the_bound_are_not_given_again() {
    let ids = ClassIds::sequential(CLASS_ID_END - 1);
    assert!(ids.gives_again(&TakenClassIds::Sequential(CLASS_ID_END - 1..CLASS_ID_END)));
    assert!(!ids.gives_again(&TakenClassIds::Sequential(
        CLASS_ID_END - 1..CLASS_ID_END + 1
    )));
}
