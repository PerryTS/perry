//! R-HEAL-HOLDER: a proven-Array use that finds a forwarding stub heals the
//! holder it read the stub from.
//!
//! Growth moves an Array's storage and leaves a forwarding stub at the old
//! head (`GC_FLAG_FORWARDED`). A binding or field that still names the stub
//! is the same Array, but every use through it pays the forwarded test's
//! cold arm (the shared resolver plus the generic read) for as long as it
//! keeps the stub. On that cold arm the use resolves the live head once
//! (`js_array_forwarded_head`) and stores it back into the holder, with
//! the store that holder's home already uses, while the holder still holds
//! the stub word it read. The stub and the head are one Array, so the store
//! never changes a value; a holder reassigned since the read fails the
//! compare and keeps its value.
//!
//! The homes, in the order a `LocalGet` lowering picks its storage
//! (`literals_vars.rs`), plus a proven class field:
//!
//! | home | store | barrier |
//! |---|---|---|
//! | frame slot | compare-select-store | none: a root the statepoints record |
//! | module global | registered mutable root store (`emit_root_nanbox_store_on_block`) | none: `FinalRootRemark` rescans roots |
//! | boxed binding | scope cell store / `js_box_set_bits` (`write_back_boxed_local`) | the cell's own precise barrier |
//! | closure capture | `js_closure_set_capture_bits` | the runtime setter's slot barrier |
//! | proven class field | the proven field store (`emit_jsvalue_slot_store_pointer_tested_known`) | SATB + generational slot barrier |
//!
//! GC: between the resolve and the store, and between loading the holder
//! (or its container: box, closure, object) and the store, the emitted IR
//! calls only GC leaves, so nothing moves in between. That holds by the
//! callees' shape, not by which arms are reachable:
//!
//! - the resolver is `js_array_forwarded_head`, which follows forwarding and
//!   nothing else; `js_array_live_head` (`clean_arr_ptr`) would materialize
//!   a lazy JSON array, which allocates;
//! - the holder's current word is a plain load: a frame slot, a module root,
//!   a scope or box cell (no TDZ test: the binding was just read as the stub
//!   on this path, so it is initialized, and a TDZ arm would be an
//!   allocating, throwing call), a capture (`js_closure_get_capture_bits`)
//!   or a field slot;
//! - the stores are a frame or root store, the scope cell's inline barrier,
//!   `js_box_set_bits`, `js_closure_set_capture_bits` or the proven field
//!   store's barrier entries.
//!
//! Two lists name the resolver, for different reasons.
//! `root_reload::NON_COLLECTING` (with the checker's `NONCOLLECTING` in
//! `scripts/gc/gc_root_dominance_check.py` and the archive's call-effects table,
//! which must prove it `CannotCollect`) is the GC-leaf list: no root reload
//! after the call. `module::linkage::COLD_ARM_HELPERS` is the cold-arm list:
//! every call sits behind a forwarded-bit test, so LLVM lays it out off the
//! live path. Neither list says anything the other does.
//!
//! The holder of a field home is lowered once (`This` or a plain load) and
//! serves both the load and the store. A heap home stores on a branch, so its
//! barrier runs only when the heal stores.
//! Module globals are the one holder kind `perry/thread` agents share
//! (`codegen::global_transfer`): with thread agents in the program they are
//! never healed. Every other holder lives in one agent's heap.

use crate::expr::write_barrier::TestedSlot;
use anyhow::Result;
use perry_hir::Expr;

use crate::nanbox::POINTER_MASK_I64;
use crate::types::{DOUBLE, I1, I32, I64};

use super::FnCtx;
use super::index_get::proven_array::{FieldHolder, Receiver};

