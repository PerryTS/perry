//! R-TA-HOLD: a typed-array binding whose element sites the facts prove
//! (R-TA-SITE / R-TA-SITE-DECL: every receiver value is an owner of one kind)
//! keeps its live length and element base in two frame slots while a loop
//! that reads or writes it runs, instead of re-deriving them from the cell
//! header at every access.
//!
//! **Which bindings.** A binding `id` read only at proven element sites of
//! one kind (every receiver value an owner of the kind, or with R-TA-VIEW
//! `ta_view_elements` also a `subarray` view of such an owner: a view hold,
//! `emit_compute_view`), or owner-or-nullish sites (R-TA-HOLD-NULLISH: the
//! hold of `null` or `undefined` is length 0 (**Total** below), so every
//! access of it fails the kept bounds test and its exit's `[[Get]]`/`[[Set]]`
//! throws the TypeError at that access, as the unheld site's receiver test
//! does), where `id` is a parameter (not boxed, not rest, not
//! mapped by a sloppy `arguments` object, never written in the body), a module global
//! (no transfer, never written in the body), or a body local (R-TA-HOLD-LOCAL:
//! not boxed, not a closure capture, and no declaration or assignment of it
//! inside any loop of the body, `for` heads included). A sloppy
//! `arguments[i] = x` writes the parameter it maps, so a mapped parameter
//! counts as written. A live region is a loop, so a local written only outside
//! loops never changes while one is open: each region's entry takes the value
//! the binding has then (`undefined` before its declaration ran: length 0),
//! read from the local's plain boxed slot (`local_home`; a local in any other
//! representation is not held). A site is an element read or store whose
//! receiver is the binding, an untyped `a[i] = v` (`PutValueSet`) included.
//! A `const` local (VIEWHOLD1 Q4: `const buf = out.buf`) is a body local
//! written outside loops only, so R-TA-HOLD-LOCAL holds it already.
//!
//! **Which bodies.** Plain functions, methods and closures. Never a body
//! that can be suspended and resumed in the middle of a loop: async and
//! generator bodies, their state-machine closures (generator wrappers,
//! async-step continuations, resume frames). The caller passes that as
//! `resumable`. Never a body with a `try`, nor one lowered inside an open EH
//! scope: a call that throws leaves through a landing pad without the
//! refresh, and only a handler of the same function could bring control back
//! into the loop. Without a `try` (and outside async bodies, which are
//! excluded) no handler of this function exists, so no landing pad is made
//! in it at all (`stmt::eh_actions::push_close` needs an enclosing handler),
//! and no call is rewritten to `invoke`.
//!
//! **Live region.** The outermost loop statement that holds a proven site of
//! a held binding (`enter_loop` / `exit_loop` around `stmt::lower_stmt`). At
//! its entry the holds that loop serves are computed inline; inside it those
//! sites read the slots (promoted to SSA by mem2reg) and keep their bounds
//! test and their one slow exit. Outside every live region a proven site keeps
//! its per-access header path and calls carry no refresh.
//!
//! **Admission.** A loop is a live region only when holding pays:
//! - no call runs on its main path every iteration: no user call (a plain or
//!   `new` call, a super call, a call of a method of a user object), and no
//!   element access whose receiver has neither a typed-array kind nor a
//!   static type (the generic `[[Get]]`/`[[Set]]` helper call). A method call
//!   the lowering turns into inline code (`view.getUint32(..)`,
//!   `Math.imul(..)`) is not a call. A refresh after each such call would
//!   cost more than the header loads it saves;
//! - a hold is served once one iteration reaches one of its sites: with no
//!   call on the main path (above) nothing refreshes it, so the entry
//!   computation (a few loads, paid once per entry) replaces the receiver
//!   test, length load and base select of every access after the first;
//! - R-TA-HOLD-COND: a loop whose calls all stand in a branch (the arms of an
//!   `if`, the cases of a `switch`; never a loop condition or update, an
//!   `if` test at the top of the trip, or a loop inside the trip) is a live
//!   region when one trip can save more than it can pay (`trip_price`), in
//!   instructions: every site of a served hold outside the inner loops saves
//!   its header path (`SITE_*`), every inner loop that reads a hold saves the
//!   entry computation it would make as a region of its own (`COMPUTE_*`),
//!   a hold carried across an inner loop that does not read it costs its two
//!   slots (`ACROSS_LOOP`); against that every call the trip can make pays
//!   the refresh of every served hold (`COMPUTE_OWNER`, `REFRESH_VIEW`).
//!   Both sides take the most one path reaches, as the site count above
//!   does. The price decides only whether the region opens: the refresh and
//!   the region proof are those of every other region.
//!   `PERRY_TA_HOLD_COND=0` keeps such loops refused (A/B arm).
//!
//! **Refresh.** While a region is open, on the returning edge of every call
//! that may collect or write (`LlBlock::refresh_ta_holds_after_call`, reached
//! from the direct-call, void-call and indirect-call emitters, with the callee
//! filter `block::ta_hold_call_skips`): the binding is reloaded from its
//! GC-updated home (parameter or local slot, or module global) and both slots are
//! recomputed: an owner hold inline (plain loads, no call), a view hold by
//! one call of its shape's helper (`publish_view_refresh`: the view
//! computation out of line, a GC leaf with no call that only reads; the
//! caller stores the pair it returns, so the region proof sees the stores,
//! and `block::ta_hold_call_skips` lists the helper). Most such calls are
//! slow exits of fast paths, so the refresh is cold code. (For owner holds
//! an out-of-line shared helper pair measured smaller, +66 KB instead of
//! +143 KB of oxipng text, but 0.8% slower. For view holds the inline
//! refresh made oxipng filterLine 68 -> 145 KB; with the helper it is
//! 70 KB, at +0.24% instructions over the inline refresh, VIEWSIZE1.)
//!
//! **Proof.** Once the function is lowered, `prove_regions` walks the emitted
//! IR of each region (from its entry marker, and every block made while it
//! was open):
//! every call or invoke in it that is not an intrinsic, inline asm or on the
//! skip list must be followed by the stores of both slots of every served
//! hold before the next call. When a call misses them (a raw call line, a new
//! emitter), the region's holds are given back: every read of a slot computes
//! the pair first, as an access without a hold does. A check build
//! (`PERRY_VERIFY_FACTS=1`) stops instead, and
//! `PERRY_TA_HOLD_SABOTAGE=refuse` gives every region back, so that tests can
//! run that code.
//!
//! Nothing else changes a held pair: an owner is never resized, detaching or
//! externalizing it is a runtime call, a collection runs only at a call
//! (the back-edge poll is one) and does not move a byte cell (old arena), and the binding is written only by a call
//! (another function) or by the body (refused above).
//!
//! **Total.** The entry and the refresh run where the binding may hold
//! anything (a module global before its initializer ran): a value that is not
//! a heap owner of the kind's brands gives length 0 (and a base no site ever
//! addresses: length 0 fails every bounds test). No refresh dereferences a
//! non-owner. At a proven site the value IS such an owner, so the held pair
//! equals what the site's header path would load.
//!
//! `PERRY_TA_HOLD=0` holds nothing (A/B arm). `PERRY_TA_HOLD_SABOTAGE=norefresh`
//! (negative control) drops the refresh after calls (and the region proof):
//! `tests/parity/language/typed-array/ta-hold-rebind.ts`, whose held global
//! is replaced by a valueOf running inside a call of the loop, must then
//! differ from node. A collection alone never makes a held pair stale: byte
//! cells never move (`BYTE_CELLS_MOVE`; `ta-hold-gc.ts` is a stress case).
use std::collections::BTreeMap;

use perry_hir::{Expr, Stmt};

use super::receiver_range::{emit_field_ptr, emit_fused_receiver_test, HANDLE_FLOOR};
use super::FnCtx;
use crate::block::TaHold;
use crate::types::{DOUBLE, I1, I32, I64, I8};

/// The zeroed cell a non-owner addresses at the inline entry computation:
/// the handle sits this far into it.
const EMPTY_HANDLE_OFFSET: i64 = 16;
const EMPTY_BYTES: u32 = 64;
/// Name prefix of the module's constant empty cell ([`empty_cell_global`]).
const EMPTY_CELL: &str = "perry_ta_hold_empty";
const _: () = assert!(!crate::runtime_abi::BYTE_CELLS_MOVE);
const _: () = assert!(crate::target_layout::GC_HEADER_SIZE_BYTES as i64 <= EMPTY_HANDLE_OFFSET);
const _: () =
    assert!(crate::runtime_abi::BYTES_STORE as i64 + 8 + EMPTY_HANDLE_OFFSET <= EMPTY_BYTES as i64);
const _: () =
    assert!(crate::runtime_abi::BYTES_LEN as i64 + 4 + EMPTY_HANDLE_OFFSET <= EMPTY_BYTES as i64);

/// A served hold must be reachable this many times in one iteration.
const MIN_SITES_PER_ITERATION: u32 = 1;

pub(crate) fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_TA_HOLD").ok().as_deref(),
        Some("0") | Some("off") | Some("false")
    )
}

