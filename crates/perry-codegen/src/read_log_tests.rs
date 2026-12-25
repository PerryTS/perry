//! Each store: the same answers keep an entry, one other answer drops it.
use super::*;
use crate::layout_ordinals as plan;
use std::collections::BTreeSet;

fn opts() -> crate::CompileOptions {
    crate::CompileOptions::default()
}

fn told(f: impl FnOnce()) -> Vec<(Query, u64)> {
    let log = ReadLog::default();
    let scope = enter(Some(log.clone()));
    f();
    drop(scope);
    log.reads()
}

fn plan_with(rows: &[u32]) -> Arc<crate::ProgramLayoutOrdinals> {
    let shape = |live| crate::BirthShape {
        keys: b"k".to_vec(),
        key_count: 1,
        live,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        attrs: Default::default(),
        brands: Default::default(),
        private: Default::default(),
    };
    let inputs = rows.iter().map(|&id| plan::identity_input(&shape(id), id));
    Arc::new(crate::ProgramLayoutOrdinals::assign(plan::native_inputs(), inputs).unwrap())
}

#[test]
fn the_layout_plan_is_read_by_answer() {
    let mut o = opts();
    o.program_layout_ordinals = plan_with(&[2_000_000_010, 2_000_000_020]);
    let reads = told(|| {
        plan::begin_module("m", o.program_layout_ordinals.clone(), false);
        plan::static_word(2_000_000_010);
        plan::class_decl_imaged(7);
        assert!(plan::image_plan_active());
    });
    assert_eq!(reads.len(), 3, "{reads:?}");
    assert_eq!(changed_read(&reads, &o), None);

    // Another plan value with the same answers.
    let mut same = (*o.program_layout_ordinals).clone();
    same.class_decls = vec![9];
    o.program_layout_ordinals = Arc::new(same.clone());
    assert_eq!(changed_read(&reads, &o), None);

    same.class_decls = vec![7, 9];
    o.program_layout_ordinals = Arc::new(same.clone());
    assert_eq!(changed_read(&reads, &o), Some(&Query::ClassDeclImaged(7)));

    same.class_decls.clear();
    let at = same
        .entries
        .iter()
        .position(|e| e.requested_shape_id == 2_000_000_010)
        .unwrap();
    same.entries[at].ordinal += 1;
    o.program_layout_ordinals = Arc::new(same);
    assert_eq!(
        changed_read(&reads, &o),
        Some(&Query::IdentityWord(2_000_000_010))
    );
}

#[test]
fn the_prototype_census_is_read_by_answer() {
    use crate::proto_constants::{is_prototype_name, shadow_tests, with_test_census};
    let o = opts();
    let census = perry_hir::ProtoCensus::default;
    let reads = with_test_census(census(), || {
        told(|| {
            is_prototype_name("m");
            shadow_tests();
        })
    });
    assert_eq!(reads.len(), 2);
    assert_eq!(
        with_test_census(census(), || changed_read(&reads, &o).cloned()),
        None
    );
    let mut other = census();
    other.dynamic_write = true;
    let expected =
        with_test_census(other.clone(), shadow_tests) != with_test_census(census(), shadow_tests);
    assert!(expected, "the fixture changes the answer");
    assert_eq!(
        with_test_census(other, || changed_read(&reads, &o).cloned()),
        Some(Query::ShadowTests)
    );
}

#[test]
fn the_shadow_writes_are_read_by_answer() {
    use crate::proto_constants::{
        chain_blocker, set_program_shadow_writes, ClassShadowWrites, ProgramShadowWrites,
    };
    // Class ids no other test uses: the store is one per process.
    let facts = |named: &[&str], other: &[&str]| {
        let class = |names: &[&str]| ClassShadowWrites {
            proto_names: names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>(),
            ..Default::default()
        };
        ProgramShadowWrites {
            classes: [(9_000_001, class(named)), (9_000_002, class(other))].into(),
            ..Default::default()
        }
    };
    let o = opts();
    set_program_shadow_writes(Some(facts(&[], &[])));
    let reads = told(|| assert_eq!(chain_blocker(None, &[9_000_001], "m"), None));
    let same = changed_read(&reads, &o).cloned();
    set_program_shadow_writes(Some(facts(&["n"], &["m"])));
    let unrelated = changed_read(&reads, &o).cloned();
    set_program_shadow_writes(Some(facts(&["m"], &[])));
    let changed = changed_read(&reads, &o).cloned();
    set_program_shadow_writes(None);
    assert_eq!(reads.len(), 1);
    assert_eq!((same, unrelated), (None, None));
    assert_eq!(changed, Some(reads[0].0.clone()));
}