/// Where a healable receiver's word lives (module docs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Home {
    /// The binding's own frame slot (HEAL1).
    Slot(String),
    /// A module global's root cell, and the frame slot a loop's read cache
    /// aliases it into (`ctx.locals`), when there is one.
    Global { cell: String, alias: Option<String> },
    /// A boxed binding: its scope cell or its box.
    Boxed(u32),
    /// A plain (unboxed) capture of the current closure.
    Capture(u32),
    /// A proven data slot of the holder's class set (`FieldHolder`).
    Field { holder: FieldHolder, slot: u32 },
}

impl Home {
    fn on_heap(&self) -> bool {
        matches!(self, Home::Boxed(_) | Home::Capture(_) | Home::Field { .. })
    }
}

/// The frame slot a plain local or parameter reads from: `LocalGet`'s last
/// arm, a slot no other representation owns (HEAL1's list).
fn plain_slot(ctx: &FnCtx<'_>, id: u32) -> Option<String> {
    if ctx.boxed_vars.contains(&id)
        || ctx.closure_captures.contains_key(&id)
        || ctx.pod_records.contains_key(&id)
        || ctx.array_stack_records.contains_key(&id)
        || ctx.scoped_temp_roots.iter().any(|(temp, _)| *temp == id)
        || ctx.numeric_accumulator_f64_slots.contains_key(&id)
        || ctx.i32_counter_slots.contains_key(&id)
        || ctx.receiver_descriptors.rooted_box_slot(id).is_some()
    {
        return None;
    }
    ctx.locals.get(&id).cloned()
}

/// The home of binding `id`, in the order its read picks the storage.
fn local_home(ctx: &FnCtx<'_>, id: u32) -> Option<Home> {
    if ctx.pod_records.contains_key(&id)
        || ctx.array_stack_records.contains_key(&id)
        || ctx.scoped_temp_roots.iter().any(|(temp, _)| *temp == id)
        || super::generator_control_slots::is_fixed(ctx, id)
        || super::resume_locals::managed(ctx, id)
    {
        return None;
    }
    if let Some(&capture_idx) = ctx.closure_captures.get(&id) {
        if ctx.fixed_generator_state
            || ctx.private_resume_frame
            || ctx.current_closure_slot.is_none() && ctx.current_closure_ptr.is_none()
        {
            return None;
        }
        if ctx.boxed_vars.contains(&id) {
            return Some(Home::Boxed(id));
        }
        return Some(Home::Capture(capture_idx));
    }
    let global = ctx.module_globals.get(&id);
    if ctx.boxed_vars.contains(&id) && global.is_none() {
        // The box (or scope object) is the frame slot's word.
        return ctx.locals.contains_key(&id).then_some(Home::Boxed(id));
    }
    match global {
        Some(name) => {
            if ctx.program_has_thread_agents || ctx.module_global_transfers.contains_key(&id) {
                return None;
            }
            let alias = match ctx.locals.get(&id) {
                None => None,
                Some(_) => Some(plain_slot(ctx, id)?),
            };
            Some(Home::Global {
                cell: format!("@{name}"),
                alias,
            })
        }
        None => plain_slot(ctx, id).map(Home::Slot),
    }
}

/// The holder a forwarded read of `receiver` heals, `None` when it has no
/// home this rule stores into.
pub(crate) fn home(ctx: &FnCtx<'_>, receiver: Receiver) -> Option<Home> {
    match receiver {
        Receiver::Local(id) => local_home(ctx, id),
        Receiver::Field(Some((holder, slot))) => {
            if let FieldHolder::Local(id) = holder {
                // The holder object is re-read on the heal arm: only a plain
                // load (a frame slot or a module root) qualifies.
                match local_home(ctx, id)? {
                    Home::Slot(_) | Home::Global { .. } => {}
                    _ => return None,
                }
            }
            Some(Home::Field { holder, slot })
        }
        Receiver::Field(None) => None,
        Receiver::Site(_) => None,
    }
}