/// `PERRY_TA_HOLD_CONST=0`: no `const` local holds, no reference-store
/// (`PutValueSet`) sites and the old serve rule (every served hold needs two
/// sites per iteration): the admission of main (A/B arm).
fn const_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_TA_HOLD_CONST").ok().as_deref(),
        Some("0") | Some("off") | Some("false")
    )
}

/// `PERRY_TA_HOLD_RMW=0`: a read-modify-write takes no held slots and
/// `x[k]++` is no hold site: main before R-TA-HOLD covered them (A/B arm).
pub(crate) fn rmw_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_TA_HOLD_RMW").ok().as_deref(),
        Some("0") | Some("off") | Some("false")
    )
}

/// `PERRY_TA_HOLD_COND=0`: a loop with a call in a branch is no live region
/// (R-TA-HOLD-COND off: the A/B arm).
fn cond_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_TA_HOLD_COND").ok().as_deref(),
        Some("0") | Some("off") | Some("false")
    )
}

/// R-TA-HOLD-COND prices, in instructions (x86-64, counted on the emitted
/// code of the two forms). The header path a held access leaves out: binding
/// load, handle test, length load, storage flag test and base load of an
/// owner; a site a view may reach also tests the view bit.
const SITE_OWNER: i64 = 9;
const SITE_VIEW: i64 = 11;
/// `emit_compute` of an owner hold: the entry computation and the refresh.
const COMPUTE_OWNER: i64 = 18;
/// `view_pair` inline (the entry of a view hold) and through its helper
/// (the refresh: the call, the helper's body, two extracts, two stores).
const COMPUTE_VIEW: i64 = 100;
const REFRESH_VIEW: i64 = 108;
/// A held pair kept across an inner loop that does not read it: two slots
/// stored before the loop and loaded after it.
const ACROSS_LOOP: i64 = 4;

pub(super) fn diag() -> bool {
    std::env::var("PERRY_TA_HOLD_DIAG").as_deref() == Ok("1")
}

/// Negative control: no refresh after calls (entry computation kept).
pub(crate) fn sabotaged_norefresh() -> bool {
    std::env::var("PERRY_TA_HOLD_SABOTAGE").as_deref() == Ok("norefresh")
}

/// Control: every region is given back as if its proof had failed.
fn sabotaged_refuse() -> bool {
    std::env::var("PERRY_TA_HOLD_SABOTAGE").as_deref() == Ok("refuse")
}

/// An element site `id[..]` with its element offset.
fn site(e: &Expr) -> Option<(u32, u32)> {
    // `id[k] = v` spelled as a reference store (an unannotated binding):
    // the same element site when the receiver is the binding itself. Part of
    // the `const` hold change: `PERRY_TA_HOLD_CONST=0` keeps such a store a
    // generic `[[Set]]` (a call that refuses the region), as before.
    if let Expr::PutValueSet {
        target,
        receiver,
        element_offset,
        ..
    } = e
    {
        if !const_enabled() {
            return None;
        }
        return match (target.as_ref(), receiver.as_ref()) {
            (Expr::LocalGet(id), Expr::LocalGet(r)) if id == r && *element_offset != 0 => {
                Some((*id, *element_offset))
            }
            _ => None,
        };
    }
    let (object, offset) = match e {
        Expr::IndexGet {
            object,
            element_offset,
            ..
        }
        | Expr::IndexSet {
            object,
            element_offset,
            ..
        }
        | Expr::Uint8ArrayGet {
            array: object,
            element_offset,
            ..
        }
        | Expr::Uint8ArraySet {
            array: object,
            element_offset,
            ..
        }
        | Expr::BufferIndexGet {
            buffer: object,
            element_offset,
            ..
        }
        | Expr::BufferIndexSet {
            buffer: object,
            element_offset,
            ..
        } => (object, *element_offset),
        // `id[k]++`: its admitted arm reads and writes the element through
        // the held slots (`typed_element::rmw_held`).
        Expr::IndexUpdate {
            object,
            element_offset,
            ..
        } if rmw_enabled() => (object, *element_offset),
        // `a[i] = v` where `a` has no static type: the computed store keeps
        // its PutValue form and reaches the same proven element store
        // (`proxy_reflect` -> `index_set`) with `target` as the receiver.
        Expr::PutValueSet {
            target,
            key,
            receiver,
            element_offset,
            ..
        } if matches!((target.as_ref(), receiver.as_ref()), (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b)
            && !matches!(key.as_ref(), Expr::String(_)) =>
        {
            (target, *element_offset)
        }
        _ => return None,
    };
    match object.as_ref() {
        Expr::LocalGet(id) if offset != 0 => Some((*id, offset)),
        _ => None,
    }
}

/// The receiver of an element access, whatever its form.
fn element_receiver(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::IndexGet { object, .. }
        | Expr::IndexSet { object, .. }
        | Expr::PutValueSet { target: object, .. } => Some(object),
        _ => None,
    }
}

/// An element site of `id` stands in a loop of `stmts`.
fn site_in_loop(stmts: &[Stmt], id: u32) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. } => {
            sites_in(std::slice::from_ref(s), id) > 0
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            site_in_loop(then_branch, id)
                || else_branch.as_ref().is_some_and(|b| site_in_loop(b, id))
        }
        Stmt::Switch { cases, .. } => cases.iter().any(|c| site_in_loop(&c.body, id)),
        Stmt::Labeled { body, .. } => site_in_loop(std::slice::from_ref(body.as_ref()), id),
        // A body with a `try` holds and resolves nothing (`install`).
        _ => false,
    })
}

/// A loop statement somewhere in `stmts` (not inside a closure body).
fn has_loop(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. } => true,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => has_loop(then_branch) || else_branch.as_ref().is_some_and(|b| has_loop(b)),
        Stmt::Switch { cases, .. } => cases.iter().any(|c| has_loop(&c.body)),
        Stmt::Labeled { body, .. } => has_loop(std::slice::from_ref(body.as_ref())),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            has_loop(body)
                || catch.as_ref().is_some_and(|c| has_loop(&c.body))
                || finally.as_ref().is_some_and(|f| has_loop(f))
        }
        _ => false,
    })
}

fn has_try(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Try { .. } => true,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => has_try(then_branch) || else_branch.as_ref().is_some_and(|b| has_try(b)),
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            has_try(body)
        }
        Stmt::Switch { cases, .. } => cases.iter().any(|c| has_try(&c.body)),
        Stmt::Labeled { body, .. } => has_try(std::slice::from_ref(body.as_ref())),
        _ => false,
    })
}

pub(crate) fn brands(kind: u8) -> Vec<u8> {
    if kind == 1 {
        super::u8_buffer_read::U8_BRANDS.to_vec()
    } else {
        vec![super::byte_cell::brand_for_kind(kind)]
    }
}

/// Install the holds of this body (module docs). `resumable`: an async or
/// generator body or one of their state-machine closures.
pub(crate) fn install(
    ctx: &mut FnCtx<'_>,
    params: &[perry_hir::Param],
    body: &[Stmt],
    resumable: bool,
) {
    if resumable
        || !enabled()
        || ctx.wpfacts_off
        || ctx.block().is_terminated()
        || has_try(body)
        || ctx.func.innermost_eh_scope().is_some()
    {
        return;
    }
    let mapped: Vec<u32> = crate::codegen::arguments::mapped_arguments_params(params)
        .into_iter()
        .map(|(_, param)| param)
        .collect();
    let mut kinds: BTreeMap<u32, Option<u8>> = BTreeMap::new();
    let mut views: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    {
        let c: &FnCtx<'_> = ctx;
        crate::collectors::for_each_expr_in_stmts(body, &mut |e| {
            if let Some((id, offset)) = site(e) {
                if let Some(kind) = super::typed_element::hold_site_kind(c, offset) {
                    // A site that may receive a view (R-TA-VIEW) makes the
                    // hold a view hold (`emit_compute_view`).
                    if c.wpfacts.ta_view_elements.contains(&offset) {
                        views.insert(id);
                    }
                    let entry = kinds.entry(id).or_insert(Some(kind));
                    if *entry != Some(kind) {
                        *entry = None;
                    }
                }
            }
        });
    }
    for (id, kind) in kinds {
        if diag() && !params.iter().any(|p| p.id == id) && !ctx.module_globals.contains_key(&id) {
            eprintln!(
                "[perry ta hold local] fn={} id={id} kind={kind:?} const_once={} boxed={} rooted={} rep={} written={}",
                ctx.func.name,
                const_let_once(body, id),
                ctx.boxed_vars.contains(&id),
                ctx.receiver_descriptors.rooted_box_slot(id).is_some(),
                ctx.local_slot_reps.contains_key(&id),
                written_by_expr(body, id)
            );
        }
        let Some(kind) = kind else { continue };
        let source = if let Some(global) = ctx.module_globals.get(&id) {
            if ctx.module_global_transfers.contains_key(&id) {
                continue;
            }
            format!("@{global}")
        } else if params.iter().any(|p| p.id == id && !p.is_rest)
            && !mapped.contains(&id)
            && !ctx.boxed_vars.contains(&id)
            && ctx.receiver_descriptors.rooted_box_slot(id).is_none()
        {
            match ctx.locals.get(&id) {
                Some(slot) => slot.clone(),
                None => continue,
            }
        } else if !params.iter().any(|p| p.id == id)
            && !ctx.boxed_vars.contains(&id)
            && !ctx.closure_captures.contains_key(&id)
            && written_outside_loops_only(body, id)
        {
            // R-TA-HOLD-LOCAL: resolved at each region's entry (`local_home`),
            // once the declaration has made the binding's slot.
            String::new()
        } else {
            continue;
        };
        if !source.is_empty() && binding_written(body, id) {
            continue;
        }
        // R-TA-RESOLVE-ONCE takes the binding out of the loops' hands.
        if !views.contains(&id) && site_in_loop(body, id) {
            let global = ctx.module_globals.contains_key(&id);
            if !source.is_empty() && !global {
                if super::ta_resolve::param(ctx, id, kind, &source) {
                    continue;
                }
            } else if !global && const_let_once(body, id) {
                super::ta_resolve::expect_let(ctx, id, kind);
            }
        }
        // The frame slots are made when a region first serves the hold
        // (`enter_loop`): a hold no loop serves costs the frame nothing.
        let hold = TaHold {
            source,
            brands: brands(kind),
            len_slot: String::new(),
            data_slot: String::new(),
            empty: String::new(),
            view: views.contains(&id),
        };
        if diag() {
            eprintln!(
                "[perry ta hold] fn={} id={id} kind={kind} view={}",
                ctx.func.name, hold.view
            );
        }
        ctx.ta_held.insert(id, (kind, hold));
    }
}

