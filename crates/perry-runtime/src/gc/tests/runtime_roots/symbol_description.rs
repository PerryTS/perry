//! #7246 — a `Symbol`'s description is a heap edge the collector must trace and rewrite.
//!
//! A string-typed header is `pointer_free`, so nothing would walk into a symbol's third
//! payload word, and `SYMBOL_POINTERS` rewrites a recorded address without marking it
//! (`scan_symbol_pointer_metadata_roots_mut` uses `visit_metadata_usize_slot`). A rooted
//! symbol would then lose or relocate its description, and `String(sym)` /
//! `sym.description` would read recycled memory. Fresh symbols therefore carry
//! GC_TYPE_SYMBOL with a real description edge.
//! The edge moves and dies through ordinary tracing, without an id-keyed map.

use super::*;
use crate::symbol::SymbolHeader;

fn symbol_ptr_bits(sym: *mut SymbolHeader) -> u64 {
    ptr_bits(sym as usize)
}

/// The type descriptor, rather than a pointer-free String leaf, owns the edge.
#[test]
fn a_fresh_symbol_owns_a_traced_description_edge() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    unsafe {
        let desc = crate::string::js_string_from_bytes(b"k".as_ptr(), 1);
        let sym = crate::symbol::alloc_symbol(desc, false);
        assert_eq!((*sym).description, desc);
        assert!(!gc_type_is_pointer_free(GC_TYPE_SYMBOL));
        assert_eq!(
            gc_type_rewrite_descriptor_kind(GC_TYPE_SYMBOL),
            GcRewriteDescriptorKind::Symbol
        );
    }
}