/// `handle`, the pointer of a forwarded read's Array stub: resolve its live
/// head and, while the holder still holds the stub (the stub's pointer word,
/// re-boxed here so the read's word need not stay live past the forwarded
/// test), store the head there. Returns the head, `0` when the resolver
/// declines (then nothing is stored).
pub(crate) fn heal(ctx: &mut FnCtx<'_>, home: &Home, handle: &str) -> Result<String> {
    let head = ctx
        .block()
        .call(I64, "js_array_forwarded_head", &[(I64, handle)]);
    let live = ctx.block().icmp_ne(I64, &head, "0");
    let bits = {
        let blk = ctx.block();
        let stub = super::nanbox_inline::nanbox_pointer_inline(blk, handle);
        blk.bitcast_double_to_i64(&stub)
    };
    let bits = bits.as_str();
    if !home.on_heap() {
        let healed = super::nanbox_inline::nanbox_pointer_inline(ctx.block(), &head);
        let (slot, cell) = match home {
            Home::Slot(slot) => (Some(slot.as_str()), None),
            Home::Global { cell, alias } => (alias.as_deref(), Some(cell.as_str())),
            _ => unreachable!(),
        };
        for (home_ref, root) in [(slot, false), (cell, true)] {
            let Some(home_ref) = home_ref else { continue };
            let blk = ctx.block();
            let cur = blk.load(DOUBLE, home_ref);
            let cur_bits = blk.bitcast_double_to_i64(&cur);
            let same = blk.icmp_eq(I64, &cur_bits, bits);
            let take = blk.and(I1, &live, &same);
            let next = blk.select(I1, &take, DOUBLE, &healed, &cur);
            if root {
                // GC_STORE_AUDIT(ROOT): module-global slot registered as a
                // mutable GC root; the value is the one it holds or the same
                // Array's live head.
                super::emit_root_nanbox_store_on_block(blk, &next, home_ref);
            } else {
                blk.store(DOUBLE, &next, home_ref);
            }
        }
        return Ok(head);
    }
    // A heap home: load the holder's word, store on a branch so the barrier
    // runs only when the heal stores. A field's holder object and slot
    // address are derived once and serve both.
    let field = match home {
        Home::Field { holder, slot } => Some(field_ptr(ctx, *holder, *slot)?),
        _ => None,
    };
    let cur_bits = load_heap(ctx, home, field.as_ref())?;
    let same = ctx.block().icmp_eq(I64, &cur_bits, bits);
    let take = ctx.block().and(I1, &live, &same);
    let store_idx = ctx.new_block("heal.store");
    let done_idx = ctx.new_block("heal.done");
    let store_l = ctx.block_label(store_idx);
    let done_l = ctx.block_label(done_idx);
    ctx.block().cond_br(&take, &store_l, &done_l);
    ctx.current_block = store_idx;
    let healed = super::nanbox_inline::nanbox_pointer_inline(ctx.block(), &head);
    store_heap(ctx, home, field.as_ref(), &healed)?;
    ctx.block().br(&done_l);
    ctx.current_block = done_idx;
    Ok(head)
}

/// The holder object of a field home, re-read here (a plain load), and the
/// address of its slot `slot`: lowered once per heal.
fn field_ptr(ctx: &mut FnCtx<'_>, holder: FieldHolder, slot: u32) -> Result<(String, String)> {
    let recv = match holder {
        FieldHolder::This => super::lower_expr(ctx, &Expr::This)?,
        FieldHolder::Local(id) => super::lower_expr(ctx, &Expr::LocalGet(id))?,
    };
    let ptr = super::wpfacts_access::emit_slot_ptr(
        ctx,
        &recv,
        crate::target_layout::HeaderForm::Meta,
        slot,
    );
    Ok((recv, ptr))
}