/// The binding itself is assigned somewhere in the body (element writes are
/// not binding writes).
fn binding_written(body: &[Stmt], id: u32) -> bool {
    written_by_expr(body, id) || has_let(body, id)
}

fn written_by_expr(body: &[Stmt], id: u32) -> bool {
    let mut written = false;
    crate::collectors::for_each_expr_in_stmts(body, &mut |e| match e {
        Expr::LocalSet(target, _) if *target == id => written = true,
        Expr::Update { id: target, .. } if *target == id => written = true,
        _ => {}
    });
    written
}

/// `id` is declared exactly once in `stmts`, by a `const` (`mutable: false`).
fn const_let_once(stmts: &[Stmt], id: u32) -> bool {
    fn count(stmts: &[Stmt], id: u32, consts: &mut u32, others: &mut u32) {
        for s in stmts {
            match s {
                Stmt::Let {
                    id: target,
                    mutable,
                    ..
                } if *target == id => {
                    if *mutable {
                        *others += 1;
                    } else {
                        *consts += 1;
                    }
                }
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    count(then_branch, id, consts, others);
                    if let Some(b) = else_branch {
                        count(b, id, consts, others);
                    }
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                    count(body, id, consts, others)
                }
                Stmt::For { init, body, .. } => {
                    if let Some(i) = init.as_deref() {
                        count(std::slice::from_ref(i), id, consts, others);
                    }
                    count(body, id, consts, others);
                }
                Stmt::Switch { cases, .. } => {
                    for c in cases {
                        count(&c.body, id, consts, others);
                    }
                }
                Stmt::Labeled { body, .. } => {
                    count(std::slice::from_ref(body.as_ref()), id, consts, others)
                }
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => {
                    count(body, id, consts, others);
                    if let Some(c) = catch {
                        count(&c.body, id, consts, others);
                    }
                    if let Some(f) = finally {
                        count(f, id, consts, others);
                    }
                }
                _ => {}
            }
        }
    }
    let (mut consts, mut others) = (0, 0);
    count(stmts, id, &mut consts, &mut others);
    consts == 1 && others == 0
}

fn has_let(stmts: &[Stmt], id: u32) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Let { id: target, .. } => *target == id,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => has_let(then_branch, id) || else_branch.as_ref().is_some_and(|b| has_let(b, id)),
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => has_let(body, id),
        Stmt::For { init, body, .. } => {
            init.as_deref()
                .is_some_and(|i| has_let(std::slice::from_ref(i), id))
                || has_let(body, id)
        }
        Stmt::Switch { cases, .. } => cases.iter().any(|c| has_let(&c.body, id)),
        Stmt::Labeled { body, .. } => has_let(std::slice::from_ref(body.as_ref()), id),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            has_let(body, id)
                || catch.as_ref().is_some_and(|c| has_let(&c.body, id))
                || finally.as_ref().is_some_and(|f| has_let(f, id))
        }
        _ => false,
    })
}

/// R-TA-HOLD-LOCAL: no declaration or assignment of `id` lies inside a loop
/// of the body (a `for` head included). A live region is a loop, so the
/// binding never changes while one is open; each region's entry reads the
/// value the binding has then. (A `var` is a hoisted `Let` of `undefined`
/// plus the `Let` of its declarator.)
fn written_outside_loops_only(body: &[Stmt], id: u32) -> bool {
    /// Any `Let` of `id` inside a loop; every outermost loop statement.
    fn walk<'a>(
        stmts: &'a [Stmt],
        id: u32,
        in_loop: bool,
        looped_let: &mut bool,
        loops: &mut Vec<&'a Stmt>,
    ) {
        for s in stmts {
            match s {
                Stmt::Let { id: target, .. } if *target == id => *looped_let |= in_loop,
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    walk(then_branch, id, in_loop, looped_let, loops);
                    if let Some(b) = else_branch {
                        walk(b, id, in_loop, looped_let, loops);
                    }
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                    if !in_loop {
                        loops.push(s);
                    }
                    walk(body, id, true, looped_let, loops);
                }
                Stmt::For { init, body, .. } => {
                    if !in_loop {
                        loops.push(s);
                    }
                    if let Some(i) = init {
                        walk(
                            std::slice::from_ref(i.as_ref()),
                            id,
                            true,
                            looped_let,
                            loops,
                        );
                    }
                    walk(body, id, true, looped_let, loops);
                }
                Stmt::Switch { cases, .. } => {
                    for c in cases {
                        walk(&c.body, id, in_loop, looped_let, loops);
                    }
                }
                Stmt::Labeled { body, .. } => walk(
                    std::slice::from_ref(body.as_ref()),
                    id,
                    in_loop,
                    looped_let,
                    loops,
                ),
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => {
                    walk(body, id, in_loop, looped_let, loops);
                    if let Some(c) = catch {
                        walk(&c.body, id, in_loop, looped_let, loops);
                    }
                    if let Some(f) = finally {
                        walk(f, id, in_loop, looped_let, loops);
                    }
                }
                _ => {}
            }
        }
    }
    let (mut looped_let, mut loops) = (false, Vec::new());
    walk(body, id, false, &mut looped_let, &mut loops);
    !looped_let
        && loops
            .iter()
            .all(|l| writes_of(std::slice::from_ref(*l), id) == 0)
}

/// Assignments of the binding (`LocalSet`, `Update`) in `stmts`.
fn writes_of(stmts: &[Stmt], id: u32) -> u32 {
    let mut n = 0;
    crate::collectors::for_each_expr_in_stmts(stmts, &mut |e| match e {
        Expr::LocalSet(target, _) if *target == id => n += 1,
        Expr::Update { id: target, .. } if *target == id => n += 1,
        _ => {}
    });
    n
}

/// The slot a held body local is read from: its plain boxed home, the one
/// `literals_vars` loads for a `LocalGet` with no other representation.
/// `None` (not held in this region) when the declaration was not lowered yet
/// or the binding lives in any other representation: a value record, a
/// stack array record, a scoped temp, an i32 or f64 numeric slot, a receiver
/// descriptor, a scalar-replaced object, array or uppercase source (their
/// `locals` entry is a dummy slot), or a box made after `install` (boxes,
/// scope objects, TDZ boxes).
pub(super) fn local_home(ctx: &FnCtx<'_>, id: u32) -> Option<String> {
    let slot = ctx.locals.get(&id)?;
    let other_rep = ctx.pod_records.contains_key(&id)
        || ctx.array_stack_records.contains_key(&id)
        || ctx.scoped_temp_roots.iter().any(|(t, _)| *t == id)
        || super::slot_rep::canonical_local_i32_slot(ctx, id).is_some()
        || ctx.i32_counter_slots.contains_key(&id)
        || ctx.numeric_accumulator_f64_slots.contains_key(&id)
        || ctx.receiver_descriptors.rooted_box_slot(id).is_some()
        || ctx.scalar_replaced.contains_key(&id)
        || ctx.scalar_replaced_arrays.contains_key(&id)
        || ctx.scalar_replaced_uppercase_sources.contains_key(&id)
        || ctx.boxed_vars.contains(&id)
        || ctx.prealloc_boxes.contains(&id)
        || ctx.tdz_boxes.contains(&id);
    (!other_rep).then(|| slot.clone())
}

/// A call the loop's main path makes (module docs, admission).
fn main_path_call(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        // A method-shaped call lowers inline when the receiver is a builtin
        // the lowering knows (DataView, Math, typed arrays); a call of a
        // method of a user object is a call.
        Expr::Call { callee, .. } => match callee.as_ref() {
            Expr::PropertyGet { object, .. } => !builtin_receiver(ctx, object),
            _ => true,
        },
        Expr::RegionCall { .. }
        | Expr::New { .. }
        | Expr::StaticMethodCall { .. }
        | Expr::SuperCall(..)
        | Expr::SuperMethodCall { .. }
        | Expr::SuperMethodCallSpread { .. }
        | Expr::ObjectSuperMethodCall { .. }
        | Expr::AsyncFirstCall { .. }
        | Expr::JsCallFunction { .. }
        | Expr::JsCallMethod { .. }
        | Expr::JsCallValue { .. } => true,
        _ => element_receiver(e).is_some_and(|object| generic_receiver(ctx, e, object)),
    }
}

