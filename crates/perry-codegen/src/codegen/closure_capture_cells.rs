//! Entry-block cache of the cells a closure body reads through its captures.
//!
//! A captured box is one capture slot per binding; a captured scope object is
//! ONE capture slot shared by every binding of its group. The cache roots one
//! shadow slot per capture slot (not per binding) and derives each binding's
//! cell address from the reloaded base, so the reload pass re-derives it below
//! every collection point (`add`/`inttoptr` are transparent derivations).

use std::collections::{BTreeMap, HashMap};

use crate::expr::TrustedBoxCapturePtr;
use crate::function::LlFunction;
use crate::scope_env::ScopeMap;
use crate::types::{DOUBLE, I32, I64, I8, PTR};

/// Cache `captures` (binding id, capture index) at entry. Each capture word is
/// one load: the closure's layout is the proof that the slot holds a live cell
/// of the binding's kind, because every closure is born with every cell slot
/// filled (`crate::stmt::binding_cell`) and nothing rewrites a cell slot after
/// birth except the collector, which keeps its kind.
pub(crate) fn cache_capture_cells(
    lf: &mut LlFunction,
    captures: &[(u32, u32)],
    scope_map: &ScopeMap,
    target_triple: &str,
) -> HashMap<u32, TrustedBoxCapturePtr> {
    let mut out = HashMap::new();
    let mut by_index: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (id, index) in captures {
        by_index.entry(*index).or_default().push(*id);
    }
    if by_index.is_empty() {
        return out;
    }
    let header_size = crate::target_layout::closure_header_size_bytes(target_triple).to_string();
    for (index, mut ids) in by_index {
        ids.sort_unstable();
        let (bits, rooted) = load_capture_base(lf, index, &header_size);
        let blk = lf.block_mut(0).expect("closure entry");
        for id in ids {
            let cell_bits = match scope_map.slot(id) {
                Some(slot) if slot.index > 0 => blk.add(
                    I64,
                    &bits,
                    &crate::scope_env::access::slot_offset(slot.index).to_string(),
                ),
                _ => bits.clone(),
            };
            let ptr = blk.inttoptr(I64, &cell_bits);
            out.insert(
                id,
                TrustedBoxCapturePtr {
                    bits: bits.clone(),
                    ptr,
                    cell_bits,
                    rooted,
                },
            );
        }
    }
    out
}

/// Load capture word `index` in the entry block and root it once for the
/// invocation: the cell (or scope object) is movable, so every cached SSA
/// value is derived from a root load, which the reload pass re-reads below
/// each collection point. Returns the pointer bits and whether a root was
/// available.
fn load_capture_base(lf: &mut LlFunction, index: u32, header_size: &str) -> (String, bool) {
    let mut bits = {
        let blk = lf.block_mut(0).expect("closure body has an entry block");
        let closure_ptr = blk.inttoptr(I64, "%this_closure");
        let captures_base = blk.gep(I8, &closure_ptr, &[(I64, header_size)]);
        let capture_slot = blk.gep(I64, &captures_base, &[(I64, &index.to_string())]);
        blk.load(I64, &capture_slot)
    };
    let mut rooted = false;
    if let Some(root_index) = lf.reserve_shadow_slot() {
        let slot = lf.alloca_entry(DOUBLE);
        let blk = lf.block_mut(0).expect("closure entry");
        let value = blk.bitcast_i64_to_double(&bits);
        blk.store(DOUBLE, &value, &slot);
        blk.call_void(
            "js_shadow_slot_bind",
            &[(I32, &root_index.to_string()), (PTR, &slot)],
        );
        let value = blk.load(DOUBLE, &slot);
        bits = blk.bitcast_double_to_i64(&value);
        rooted = true;
    }
    let blk = lf.block_mut(0).expect("closure entry");
    let bits = blk.and(I64, &bits, &crate::nanbox::POINTER_MASK.to_string());
    (bits, rooted)
}

/// R-SCOPE-BASE-ROOT: the scope object base of each captured scope group in
/// `groups` (capture indexes), loaded once at entry into a frame root. A
/// closure's capture slot for a group is written once, at the closure's
/// birth; only the collector rewrites it, and only at a collection point,
/// below which the reload pass re-reads the root. So between collection
/// points the base is the word the capture slot holds, and a store into a
/// cell (through the object, never through the closure) cannot change it.
/// A group gets no entry when no root is available: its accesses keep
/// loading the capture slot.
pub(crate) fn cache_scope_bases(
    lf: &mut LlFunction,
    groups: &[u32],
    target_triple: &str,
) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    let header_size = crate::target_layout::closure_header_size_bytes(target_triple).to_string();
    for &index in groups {
        let (bits, rooted) = load_capture_base(lf, index, &header_size);
        if rooted {
            out.insert(index, bits);
        }
    }
    out
}