/// The word a heap home holds now (GC leaves only). `field`: a field home's
/// `(holder, slot address)` from [`field_ptr`].
fn load_heap(ctx: &mut FnCtx<'_>, home: &Home, field: Option<&(String, String)>) -> Result<String> {
    Ok(match home {
        Home::Boxed(id) => {
            // The cell's word, with no TDZ test: this path just read the
            // binding as the stub, so it is initialized. A scope cell is
            // `base + 8 * index`, a box cell's value is its first word
            // (`r#box::Box`); both are a plain load, where the checked
            // readers (`scope_env::access::read_bits` on a TDZ-seeded group,
            // `js_box_get_bits`) would put an allocating, throwing call
            // between the resolve and the store.
            let cell = super::load_boxed_local_pointer(ctx, *id)?
                .ok_or_else(|| anyhow::anyhow!("heal: boxed local {id} has no cell"))?;
            let blk = ctx.block();
            let ptr = blk.inttoptr(I64, &cell);
            blk.load(I64, &ptr)
        }
        Home::Capture(idx) => {
            let closure = super::current_closure_ptr_value(ctx, "heal of a captured Array")?;
            ctx.block().call(
                I64,
                "js_closure_get_capture_bits",
                &[(I64, &closure), (I32, &idx.to_string())],
            )
        }
        Home::Field { .. } => {
            let (_, ptr) = field.ok_or_else(|| anyhow::anyhow!("heal: field home unplaced"))?;
            ctx.block().load(I64, ptr)
        }
        Home::Slot(_) | Home::Global { .. } => unreachable!("frame and root homes select"),
    })
}

/// Store `healed` (a NaN-boxed Array pointer) into a heap home with that
/// home's own barriered store.
fn store_heap(
    ctx: &mut FnCtx<'_>,
    home: &Home,
    field: Option<&(String, String)>,
    healed: &str,
) -> Result<()> {
    match home {
        Home::Boxed(id) => {
            // The scope cell's precise barrier, or `js_box_set_bits`'s.
            crate::scope_env::access::write_back_boxed_local(ctx, *id, healed)?;
        }
        Home::Capture(idx) => {
            let closure = super::current_closure_ptr_value(ctx, "heal of a captured Array")?;
            let bits = ctx.block().bitcast_double_to_i64(healed);
            // The runtime capture setter owns the precise slot barrier.
            ctx.block().call_void(
                "js_closure_set_capture_bits",
                &[(I64, &closure), (I32, &idx.to_string()), (I64, &bits)],
            );
        }
        Home::Field { .. } => {
            let (recv, ptr) = field.ok_or_else(|| anyhow::anyhow!("heal: field home unplaced"))?;
            let (obj_bits, obj_handle, addr) = {
                let blk = ctx.block();
                let obj_bits = blk.bitcast_double_to_i64(recv);
                let obj_handle = blk.and(I64, &obj_bits, POINTER_MASK_I64);
                let addr = blk.ptrtoint(ptr, I64);
                (obj_bits, obj_handle, addr)
            };
            // The proven class-field store (`property_set.rs`): the old
            // word is the stub (SATB), the parent may be old and the head
            // young (generational).
            super::emit_jsvalue_slot_store_pointer_tested_known(
                ctx,
                ptr,
                healed,
                TestedSlot {
                    layout_parent_bits: &obj_handle,
                    barrier_parent_bits: &obj_bits,
                    slot_addr: &addr,
                    write_barrier_needed: true,
                },
                "heal_field",
                true,
            );
        }
        Home::Slot(_) | Home::Global { .. } => unreachable!("frame and root homes select"),
    }
    Ok(())
}