/// A receiver whose methods the lowering turns into inline code or runtime
/// leaf helpers: a builtin namespace/global, or a binding whose static type
/// is a builtin (DataView, a typed array, ...).
fn builtin_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    match object {
        Expr::LocalGet(id) => ctx.local_type_hint(id).is_some_and(|t| {
            matches!(t, perry_hir::types::Type::Named(name)
                if crate::expr::typed_element::type_kind(t).is_some() || name == "DataView")
        }),
        Expr::GlobalGet(..) => true,
        _ => false,
    }
}

/// An element access the lowering sends to the generic `[[Get]]`/`[[Set]]`
/// helper: a binding receiver with no typed kind at this site and no static
/// type at all.
fn generic_receiver(ctx: &FnCtx<'_>, e: &Expr, object: &Expr) -> bool {
    let Expr::LocalGet(id) = object else {
        return false;
    };
    if site(e)
        .is_some_and(|(_, offset)| super::typed_element::hold_site_kind(ctx, offset).is_some())
    {
        return false;
    }
    if ctx.module_globals.contains_key(id) {
        return !ctx.module_global_proven_types.contains_key(id);
    }
    matches!(
        ctx.local_type_hint(id),
        None | Some(perry_hir::types::Type::Any) | Some(perry_hir::types::Type::Unknown)
    )
}

/// Sites of `id` in one expression tree.
fn sites_in(stmts: &[Stmt], id: u32) -> u32 {
    let mut n = 0;
    crate::collectors::for_each_expr_in_stmts(stmts, &mut |e| {
        if site(e).is_some_and(|(site_id, _)| site_id == id) {
            n += 1;
        }
    });
    n
}

/// What a path through one trip adds up: `plain` for the statements and
/// conditions of the trip itself, `nested` for a loop inside it.
struct Count<'a> {
    plain: &'a dyn Fn(&[Stmt]) -> i64,
    nested: &'a dyn Fn(&Stmt) -> i64,
}

impl Count<'_> {
    fn expr(&self, e: &Expr) -> i64 {
        (self.plain)(&[Stmt::Expr(e.clone())])
    }
}

/// The most one path adds up: `through` falls off the end, `out` leaves by
/// break/continue/return/throw. `None`: no such path.
#[derive(Clone, Copy)]
struct Paths {
    through: Option<i64>,
    out: Option<i64>,
}

fn max_opt(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

fn seq_paths(stmts: &[Stmt], count: &Count<'_>) -> Paths {
    let mut through = Some(0i64);
    let mut out = None;
    for s in stmts {
        let Some(before) = through else { break };
        let p = stmt_paths(s, count);
        out = max_opt(out, p.out.map(|o| before + o));
        through = p.through.map(|t| before + t);
    }
    Paths { through, out }
}

fn stmt_paths(s: &Stmt, count: &Count<'_>) -> Paths {
    match s {
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            let c = count.expr(condition);
            let t = seq_paths(then_branch, count);
            let e = else_branch.as_ref().map_or(
                Paths {
                    through: Some(0),
                    out: None,
                },
                |b| seq_paths(b, count),
            );
            Paths {
                through: max_opt(t.through, e.through).map(|n| n + c),
                out: max_opt(t.out, e.out).map(|n| n + c),
            }
        }
        Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => Paths {
            through: None,
            out: Some(0),
        },
        Stmt::Return(..) | Stmt::Throw(..) => Paths {
            through: None,
            out: Some((count.plain)(std::slice::from_ref(s))),
        },
        Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. } => Paths {
            through: Some((count.nested)(s)),
            out: None,
        },
        Stmt::Labeled { body, .. } => stmt_paths(body, count),
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            let c = count.expr(discriminant);
            let mut best = Some(0i64);
            for case in cases {
                let p = seq_paths(&case.body, count);
                best = max_opt(best, max_opt(p.through, p.out));
            }
            Paths {
                through: best.map(|n| n + c),
                out: None,
            }
        }
        _ => Paths {
            through: Some((count.plain)(std::slice::from_ref(s))),
            out: None,
        },
    }
}

/// The most one iteration of `stmt` (a loop) adds up.
fn trip_most(stmt: &Stmt, count: &Count<'_>) -> i64 {
    let (head, body): (i64, &[Stmt]) = match stmt {
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            (count.expr(condition), body)
        }
        Stmt::For {
            condition,
            update,
            body,
            ..
        } => (
            condition.as_ref().map_or(0, |c| count.expr(c))
                + update.as_ref().map_or(0, |u| count.expr(u)),
            body,
        ),
        _ => return 0,
    };
    let p = seq_paths(body, count);
    head + max_opt(p.through, p.out).unwrap_or(0)
}

/// The most sites of `id` one iteration of `stmt` (a loop) reaches. A nested
/// loop repeats its sites.
fn per_iteration(stmt: &Stmt, id: u32) -> u32 {
    trip_most(
        stmt,
        &Count {
            plain: &|stmts| i64::from(sites_in(stmts, id)),
            nested: &|s| 2 * i64::from(sites_in(std::slice::from_ref(s), id)),
        },
    ) as u32
}

/// Calls (`main_path_call`) anywhere in `stmts`.
fn calls_in(ctx: &FnCtx<'_>, stmts: &[Stmt]) -> u32 {
    let mut n = 0;
    crate::collectors::for_each_expr_in_stmts(stmts, &mut |e| {
        if main_path_call(ctx, e) {
            n += 1;
        }
    });
    n
}

/// R-TA-HOLD-COND: the most calls one pass over `stmts` makes when every
/// call stands in a branch (`in_branch`: these statements are an arm of an
/// `if` or a `switch` case already). `None`: a call runs outside every
/// branch, or inside a loop of the trip (any number of times).
fn branch_calls(ctx: &FnCtx<'_>, stmts: &[Stmt], in_branch: bool) -> Option<u32> {
    let mut most = 0u32;
    for s in stmts {
        most += match s {
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let test = calls_in(ctx, &[Stmt::Expr(condition.clone())]);
                if test > 0 && !in_branch {
                    return None;
                }
                let then = branch_calls(ctx, then_branch, true)?;
                let other = match else_branch {
                    Some(b) => branch_calls(ctx, b, true)?,
                    None => 0,
                };
                test + then.max(other)
            }
            Stmt::Switch { cases, .. } => {
                // A case can fall into the next one: the cases add up. A
                // call that is in no case body is in the discriminant or in
                // a case test and runs before the branch.
                let mut in_bodies = 0;
                let mut bodies = 0;
                for case in cases {
                    in_bodies += calls_in(ctx, &case.body);
                    bodies += branch_calls(ctx, &case.body, true)?;
                }
                let before = calls_in(ctx, std::slice::from_ref(s)) - in_bodies;
                if before > 0 && !in_branch {
                    return None;
                }
                before + bodies
            }
            Stmt::Labeled { body, .. } => {
                branch_calls(ctx, std::slice::from_ref(body.as_ref()), in_branch)?
            }
            Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. } => {
                if calls_in(ctx, std::slice::from_ref(s)) > 0 {
                    return None;
                }
                0
            }
            other => {
                let n = calls_in(ctx, std::slice::from_ref(other));
                if n > 0 && !in_branch {
                    return None;
                }
                n
            }
        };
    }
    Some(most)
}

/// R-TA-HOLD-COND: what one trip of the loop `stmt` can save with `holds`
/// served and what it can pay for their refreshes (module docs, admission).
/// `None`: a call of the loop does not stand in a branch.
fn trip_price(ctx: &FnCtx<'_>, stmt: &Stmt, holds: &[(u32, bool)]) -> Option<(i64, i64)> {
    let calls = match stmt {
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            if calls_in(ctx, &[Stmt::Expr(condition.clone())]) > 0 {
                return None;
            }
            branch_calls(ctx, body, false)?
        }
        Stmt::For { body, .. } => {
            let mut head = stmt.clone();
            if let Stmt::For { body, .. } = &mut head {
                body.clear();
            }
            if calls_in(ctx, std::slice::from_ref(&head)) > 0 {
                return None;
            }
            branch_calls(ctx, body, false)?
        }
        _ => return None,
    };
    let mut saved = 0i64;
    let mut refresh = 0i64;
    for (id, view) in holds {
        let (site, compute) = if *view {
            (SITE_VIEW, COMPUTE_VIEW)
        } else {
            (SITE_OWNER, COMPUTE_OWNER)
        };
        saved += trip_most(
            stmt,
            &Count {
                plain: &|stmts| site * i64::from(sites_in(stmts, *id)),
                nested: &|s| {
                    if sites_in(std::slice::from_ref(s), *id) > 0 {
                        compute
                    } else {
                        -ACROSS_LOOP
                    }
                },
            },
        );
        refresh += if *view { REFRESH_VIEW } else { COMPUTE_OWNER };
    }
    Some((saved, i64::from(calls) * refresh))
}

