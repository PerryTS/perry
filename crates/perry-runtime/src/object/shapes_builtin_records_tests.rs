use super::*;
use perry_abi::builtin_records::{PerryBuiltinRecordV1, BUILTIN_RECORDS};

fn fresh_table_from(rows: &[PerryBuiltinRecordV1]) -> &'static ShapeTable {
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