fn family(class_id: u32, parent: u32, slots: u32) -> crate::layout_families::FamilyLayout {
    crate::layout_families::FamilyLayout {
        class_id,
        parent_class_id: parent,
        keys: Vec::new(),
        slot_count: slots,
        own_count: 0,
        init_count: 0,
        discriminant: 0,
        variants: Vec::new(),
        born_with_keys: false,
    }
}

#[test]
fn the_class_layouts_are_read_by_answer() {
    let with = |rows: &[(u32, u32, u32)], colour: u32| {
        let mut layouts = crate::ProgramLayouts::default();
        for &(id, parent, slots) in rows {
            layouts.families.insert(id, family(id, parent, slots));
        }
        layouts.colored.insert("k".into(), (colour, 0));
        layouts.colored.insert("other".into(), (colour + 7, 0));
        let mut o = opts();
        o.program_layouts = Arc::new(layouts);
        o
    };
    let base = with(&[(1, 0, 2), (2, 1, 3), (3, 0, 4)], 1);
    let reads = told(|| {
        assert_eq!(base.program_layouts.families.get(&1).unwrap().slot_count, 2);
        assert!(!base.program_layouts.families.contains_key(&8));
        assert_eq!(base.program_layouts.descending_from(1).len(), 2);
        assert_eq!(base.program_layouts.colored("k"), Some((1, 0)));
    });
    assert_eq!(reads.len(), 4, "{reads:?}");
    assert_eq!(changed_read(&reads, &base), None);
    // Rows the module did not ask for.
    let other = with(&[(1, 0, 2), (2, 1, 3), (3, 0, 9), (4, 0, 1)], 1);
    assert_eq!(changed_read(&reads, &other), None);
    for (changed, query) in [
        (
            with(&[(1, 0, 5), (2, 1, 3)], 1),
            Query::Row(0, RowKey::Id(1)),
        ),
        (
            with(&[(1, 0, 2), (2, 1, 3), (8, 0, 1)], 1),
            Query::Holds(0, RowKey::Id(8)),
        ),
        (
            with(&[(1, 0, 2), (2, 1, 3), (4, 2, 1)], 1),
            Query::Descending(1),
        ),
        (
            with(&[(1, 0, 2), (2, 1, 3)], 2),
            Query::Row(4, RowKey::Name("k".into())),
        ),
    ] {
        assert_eq!(changed_read(&reads, &changed), Some(&query));
    }
}

#[test]
fn a_scan_of_a_table_is_an_answer_too() {
    let mut o = opts();
    let mut layouts = crate::ProgramLayouts::default();
    layouts.families.insert(1, family(1, 0, 2));
    o.program_layouts = Arc::new(layouts.clone());
    let reads = told(|| assert_eq!(o.program_layouts.families.values().count(), 1));
    assert_eq!(changed_read(&reads, &o), None);
    layouts.families.insert(2, family(2, 0, 2));
    o.program_layouts = Arc::new(layouts);
    assert_eq!(changed_read(&reads, &o), Some(&Query::AllRows(0)));
}

#[test]
fn the_log_is_the_jobs_and_survives_serialization() {
    let reads = told(|| {
        let log = current();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let _scope = enter(log);
                note(|| Query::ShadowTests, || 3);
            });
        });
        note(|| Query::PlanMode, || 4);
        note(
            || Query::PlanMode,
            || panic!("a noted question is not hashed again"),
        );
    });
    assert_eq!(reads, [(Query::PlanMode, 4), (Query::ShadowTests, 3)]);
    assert!(current().is_none());
    let row = (Query::Row(4, RowKey::Name("a\n\"b".into())), u64::MAX);
    let text = serde_json::to_string(&row).unwrap();
    assert_eq!(serde_json::from_str::<(Query, u64)>(&text).unwrap(), row);
}