/// Before a loop statement is lowered: open a live region when this is the
/// outermost loop holding a proven site of a held binding and the loop is
/// admitted (module docs). Returns whether `exit_loop` must run after it.
pub(crate) fn enter_loop(ctx: &mut FnCtx<'_>, stmt: &Stmt) -> bool {
    if ctx.ta_held.is_empty() {
        return false;
    }
    let counter = ctx.func.reg_counter();
    if counter.ta_hold_depth() > 0 {
        counter.set_ta_hold_depth(counter.ta_hold_depth() + 1);
        return true;
    }
    let mut candidates: Vec<(u32, TaHold)> = Vec::new();
    let mut call: Option<String> = None;
    {
        let c: &FnCtx<'_> = ctx;
        crate::collectors::for_each_expr_in_stmts(std::slice::from_ref(stmt), &mut |e| {
            if call.is_none() && main_path_call(c, e) {
                call = Some(format!("{e:?}").chars().take(160).collect());
            }
            if let Some((id, offset)) = site(e) {
                if let (Some(kind), Some((held_kind, hold))) = (
                    super::typed_element::hold_site_kind(c, offset),
                    c.ta_held.get(&id),
                ) {
                    if *held_kind == kind
                        && !candidates.iter().any(|(i, _)| *i == id)
                        && !super::ta_resolve::is_resolved(c, id)
                    {
                        let mut hold = hold.clone();
                        if hold.source.is_empty() {
                            match local_home(c, id) {
                                Some(slot) => hold.source = slot,
                                None => return,
                            }
                        }
                        candidates.push((id, hold));
                    }
                }
            }
        });
    }
    if candidates.is_empty() {
        return false;
    }
    // A loop with a loop inside: a hold reached once per iteration would stay
    // live (two registers) across the inner loop for one saved header decode
    // per outer iteration (FLCODE2: insertTreeRange's tree walk, +2.0 G on
    // oxipng). Such a hold joins the region only on its own two sites.
    let nested = match stmt {
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            has_loop(body)
        }
        _ => false,
    };
    let strong = candidates
        .iter()
        .any(|(id, _)| per_iteration(stmt, *id) >= MIN_SITES_PER_ITERATION);
    let serving_ids: Vec<u32> = candidates
        .iter()
        .filter(|(id, _)| {
            let n = per_iteration(stmt, *id);
            n >= MIN_SITES_PER_ITERATION || (strong && n >= 1 && !nested && const_enabled())
        })
        .map(|(id, _)| *id)
        .collect();
    // R-TA-HOLD-COND: calls in branches only, and a trip saves more than
    // their refreshes cost.
    let mut price = None;
    if call.is_some() && cond_enabled() {
        let holds: Vec<(u32, bool)> = serving_ids
            .iter()
            .filter_map(|id| {
                let (_, hold) = candidates.iter().find(|(c, _)| c == id)?;
                Some((*id, hold.view))
            })
            .collect();
        price = trip_price(ctx, stmt, &holds);
        if price.is_some_and(|(saved, paid)| saved > paid) {
            call = None;
        }
    }
    let admitted = !serving_ids.is_empty() && call.is_none() && !ctx.block().is_terminated();
    let mut serving: Vec<TaHold> = Vec::new();
    for id in &serving_ids {
        if admitted {
            materialize_slots(ctx, *id);
        }
        // The candidate's hold carries this region's home (R-TA-HOLD-LOCAL:
        // `local_home` at this entry); the frame slots are the binding's.
        let Some((_, cand)) = candidates.iter().find(|(c, _)| c == id) else {
            continue;
        };
        let mut hold = cand.clone();
        if let Some((_, held)) = ctx.ta_held.get(id) {
            hold.len_slot = held.len_slot.clone();
            hold.data_slot = held.data_slot.clone();
            hold.empty = held.empty.clone();
        }
        serving.push(hold);
    }
    if diag() {
        eprintln!(
            "[perry ta hold loop] fn={} candidates={} serving={} per_iter={:?} price={:?} call={}",
            ctx.func.name,
            candidates.len(),
            serving.len(),
            candidates
                .iter()
                .map(|(id, _)| (*id, per_iteration(stmt, *id)))
                .collect::<Vec<_>>(),
            price,
            call.as_deref().unwrap_or("-")
        );
    }
    if serving.is_empty() || call.is_some() || ctx.block().is_terminated() {
        return false;
    }
    let compute_block = ctx.current_block;
    let compute_start = ctx.block().insts().len();
    for hold in &serving {
        ctx.block().emit_raw("; ta.hold.entry");
        emit_compute(ctx.block(), hold);
        if hold.view {
            publish_view_refresh(ctx, &hold.brands);
        }
    }
    // The region starts here; `prove_regions` finds it by this marker.
    let marker = format!("; ta.hold.region {}", ctx.ta_hold_regions.len());
    ctx.block().emit_raw(marker.clone());
    let region = Region {
        entry: ctx.block().label.clone(),
        marker,
        first_block: ctx.func.num_blocks(),
        blocks: Vec::new(),
        holds: serving.clone(),
        compute: (ctx.current_block == compute_block)
            .then(|| (compute_block, compute_start..ctx.block().insts().len())),
        sunk: None,
    };
    ctx.ta_hold_regions.push(region);
    #[cfg(test)]
    if INJECT_RAW_CALL.with(|c| c.get()) {
        ctx.block().emit_raw("  call void @js_gc_collect()");
    }
    let counter = ctx.func.reg_counter();
    for hold in serving {
        counter.push_ta_hold(hold);
    }
    counter.set_ta_hold_depth(1);
    true
}

/// R-TA-HOLD-EMPTY: `PERRY_TA_HOLD_EMPTY=0` keeps the empty cell in the frame
/// of every function with a hold, zeroed at its entry.
fn constant_empty_cell() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_TA_HOLD_EMPTY").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// The module's empty cell (no `@`). It carries the module prefix for the
/// reason `LlModule::null_guard_global` does.
fn empty_cell_global(module_prefix: &str) -> String {
    format!("{EMPTY_CELL}_{module_prefix}")
}

/// Define the module's empty cell; a module without a hold drops it.
///
/// It is a constant: nothing may write it. The held base of a non-owner lies
/// inside the cell (its flags are zero, so the elements count as inline), and
/// its held length is 0. A store through a held base therefore
/// - tested its index below that length, or
/// - is an in-bounds site (R-TA-INBOUNDS), or
/// - tested its index below a constant length (R-TA-LEN-CONST).
///
/// The last two do not see a held length of 0. Their site's proof carries
/// them: every value of the binding is an owner of that length. A `var` or an
/// unassigned `let` keeps `undefined` among its values and has no such proof,
/// and a `const` or `let` read before its declaration ran throws in front of
/// the access (`typed-array/fixed-length-before-birth.ts`).
pub(crate) fn define_empty_cell(module: &mut crate::module::LlModule, module_prefix: &str) {
    if constant_empty_cell() {
        module.add_raw_global(format!(
            "@{} = internal constant [{EMPTY_BYTES} x i8] zeroinitializer, align 8",
            empty_cell_global(module_prefix)
        ));
    }
}

/// The frame slots of the hold of `id`, made on its first served region. One
/// zeroed empty cell, shared by every hold.
fn materialize_slots(ctx: &mut FnCtx<'_>, id: u32) {
    if ctx
        .ta_held
        .get(&id)
        .is_none_or(|(_, h)| !h.len_slot.is_empty())
    {
        return;
    }
    let empty = match ctx.ta_held.values().find(|(_, h)| !h.empty.is_empty()) {
        Some((_, h)) => h.empty.clone(),
        None if constant_empty_cell() => {
            format!("@{}", empty_cell_global(ctx.strings.module_prefix()))
        }
        None => {
            let cell = ctx.func.alloca_entry_bytes_aligned(EMPTY_BYTES, 8);
            ctx.func
                .entry_allocas_push_store("[64 x i8]", "zeroinitializer", &cell);
            cell
        }
    };
    let len_slot = ctx.func.alloca_entry(I32);
    ctx.func.entry_allocas_push_store(I32, "0", &len_slot);
    let data_slot = ctx.func.alloca_entry(I64);
    ctx.func.entry_allocas_push_store(I64, "0", &data_slot);
    if let Some((_, h)) = ctx.ta_held.get_mut(&id) {
        h.len_slot = len_slot;
        h.data_slot = data_slot;
        h.empty = empty;
    }
}

/// Close one loop of a live region; closing the outermost one records the
/// blocks the region emitted (`prove_regions` checks them).
pub(crate) fn exit_loop(ctx: &mut FnCtx<'_>) {
    let counter = ctx.func.reg_counter();
    counter.set_ta_hold_depth(counter.ta_hold_depth().saturating_sub(1));
    if counter.ta_hold_depth() > 0 {
        return;
    }
    counter.clear_ta_holds();
    let end = ctx.func.num_blocks();
    let Some(index) = ctx.ta_hold_regions.len().checked_sub(1) else {
        return;
    };
    // The region ends here: what is lowered next into the current block (the
    // loop's exit) is after the loop, where nothing is held.
    ctx.block()
        .emit_raw(format!("; ta.hold.region.end {index}"));
    restore_entry(ctx, index);
    let labels: Vec<String> = ctx.func.blocks()[ctx.ta_hold_regions[index].first_block..end]
        .iter()
        .map(|b| b.label.clone())
        .collect();
    ctx.ta_hold_regions[index].blocks = labels;
}

