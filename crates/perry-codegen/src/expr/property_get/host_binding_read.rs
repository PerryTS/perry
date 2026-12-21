//! A static global identifier read under a native host: the entered realm's
//! [[GlobalObject]] (the global Environment Record's binding object; HTML:
//! the inner Window, an ordinary object) is probed first by its own layout
//! (`js_global_binding_probe`, the ordinary site's probe on that object). A
//! hit is the binding's value; the hole (no binding object, an accessor whose
//! getter runs, an absent name) continues into the read of the outer global
//! object, which forwards [[Get]] to the same object and is unchanged.
//!
//! The outer is a host object, so its site always declines to the host's
//! property trap; the binding object is an ordinary object, whose shape
//! answers. The default target emits nothing here.

use super::*;

use crate::types::{DOUBLE, I64};

/// Emit the binding-object probe of `property` and branch: the returned arm's
/// hit is the probe's value, and the current block on return is its miss,
/// where the caller lowers the ordinary global read and joins it with
/// [`crate::expr::layout_read::finish`].
pub(crate) fn begin(
    ctx: &mut FnCtx<'_>,
    property: &str,
) -> Option<crate::expr::layout_read::LayoutRead> {
    if !cfg!(feature = "native-frontend-host") {
        return None;
    }
    let key_idx = ctx.strings.intern(property);
    let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let hash = (crate::layout_desc::atom_hash(property) as i64).to_string();
    let hit_idx = ctx.new_block("hostg.hit");
    let miss_idx = ctx.new_cold_block("hostg.miss");
    let merge_idx = ctx.new_block("hostg.merge");
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);
    let blk = ctx.block();
    let key_box = blk.load(DOUBLE, &key_handle_global);
    let key_bits = blk.bitcast_double_to_i64(&key_box);
    let value = blk.call(
        DOUBLE,
        "js_global_binding_probe",
        &[(I64, key_bits.as_str()), (I64, hash.as_str())],
    );
    let value_bits = blk.bitcast_double_to_i64(&value);
    let decided = blk.icmp_ne(I64, &value_bits, crate::nanbox::TAG_HOLE_I64);
    blk.cond_br(&decided, &hit_label, &miss_label);
    ctx.current_block = hit_idx;
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().br(&merge_label);
    ctx.current_block = miss_idx;
    Some(crate::expr::layout_read::LayoutRead::hit(
        value, hit_label, merge_idx,
    ))
}
