use super::*;
use perry_abi::builtin_records::{BUILTIN_RECORDS, PerryBuiltinRecordV1};

/// SEEDABORT1: the static seed runs once per agent. An embedder seeds the
/// agent when it sets up its heap and the compiled entry seeds again; the
/// second call leaves the keyed family records, every built-in record and
/// the slab as the first left them (it used to re-verify the built-in
/// records under `PERRY_SEED_IMAGE_VERIFY` after the family records took
/// their keys, and abort).
#[test]
fn a_second_static_seed_run_in_one_agent_changes_nothing() {
    std::thread::spawn(|| {
        crate::gc::gc_init();
        crate::object::static_shapes::js_shape_run_static_seed();
        let table = &crate::state::state().shapes;
        let records = || -> Vec<ShapeRecord> {
            BUILTIN_RECORDS
                .iter()
                .map(|row| {
                    let rec = ShapeSlab::agent_record_for_word_present(LayoutWord(row.word))
                        .expect("adopted");
                    // SAFETY: a present record of this agent, copied out.
                    unsafe { *rec }.without_extras()
                })
                .collect()
        };
        let (before, len) = (records(), table.slab().len());
        crate::object::static_shapes::js_shape_run_static_seed();
        assert_eq!(
            records(),
            before,
            "a second seed run changed a built-in record"
        );
        assert_eq!(
            table.slab().len(),
            len,
            "a second seed run published records"
        );
        assert!(
            !table.claim_static_seed(),
            "the agent's seed is claimed once"
        );
    })
    .join()
    .unwrap();
}

fn fresh_table_from(rows: &[PerryBuiltinRecordV1]) -> &'static ShapeTable {
    // The thread's first allocation runs the static seed, which keys the
    // family records. It must do so before the reset, not inside the test.
    crate::test_support::bootstrap_test_thread();
    super::super::shapes_test_support::test_clear_shape_table();
    let table = &crate::state::state().shapes;
    if rows != BUILTIN_RECORDS {
        {
            let mut inner = table.inner.borrow_mut();
            inner.by_facts.clear();
            inner.keyless_family = IdList::default();
        }
        // SAFETY: test-only reset with no slab reference held.
        unsafe { table.slab_mut().clear() };
        table.adopt_builtin_rows(rows);
    }
    table
}

/// Every adopted record is the one the runtime's construction builds, and
/// every row's key is the interner's key, both ways.
#[test]
fn adopted_builtin_records_are_the_built_ones() {
    let table = fresh_table_from(&BUILTIN_RECORDS);
    assert_eq!(table.builtin_records_differ(&BUILTIN_RECORDS), None);
    assert_eq!(built_builtin_records().len(), BUILTIN_RECORDS.len());
    for row in &BUILTIN_RECORDS {
        let rec = ShapeSlab::agent_record_for_word_present(LayoutWord(row.word)).expect("adopted");
        // SAFETY: a present record of this agent, read immediately.
        let rec = unsafe { *rec };
        assert_eq!(rec.shape_id, ShapeId(row.identity));
        assert_eq!(rec.proto_id, row.proto_id);
    }
}

/// Sabotage twin: a wrong row trips the verify comparison.
#[test]
fn a_wrong_builtin_row_trips_verify() {
    // A wrong prototype identity in a row: the adopted record differs.
    let mut wrong = BUILTIN_RECORDS;
    wrong[2].proto_id = wrong[1].proto_id;
    let table = fresh_table_from(&wrong);
    let what = table
        .builtin_records_differ(&wrong)
        .expect("a wrong proto trips verify");
    assert!(what.contains("record"), "{what}");
    // A wrong key: the row's key is not the interner's.
    let mut wrong = BUILTIN_RECORDS;
    wrong[11].facts ^= 1;
    let table = fresh_table_from(&wrong);
    let what = table
        .builtin_records_differ(&wrong)
        .expect("a wrong key trips verify");
    assert!(what.contains("facts key"), "{what}");
    // A missing row: a built record has no row (the other direction).
    let table = fresh_table_from(&BUILTIN_RECORDS);
    let what = table
        .builtin_records_differ(&BUILTIN_RECORDS[1..])
        .expect("a missing row trips verify");
    assert!(what.contains("no table row"), "{what}");
    // The right table again verifies.
    let table = fresh_table_from(&BUILTIN_RECORDS);
    assert_eq!(table.builtin_records_differ(&BUILTIN_RECORDS), None);
}

/// R-KEYED-BUILTINS: a family record the band buckets under its keyed facts
/// passes the verify comparison; the sabotage twin (the band left it in its
/// keyless bucket, or keyed it with a wrong summary) trips it.
#[test]
fn a_band_keyed_family_record_is_verified_and_a_wrong_key_trips() {
    use perry_abi::builtin_records::{builtin_keyed_facts, family_keys_summary};
    let table = fresh_table_from(&BUILTIN_RECORDS);
    let _no_gc = crate::gc::GcSuppressScope::new();
    // SAFETY: the table exists; collection is suppressed.
    let keys = unsafe { crate::object::static_shapes::function_family_keys(false) }
        .expect("the family key list");
    // Family index 1 lists no `prototype`.
    let row = &BUILTIN_RECORDS[1];
    assert_ne!(
        row.keys,
        perry_abi::builtin_records::BUILTIN_KEYS_FAMILY_CTOR
    );
    let word = LayoutWord(row.word);
    let keyed = row.summary | family_keys_summary(false);
    let facts = builtin_keyed_facts(row, keys.node(), keys.arr() as u64, keys.count(), keyed);
    let rebucket = |from: u64, to: u64| {
        let mut inner = table.inner.borrow_mut();
        inner.facts_remove(from, word);
        inner.facts_append_fresh(to, word);
    };
    // As the band buckets it.
    rebucket(row.facts, facts);
    assert_eq!(
        keyed_family_differs(&table.inner.borrow(), row, keys, keyed),
        None
    );
    // Sabotage: a wrong keyed summary.
    let what = keyed_family_differs(&table.inner.borrow(), row, keys, keyed ^ 0x01)
        .expect("a wrong keyed summary trips verify");
    assert!(what.contains("keyed summary"), "{what}");
    // Sabotage: the band left the record in its keyless bucket.
    rebucket(facts, row.facts);
    let what = keyed_family_differs(&table.inner.borrow(), row, keys, keyed)
        .expect("a keyless bucket trips verify");
    assert!(what.contains("keyed bucket"), "{what}");
}

/// R-KEYED-BUILTINS: the keyed summary the driver folds for a family list is
/// the one the runtime's `keys_summary` reads from the list.
#[test]
fn family_keys_summary_is_the_list_summary() {
    let _table = fresh_table_from(&BUILTIN_RECORDS);
    let _no_gc = crate::gc::GcSuppressScope::new();
    for ctor in [false, true] {
        // SAFETY: the table exists; collection is suppressed.
        let keys = unsafe { crate::object::static_shapes::function_family_keys(ctor) }
            .expect("the family key list");
        // SAFETY: a published canonical list.
        let summary = unsafe { crate::object::key_attrs::keys_summary(keys.arr(), keys.count()) };
        assert_eq!(
            summary,
            perry_abi::builtin_records::family_keys_summary(ctor),
            "constructing {ctor}"
        );
    }
}