/// One live region: its entry block (from `marker` on), every block made
/// while it was open, and the holds it serves.
#[derive(Clone, Debug)]
pub(crate) struct Region {
    entry: String,
    /// `; ta.hold.region <n>`: the region starts after it in `entry`.
    marker: String,
    first_block: usize,
    blocks: Vec<String>,
    holds: Vec<TaHold>,
    /// Where the entry computation and the marker were emitted, while they
    /// may still move ([`sink_entry`]).
    compute: Option<(usize, std::ops::Range<usize>)>,
    /// Set once the entry computation moved ([`sink_entry`]): the place it
    /// left, and the labels of the blocks that now begin with one.
    sunk: Option<((usize, usize), Vec<String>)>,
}

impl Region {
    fn slots(&self) -> Vec<&str> {
        self.holds
            .iter()
            .flat_map(|h| [h.len_slot.as_str(), h.data_slot.as_str()])
            .collect()
    }
}

/// Whether `inst` names one of `slots`, other than to store to it.
fn reads_slot(inst: &crate::inst::LlInst, slots: &[&str]) -> bool {
    if matches!(inst, crate::inst::LlInst::Store { ptr, .. } if slots.contains(&ptr.as_str())) {
        return false;
    }
    let mut text = String::new();
    inst.render_into(&mut text);
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "%._$".contains(c)))
        .any(|word| slots.contains(&word))
}

/// `PERRY_TA_HOLD_SINK=0` computes every hold where its loop statement starts.
fn sink_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_TA_HOLD_SINK").ok().as_deref(),
        Some("0") | Some("off") | Some("false")
    )
}

/// The open region's loop runs from here on only: the caller lowered a copy
/// of it that reads no hold (an indexed-owner region, which admits its
/// receivers itself) and is about to lower the ordinary loop, in the current,
/// empty block, as that copy's miss path. Move the entry computation here, so
/// the copy does not pay for it. Nothing moves when the ordinary loop is not
/// the whole region (a loop around it holds the entry), or when anything
/// emitted since the entry reads a slot of a hold.
///
/// What moves reads the binding's home and the cell's header; the copy has
/// written neither (its entry tests only read), so the values are the same.
/// The region then starts at the marker's new place; every block made since
/// the first entry stays under the region proof. A further copy of the loop
/// computes the holds on its own miss path, and [`restore_entry`] checks the
/// whole region once it is lowered.
pub(crate) fn sink_entry(ctx: &mut FnCtx<'_>) {
    if !sink_enabled()
        || ctx.func.reg_counter().ta_hold_depth() != 1
        || !ctx.block().insts().is_empty()
    {
        return;
    }
    let to = ctx.current_block;
    let label = ctx.block_label(to);
    let Some(region) = ctx.ta_hold_regions.last_mut() else {
        return;
    };
    let Some((from, range)) = region.compute.take() else {
        // The loop is lowered more than once (`nopoll_clone`): this is the
        // miss path of a further copy, which the moved computation does not
        // dominate. It gets its own.
        #[cfg(test)]
        if SKIP_COPY_ENTRY.with(|c| c.get()) {
            return;
        }
        if let Some((_, computed)) = region.sunk.as_mut() {
            computed.push(label);
            for hold in region.holds.clone() {
                ctx.block().emit_raw("; ta.hold.entry");
                emit_compute(ctx.block(), &hold);
            }
        }
        return;
    };
    let first = region.first_block;
    let slots = region.slots();
    // A store to a slot (the refresh after an entry poll) is dead once the
    // computation runs after it.
    let blocks = ctx.func.blocks();
    let used = blocks[from].insts()[range.end..]
        .iter()
        .chain(blocks[first..].iter().flat_map(|b| b.insts()))
        .any(|inst| reads_slot(inst, &slots));
    if used || to < first || range.is_empty() {
        return;
    }
    region.entry = label.clone();
    region.sunk = Some(((from, range.start), vec![label]));
    let source = ctx.func.block_mut(from).expect("the entry block exists");
    let moved: Vec<_> = source.insts_mut().drain(range).collect();
    ctx.block().insts_mut().extend(moved);
}

/// [`sink_entry`] saw only the blocks emitted before it. Once the region is
/// whole: when a slot is read on a path from the entry that passes none of
/// the moved computations, the pair there is still the frame's 0, which a
/// site takes for "past the end" (R-TA-OOB-QUIET answers `undefined`). The
/// entry then computes the holds again, for every path.
fn restore_entry(ctx: &mut FnCtx<'_>, index: usize) {
    let region = &ctx.ta_hold_regions[index];
    let Some(((from, at), computed)) = &region.sunk else {
        return;
    };
    let (from, at) = (*from, *at);
    let slots = region.slots();
    let blocks = ctx.func.blocks();
    let by_label: std::collections::HashMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(b, block)| (block.label.as_str(), b))
        .collect();
    let mut seen = std::collections::HashSet::from([from]);
    let mut open = vec![(from, at)];
    let mut unset = false;
    while let Some((b, start)) = open.pop() {
        if blocks[b].insts()[start..]
            .iter()
            .any(|inst| reads_slot(inst, &slots))
        {
            unset = true;
            break;
        }
        for next in crate::stmt::block_successors(&blocks[b]) {
            let Some(&n) = by_label.get(next.as_str()) else {
                continue;
            };
            if !computed.contains(&next) && seen.insert(n) {
                open.push((n, 0));
            }
        }
    }
    if !unset {
        return;
    }
    let holds = region.holds.clone();
    let block = ctx.func.block_mut(from).expect("the entry block exists");
    block.emit_before(at, |block| {
        for hold in &holds {
            block.emit_raw("; ta.hold.entry");
            emit_compute(block, hold);
        }
    });
}

/// Run the region proof (`prove_region`) on every live region of the
/// function, once its lowering is finished (after the stack guard moved).
///
/// A refused region is a mistake in the compiler, not in the program: its
/// holds are given back (`give_back`) and the body compiles. Only a check
/// build (`PERRY_VERIFY_FACTS=1`), which looks for such mistakes, stops.
pub(crate) fn prove_regions(ctx: &mut FnCtx<'_>) -> anyhow::Result<()> {
    let regions = std::mem::take(&mut ctx.ta_hold_regions);
    if sabotaged_norefresh() {
        // The negative control drops every refresh on purpose.
        return Ok(());
    }
    for region in &regions {
        let proof = prove_region(ctx.func.blocks(), ctx.func.reg_counter(), region);
        let why = match proof {
            Err(why) => format!(
                "R-TA-HOLD region proof failed in {}: {why} (a call that does not pass \
                 LlBlock's call emitters inside a live typed-array hold region)",
                ctx.func.name
            ),
            Ok(()) if sabotaged_refuse() => "PERRY_TA_HOLD_SABOTAGE=refuse".to_string(),
            Ok(()) => continue,
        };
        if crate::verify_facts::enabled() && !sabotaged_refuse() {
            anyhow::bail!("{why}");
        }
        if diag() {
            eprintln!("[ta-hold] given back: {why}");
        }
        for block in ctx.func.blocks_mut() {
            give_back(block, region);
        }
    }
    Ok(())
}

