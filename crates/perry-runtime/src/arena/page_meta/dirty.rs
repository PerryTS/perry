use super::*;

/// `PERRY_GC_CENSUS`: estimated bytes held by the per-page side tables.
pub(crate) fn page_meta_census() -> Vec<crate::gc::census::SideTableRow> {
    use crate::gc::census::hash_table_bytes;
    let mut rows = Vec::new();
    with_page_generations(|m| {
        let m = m.borrow();
        rows.push((
            "arena.page_generations",
            m.len(),
            hash_table_bytes(
                m.capacity(),
                std::mem::size_of::<(usize, PageGenerationSlot)>(),
            ),
        ));
    });
    OLD_GEN_PAGE_OBJECTS.with(|m| {
        let m = m.borrow();
        let inner: usize = m.values().map(PageObjects::heap_bytes).sum();
        rows.push((
            "arena.old_gen_page_objects",
            m.len(),
            m.allocated_bytes() + inner,
        ));
    });
    OLD_GEN_PAGE_META.with(|m| {
        let m = m.borrow();
        rows.push(("arena.old_gen_page_meta", m.len(), m.allocated_bytes()));
    });
    OLD_GEN_PAGE_PROMOTED_RUNS.with(|m| {
        let m = m.borrow();
        rows.push((
            "arena.old_gen_page_promoted_runs",
            m.len(),
            hash_table_bytes(
                m.capacity(),
                std::mem::size_of::<(usize, PromotedPageRun)>(),
            ),
        ));
    });
    rows
}