/// R-HEAL-ARG: `value`, the lowered argument `arg`, when it is a healable
/// holder of a proven Array that may move: a forwarded word heals the holder
/// before the call and the callee receives the live head; otherwise `value`.
/// The live path is the header load and the forwarded-bit test.
pub(crate) fn heal_argument(ctx: &mut FnCtx<'_>, arg: &Expr, value: &str) -> Result<String> {
    let Some((rep, receiver)) = super::index_get::proven_array::receiver_rep(ctx, arg) else {
        return Ok(value.to_string());
    };
    if rep.unmoved() || ctx.block().is_terminated() {
        return Ok(value.to_string());
    }
    let Some(home) = home(ctx, receiver) else {
        return Ok(value.to_string());
    };
    let bits = ctx.block().bitcast_double_to_i64(value);
    let handle = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    let word = super::index_get::guarded_array::emit_array_guard_word(ctx.block(), &handle);
    let moved = ctx
        .block()
        .and(I32, &word, super::index_get::proven_array::FORWARDED_I32);
    let live = ctx.block().icmp_eq(I32, &moved, "0");
    let entry_l = ctx.block().label.clone();
    let heal_idx = ctx.new_cold_block("harg.heal");
    let merge_idx = ctx.new_block("harg.merge");
    let heal_l = ctx.block_label(heal_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(&live, &merge_l, &heal_l);
    ctx.current_block = heal_idx;
    let head = heal(ctx, &home, &handle)?;
    let healed = {
        let blk = ctx.block();
        let boxed = super::nanbox_inline::nanbox_pointer_inline(blk, &head);
        let ok = blk.icmp_ne(I64, &head, "0");
        blk.select(I1, &ok, DOUBLE, &boxed, value)
    };
    let heal_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = merge_idx;
    Ok(ctx
        .block()
        .phi(DOUBLE, &[(value, &entry_l), (&healed, &heal_end)]))
}

/// R-NOPOLL-HEAL: binding `id` is one a nopoll fast copy may heal at its
/// entry: the facts give it `Arr` with storage that may move, and its home is
/// its own frame slot (a root the statepoints record: no barrier).
pub(crate) fn entry_healable(ctx: &FnCtx<'_>, id: u32) -> bool {
    let Some((rep, _)) = super::index_get::proven_array::receiver_rep(ctx, &Expr::LocalGet(id))
    else {
        return false;
    };
    !rep.unmoved() && matches!(home(ctx, Receiver::Local(id)), Some(Home::Slot(_)))
}

/// R-NOPOLL-HEAL at a nopoll split, before `br fast|generic`: read `id`'s
/// slot; a word that is not a heap pointer goes to `miss` (the generic copy,
/// nothing has run yet); a forwarded header takes the live head into the
/// slot (`heal`) and goes to `miss` when the resolver declines. Falls
/// through with the slot naming a live header. Between the slot load and the
/// store only GC leaves run (module docs). The fast copy re-reads the slot.
pub(crate) fn heal_at_entry(ctx: &mut FnCtx<'_>, id: u32, miss: &str) -> Result<()> {
    let home = home(ctx, Receiver::Local(id)).expect("entry_healable admitted a slot home");
    let boxed = super::lower_expr(ctx, &Expr::LocalGet(id))?;
    let bits = ctx.block().bitcast_double_to_i64(&boxed);
    let top = ctx.block().lshr(I64, &bits, "48");
    let pointer = ctx
        .block()
        .icmp_eq(I64, &top, crate::nanbox::POINTER_TAG_TOP16_I64);
    let test_idx = ctx.new_block("nopoll.heal.test");
    let heal_idx = ctx.new_cold_block("nopoll.heal");
    let done_idx = ctx.new_block("nopoll.healed");
    let (test_l, heal_l, done_l) = (
        ctx.block_label(test_idx),
        ctx.block_label(heal_idx),
        ctx.block_label(done_idx),
    );
    ctx.block().cond_br(&pointer, &test_l, miss);
    ctx.current_block = test_idx;
    let handle = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    let word = super::index_get::guarded_array::emit_array_guard_word(ctx.block(), &handle);
    let moved = ctx
        .block()
        .and(I32, &word, super::index_get::proven_array::FORWARDED_I32);
    let live = ctx.block().icmp_eq(I32, &moved, "0");
    ctx.block().cond_br(&live, &done_l, &heal_l);
    ctx.current_block = heal_idx;
    let head = heal(ctx, &home, &handle)?;
    let healed = ctx.block().icmp_ne(I64, &head, "0");
    ctx.block().cond_br(&healed, &done_l, miss);
    ctx.current_block = done_idx;
    Ok(())
}