/// Compute the holds of `region` from their bindings in front of every read
/// of their slots: what an access does without a hold. No call lies between
/// the two, so it does not matter which call is missing its refresh, or
/// where an `invoke` returns.
fn give_back(block: &mut crate::block::LlBlock, region: &Region) {
    for at in (0..block.insts().len()).rev() {
        for hold in &region.holds {
            let slots = [hold.len_slot.as_str(), hold.data_slot.as_str()];
            if reads_slot(&block.insts()[at], &slots) {
                block.emit_before(at, |b| {
                    b.emit_raw("; ta.hold.given_back");
                    emit_refresh(b, hold);
                });
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Test hook: put a raw collecting call line into the region right after
    /// its entry computation (the proof must refuse the function).
    pub(crate) static INJECT_RAW_CALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Test hook: a further copy of a loop does not compute the holds on its
    /// miss path (`restore_entry` must then compute them for every path).
    pub(crate) static SKIP_COPY_ENTRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// SOUNDNESS of a held pair, proved on the emitted IR (as the nopoll copy's
/// call-free proof is): in every block of the region, every call or invoke
/// (structured or a raw line, direct or indirect) that is not an `llvm.*`
/// intrinsic, not inline asm and not on the refresh filter's skip list
/// (`block::ta_hold_call_skips`) is followed, in the same block and before
/// the next such call, by a store to the length slot and to the base slot of
/// every hold the region serves: the refresh on its returning edge. An
/// `invoke` has its returning edge in another block and the region has no
/// handler (module docs), so any invoke fails the proof.
pub(crate) fn prove_region(
    blocks: &[crate::block::LlBlock],
    counter: &crate::block::RegCounter,
    region: &Region,
) -> Result<(), String> {
    let required: Vec<&str> = region
        .holds
        .iter()
        .flat_map(|h| [h.len_slot.as_str(), h.data_slot.as_str()])
        .collect();
    let by_label = |label: &str| blocks.iter().position(|b| b.label == label);
    let entry = by_label(&region.entry)
        .ok_or_else(|| format!("region entry block {} is gone", region.entry))?;
    let first = blocks[entry]
        .insts()
        .iter()
        .position(|i| matches!(i, crate::inst::LlInst::Raw(t) if t.trim() == region.marker))
        .ok_or_else(|| format!("region marker `{}` is gone", region.marker))?;
    // `; ta.hold.region.end <n>` closes the region in the block the loop
    // left the lowering in; what follows it there is after the loop.
    let end_marker = region.marker.replacen("region", "region.end", 1);
    let mut range = vec![(entry, first + 1)];
    for label in &region.blocks {
        // A block a later pass removed (an emptied poll arm) holds no call.
        if let Some(b) = by_label(label) {
            range.push((b, 0));
        }
    }
    for (b, from) in range {
        let block = &blocks[b];
        let to = block
            .insts()
            .iter()
            .skip(from)
            .position(|i| matches!(i, crate::inst::LlInst::Raw(t) if t.trim() == end_marker))
            .map_or(block.insts().len(), |at| from + at);
        // Slots still owed a store since the last call, and that call.
        let mut owed: Vec<&str> = Vec::new();
        let mut owing_call = String::new();
        for inst in &block.insts()[from..to] {
            match inst {
                crate::inst::LlInst::Store { ptr, .. } => {
                    owed.retain(|slot| slot != ptr);
                    continue;
                }
                // A call that does not return has no returning edge (the
                // stack guard's overflow arm, a throw helper).
                crate::inst::LlInst::Unreachable => {
                    owed.clear();
                    continue;
                }
                _ => {}
            }
            let mut text = String::new();
            inst.render_into(&mut text);
            for line in text.lines() {
                let t = line.trim_start();
                if t.starts_with(';') {
                    continue;
                }
                match call_in_line(t) {
                    LineCall::None => {}
                    LineCall::Invoke => {
                        return Err(format!("invoke in block {}: `{}`", block.label, t));
                    }
                    LineCall::Direct(callee)
                        if crate::block::ta_hold_call_skips(counter, callee) => {}
                    LineCall::Direct(_) | LineCall::Indirect => {
                        if !owed.is_empty() {
                            return Err(format!(
                                "block {}: `{owing_call}` is not followed by the refresh of {:?} before `{t}`",
                                block.label, owed
                            ));
                        }
                        owed = required.clone();
                        owing_call = t.to_string();
                    }
                }
            }
        }
        // A block cut by the end marker falls out of the loop there.
        if !owed.is_empty() && to == block.insts().len() {
            return Err(format!(
                "block {}: `{owing_call}` is not followed by the refresh of {:?}",
                block.label, owed
            ));
        }
    }
    Ok(())
}

enum LineCall<'a> {
    None,
    Invoke,
    Direct(&'a str),
    Indirect,
}

/// The call one rendered IR line makes. Inline asm and `llvm.*` intrinsics
/// make none. A callee that cannot be read as `@name(` is indirect.
fn call_in_line(t: &str) -> LineCall<'_> {
    let word_at = |pos: usize| pos == 0 || t.as_bytes()[pos - 1] == b' ';
    let invoke = t.match_indices("invoke ").any(|(p, _)| word_at(p));
    let call = t
        .match_indices("call ")
        .find(|(p, _)| word_at(*p))
        .map(|(p, _)| p);
    if !invoke && call.is_none() {
        return LineCall::None;
    }
    let rest = &t[call.unwrap_or(0)..];
    if rest.contains(" asm ") {
        return LineCall::None;
    }
    let callee = rest.match_indices('@').find_map(|(at, _)| {
        let name = &rest[at + 1..];
        let end = name.find(|c: char| c == '(' || c == ' ' || c == ',')?;
        (name.as_bytes()[end] == b'(').then(|| &name[..end])
    });
    if callee.is_some_and(|c| c.starts_with("llvm.")) {
        return LineCall::None;
    }
    if invoke {
        return LineCall::Invoke;
    }
    match callee {
        Some(c) => LineCall::Direct(c),
        None => LineCall::Indirect,
    }
}

/// The callee of the call one rendered IR line makes, when it may collect
/// (the filter of `LlBlock::keep_byte_owners_after_call`).
pub(super) fn collecting_call(counter: &crate::block::RegCounter, t: &str) -> Option<String> {
    match call_in_line(t) {
        LineCall::None => None,
        LineCall::Invoke | LineCall::Indirect => Some(t.chars().take(120).collect()),
        LineCall::Direct(callee) => {
            // A call marked as a leaf gets no safepoint (the module's own
            // helpers: the view refresh, the index normalization).
            let leaf =
                t.contains("\"gc-leaf-function\"") || crate::block::never_collects(counter, callee);
            (!leaf).then(|| callee.to_owned())
        }
    }
}

/// The live hold of `id` (kind `kind`), if its region is open and serves it.
pub(crate) fn live_slots(ctx: &FnCtx<'_>, id: u32, kind: u8) -> Option<(String, String)> {
    let (held_kind, hold) = ctx.ta_held.get(&id)?;
    if *held_kind != kind || ctx.func.reg_counter().ta_hold_depth() == 0 {
        return None;
    }
    ctx.func
        .reg_counter()
        .ta_holds()
        .iter()
        .any(|h| h.len_slot == hold.len_slot)
        .then(|| (hold.len_slot.clone(), hold.data_slot.clone()))
}

/// Compute one hold from its binding's current value (module docs: total),
/// branch-free: the region's entry and every refresh.
fn emit_compute(blk: &mut crate::block::LlBlock, hold: &TaHold) {
    if hold.view {
        return emit_compute_view(blk, hold);
    }
    let value = blk.load(DOUBLE, &hold.source);
    let bits = blk.bitcast_double_to_i64(&value);
    let receiver = emit_fused_receiver_test(blk, &bits);
    let empty_addr = blk.ptrtoint(&hold.empty, I64);
    let empty_biased = blk.sub(
        I64,
        &empty_addr,
        &(HANDLE_FLOOR as i64 - EMPTY_HANDLE_OFFSET).to_string(),
    );
    let first = blk.select(
        I1,
        &receiver.is_object_pointer,
        I64,
        &receiver.biased,
        &empty_biased,
    );
    let type_byte = load_type_byte(blk, &first);
    let own = brand_hit(blk, &type_byte, &hold.brands);
    let owner = blk.and(I1, &receiver.is_object_pointer, &own);
    let second = blk.select(I1, &owner, I64, &receiver.biased, &empty_biased);
    let len = load_len(blk, &second);
    // The store word lies inside the allocation only when length >= 1.
    let nonempty = blk.icmp_ne(I32, &len, "0");
    let third = blk.select(I1, &nonempty, I64, &second, &empty_biased);
    let data = super::typed_element::emit_data_base(blk, &third);
    blk.store(I32, &len, &hold.len_slot);
    blk.store(I64, &data, &hold.data_slot);
}

/// R-TA-VIEW-HOLD: the hold of a binding whose proven values are owners or
/// `subarray` views of the brands (R-TA-VIEW), total and branch-free like
/// `emit_compute`. Admitted: an owner of the brands (its length and
/// storage), or a view whose type byte is a brand with `BYTES_TYPE_VIEW` and
/// without `BYTES_LENGTH_TRACKING` (header bit 23), whose owner is plain
/// (`byte_cell::plain_owner`: attached, not resizable, not shared, not
/// arena) and non-empty: the view's length and its owner's storage plus the
/// view's byte offset (`BYTES_AUX`). Both are written once, at the view's
/// birth (perry-runtime buffer/store.rs `new_view`); only the owner's
/// storage can move, at a call, and every call in the live region is
/// followed by the refresh. Anything else: length 0 (every access takes the
/// one slow exit). Every load addresses a cell the previous select admitted
/// or the zeroed empty cell (a zero link and a zero owner word select the
/// empty cell again), so nothing dereferences a non-cell.
fn emit_compute_view(blk: &mut crate::block::LlBlock, hold: &TaHold) {
    let value = blk.load(DOUBLE, &hold.source);
    let (len, data) = view_pair(blk, &value, &hold.empty, &hold.brands);
    blk.store(I32, &len, &hold.len_slot);
    blk.store(I64, &data, &hold.data_slot);
}

/// The `(length, element base)` pair of `emit_compute_view` for the binding
/// value `value` (a double), with `empty` the zeroed cell a non-cell
/// addresses: the inline entry computation and the body of the shape's
/// out-of-line refresh helper (`publish_view_refresh`).
fn view_pair(
    blk: &mut crate::block::LlBlock,
    value: &str,
    empty: &str,
    brands: &[u8],
) -> (String, String) {
    use crate::runtime_abi::{BYTES_AUX, BYTES_LINK, BYTES_TYPE_VIEW, BYTES_VIEW_BAG_OWNER};
    let header = crate::target_layout::GC_HEADER_SIZE_BYTES as i64;
    let bits = blk.bitcast_double_to_i64(value);
    let receiver = emit_fused_receiver_test(blk, &bits);
    let empty_addr = blk.ptrtoint(empty, I64);
    let empty_raw = blk.add(I64, &empty_addr, &EMPTY_HANDLE_OFFSET.to_string());
    let empty_biased = blk.sub(I64, &empty_raw, &(HANDLE_FLOOR as i64).to_string());
    let first = blk.select(
        I1,
        &receiver.is_object_pointer,
        I64,
        &receiver.biased,
        &empty_biased,
    );
    let word_ptr = emit_field_ptr(blk, &first, -header);
    let word = blk.load(I64, &word_ptr);
    let type_byte = blk.trunc(I64, &word, I8);
    let own_hit = brand_hit(blk, &type_byte, brands);
    let role = blk.and(I64, &word, &(0xffu64 | (1 << 23)).to_string());
    let mut view_hit = "false".to_string();
    for brand in brands {
        let v = blk.icmp_eq(I64, &role, &((*brand | BYTES_TYPE_VIEW) as u64).to_string());
        view_hit = blk.or(I1, &view_hit, &v);
    }
    let own = blk.and(I1, &receiver.is_object_pointer, &own_hit);
    let is_view = blk.and(I1, &receiver.is_object_pointer, &view_hit);
    // The view's owner: its link, or the bag's fixed first slot.
    let vcell = blk.select(I1, &is_view, I64, &receiver.biased, &empty_biased);
    let link_ptr = emit_field_ptr(blk, &vcell, BYTES_LINK as i64);
    let link = blk.load(I64, &link_ptr);
    let has_link = blk.icmp_ne(I64, &link, "0");
    let link = blk.select(I1, &has_link, I64, &link, &empty_raw);
    let lword_addr = blk.sub(I64, &link, &header.to_string());
    let lword_ptr = blk.inttoptr(I64, &lword_addr);
    let lword = blk.load(I64, &lword_ptr);
    let ltype = blk.and(I64, &lword, "255");
    let bagged = crate::target_layout::emit_object_has_meta_word(blk, I64, &ltype);
    let bag_slot = blk.add(I64, &link, &BYTES_VIEW_BAG_OWNER.to_string());
    let link_addr = blk.ptrtoint(&link_ptr, I64);
    let owner_addr = blk.select(I1, &bagged, I64, &bag_slot, &link_addr);
    let owner_ptr = blk.inttoptr(I64, &owner_addr);
    let owner_bits = blk.load(I64, &owner_ptr);
    let owner_raw = blk.and(I64, &owner_bits, crate::nanbox::POINTER_MASK_I64);
    let has_owner = blk.icmp_ne(I64, &owner_raw, "0");
    let owner_raw = blk.select(I1, &has_owner, I64, &owner_raw, &empty_raw);
    let oword_addr = blk.sub(I64, &owner_raw, &header.to_string());
    let oword_ptr = blk.inttoptr(I64, &oword_addr);
    let oword = blk.load(I64, &oword_ptr);
    let plain = super::byte_cell::plain_owner(blk, &oword, super::byte_cell::Owners::Unshared);
    let owner_biased = blk.sub(I64, &owner_raw, &(HANDLE_FLOOR as i64).to_string());
    let olen = load_len(blk, &owner_biased);
    let ofull = blk.icmp_ne(I32, &olen, "0");
    let vlen = load_len(blk, &vcell);
    let vfull = blk.icmp_ne(I32, &vlen, "0");
    let view_ok = blk.and(I1, &is_view, &has_owner);
    let view_ok = blk.and(I1, &view_ok, &plain);
    let view_ok = blk.and(I1, &view_ok, &ofull);
    let view_ok = blk.and(I1, &view_ok, &vfull);
    // Owner arm: as `emit_compute`.
    let ocell = blk.select(I1, &own, I64, &receiver.biased, &empty_biased);
    let own_len = load_len(blk, &ocell);
    let own_full = blk.icmp_ne(I32, &own_len, "0");
    let own_ok = blk.and(I1, &own, &own_full);
    // One data-base computation over the selected storage cell.
    let store_cell = blk.select(I1, &view_ok, I64, &owner_biased, &empty_biased);
    let store_cell = blk.select(I1, &own_ok, I64, &receiver.biased, &store_cell);
    let base = super::typed_element::emit_data_base(blk, &store_cell);
    let aux_ptr = emit_field_ptr(blk, &vcell, BYTES_AUX as i64);
    let aux = blk.load(I32, &aux_ptr);
    let aux = blk.zext(I32, &aux, I64);
    let aux = blk.select(I1, &view_ok, I64, &aux, "0");
    let data = blk.add(I64, &base, &aux);
    let len = blk.select(I1, &view_ok, I32, &vlen, "0");
    let len = blk.select(I1, &own_ok, I32, &own_len, &len);
    (len, data)
}

fn load_type_byte(blk: &mut crate::block::LlBlock, biased: &str) -> String {
    let type_ptr = emit_field_ptr(
        blk,
        biased,
        -(crate::target_layout::GC_HEADER_SIZE_BYTES as i64),
    );
    blk.load(I8, &type_ptr)
}

fn brand_hit(blk: &mut crate::block::LlBlock, type_byte: &str, brands: &[u8]) -> String {
    let mut own = "false".to_string();
    for brand in brands {
        let hit = blk.icmp_eq(I8, type_byte, &(*brand as i8).to_string());
        own = blk.or(I1, &own, &hit);
    }
    own
}

fn load_len(blk: &mut crate::block::LlBlock, biased: &str) -> String {
    let len_ptr = emit_field_ptr(blk, biased, crate::runtime_abi::BYTES_LEN as i64);
    blk.load(I32, &len_ptr)
}

/// The refresh after a call (`LlBlock::refresh_ta_holds_after_call`): the
/// binding reloaded from its GC-updated home, both slots recomputed. Plain
/// loads and arithmetic only: nothing that collects. An owner hold
/// recomputes inline (a short sequence); a view hold calls its shape's
/// helper (`publish_view_refresh`: the same computation out of line, one
/// definition per brand set, a GC leaf that only reads) and stores the pair
/// it returns, so the stores the region proof asks for stay in the caller.
/// Most refreshes follow slow exits: the view computation inline at each
/// one made oxipng filterLine 68 -> 145 KB of text (VIEWSIZE1).
pub(crate) fn emit_refresh(blk: &mut crate::block::LlBlock, hold: &TaHold) {
    blk.emit_raw("; ta.hold.refresh");
    if !hold.view {
        return emit_compute(blk, hold);
    }
    let value = blk.load(DOUBLE, &hold.source);
    let pair = blk.next_reg();
    blk.emit_raw(format!(
        "{pair} = call preserve_mostcc <2 x i64> @{}(double {value}, ptr {}) nounwind willreturn memory(read) \"gc-leaf-function\"",
        view_refresh_name(&hold.brands),
        hold.empty
    ));
    let data = blk.next_reg();
    blk.emit_raw(format!("{data} = extractelement <2 x i64> {pair}, i32 0"));
    let wide = blk.next_reg();
    blk.emit_raw(format!("{wide} = extractelement <2 x i64> {pair}, i32 1"));
    let len = blk.trunc(I64, &wide, I32);
    blk.store(I32, &len, &hold.len_slot);
    blk.store(I64, &data, &hold.data_slot);
}

/// Name prefix of the view refresh helpers (`publish_view_refresh`): the
/// region proof's skip list (`block::ta_hold_call_skips`) admits it, since
/// the helper is a GC leaf that reads only and the caller stores its pair.
pub(crate) const VIEW_REFRESH_PREFIX: &str = "perry_ta_view_hold_";

fn view_refresh_name(brands: &[u8]) -> String {
    let mut name = VIEW_REFRESH_PREFIX.to_string();
    for (i, brand) in brands.iter().enumerate() {
        if i > 0 {
            name.push('_');
        }
        name.push_str(&format!("{brand:02x}"));
    }
    name
}

/// Publish the refresh helper of a view hold's shape (its brand set) once
/// per function context; the module keeps one definition per name
/// (`LlModule::add_outlined_helper`, `linkonce_odr` across modules).
/// `<2 x i64> (double value, ptr empty)`: element 0 the element base,
/// element 1 the length (zero-extended). No call in it: nothing collects.
fn publish_view_refresh(ctx: &mut FnCtx<'_>, brands: &[u8]) {
    let name = view_refresh_name(brands);
    if ctx.pending_helpers.iter().any(|f| f.name == name) {
        return;
    }
    let mut f = crate::function::LlFunction::new(
        &name,
        "<2 x i64>",
        vec![
            (DOUBLE, "%value".into()),
            (crate::types::PTR, "%empty".into()),
        ],
    );
    f.set_gc_effects(ctx.func.gc_effects());
    f.linkage = "linkonce_odr".into();
    f.no_inline = true;
    let b = f.create_block("entry");
    let (len, data) = view_pair(b, "%value", "%empty", brands);
    let wide = b.zext(I32, &len, I64);
    let first = b.next_reg();
    b.emit_raw(format!(
        "{first} = insertelement <2 x i64> <i64 0, i64 0>, i64 {data}, i32 0"
    ));
    let pair = b.next_reg();
    b.emit_raw(format!(
        "{pair} = insertelement <2 x i64> {first}, i64 {wide}, i32 1"
    ));
    b.ret("<2 x i64>", &pair);
    ctx.pending_helpers.push(f);
}
