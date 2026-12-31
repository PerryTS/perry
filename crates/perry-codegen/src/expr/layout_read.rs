//! Object model step 5, case 2c (OBJECT_MODEL_2026-10-13.md §3.7): the read
//! of a coloured key through a receiver nothing proves.
//!
//! A coloured key `k` (`layout_families`) has one program-wide slot, and
//! every layout record carries a mask of the coloured keys its receivers hold
//! as inline data at their colour slot (perry-runtime `object/layout_probe.rs`
//! derives it from the record's immutable key list). The site is:
//!
//! ```text
//! tag test -> layout word -> record (one address computation) -> mask bit
//!          -> one load at the colour slot -> hole compare
//! ```
//!
//! * Masking the layout word with LAYOUT_PROBE_INDEX_MASK and subtracting
//!   LAYOUT_TAG produces its row in the agent's dense record Region. The mask
//!   clears shadow and prototype kind, retaining tag/band for one admission
//!   against the logical issued-row bound in the existing directory.
//!   A live ordinary receiver word is the publication authority.
//! * The mask bit says the layout holds `k` at its colour slot as data; the
//!   slot's value is the property's value unless it is the hole marker.
//! * Everything else (a non-object, another layout, the bit clear, a hole)
//!   takes the site's ordinary path: the unknown-receiver probe, then the
//!   complete slow operation.
//!
//! No state is learned or validated: the word, the record and the mask are
//! the object's own data and immutable layout facts.

use crate::expr::put_value_store_ic::IcStore;
use crate::nanbox::TAG_HOLE_I64;
use crate::types::{DOUBLE, I8, I16, I32, I64, PTR};
use perry_hir::Expr;

use super::FnCtx;

/// The receiver of a run of case2c accesses. `this` names the
/// receiver of the frame being lowered (an inline constructor body is a frame
/// of its own); a local names the value it holds until it is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RunReceiver {
    This(usize),
    Local(perry_hir::types::LocalId),
}

/// The run receiver `object` names, if any.
pub(crate) fn run_receiver(ctx: &FnCtx<'_>, object: &Expr) -> Option<RunReceiver> {
    match object {
        Expr::This => Some(RunReceiver::This(ctx.inline_ctor_return.len())),
        Expr::LocalGet(id) => Some(RunReceiver::Local(*id)),
        _ => None,
    }
}

/// A receiver run in flight (`FnCtx::recv_run`). The run's first
/// access (its head) is the ordinary 2c site; at its merge `ok` is true
/// exactly when that access took the hit path, and `rec` is then the
/// receiver's layout record. Every later access of the same receiver, with no
/// call and no other store in between (`call_epoch`, `RunTransparency`),
/// tests its key's bit in `rec` and the slot's hole, and nothing else: the
/// receiver's layout cannot have changed, since only a call or a store can
/// change it. Any miss takes the ordinary site and clears `ok` for the rest
/// of the run. Nothing outlives the lowering of the run: no state is kept at
/// run time beyond these SSA values.
#[derive(Clone, Debug)]
pub(crate) struct RecvRun {
    receiver: RunReceiver,
    ok: String,
    rec: String,
    // No biased payload: a follower derives its own from the bits it was
    // handed ([`follower_biased`]). The run's `ok` holds only on its hit
    // paths, but a value carried from the head would be live on its miss
    // paths too, across the ordinary site's calls that can move the object.
    /// The mask word the run's proofs test ([`MaskTest`]).
    test: MaskTest,
    epoch: u64,
    block: usize,
    /// A store of the run proved the object carries no metadata record.
    meta_ok: bool,
    /// A cold arm's re-proof the run waits on ([`ColdSpan`]), emitted when an
    /// access first follows.
    pending: Option<Box<Pending>>,
}

/// The mask word a run's proofs test (the record offset of the colour or
/// store mask word) and every proof feeding the run's `ok`: the head's test
/// and each emitted cold-arm re-proof. Each proof is `and word, C` + `icmp
/// eq C`; a follower whose bit lies in this word ORs it into `C` of every
/// proof and tests no bit of its own, so `ok` implies every follower's bit.
/// A proof made stricter only sends more accesses to their ordinary sites.
#[derive(Clone, Debug)]
pub(crate) struct MaskTest {
    word_offset: usize,
    proofs: Vec<ProofRef>,
}

/// One proof's `and` and `icmp` (see [`MaskTest`]), in block `block`.
#[derive(Clone, Debug)]
struct ProofRef {
    block: usize,
    and: String,
    icmp: String,
}

/// The offset of the mask word holding `bit` in a record mask at
/// `mask_offset`.
fn mask_word_offset(mask_offset: usize, bit: u32) -> usize {
    mask_offset + 8 * (bit / 64) as usize
}

/// Emit a proof (`and word, C` + `icmp eq C`, `C` = `mask`) of the record
/// `rec`'s mask word at `word_offset`, in the current block.
fn emit_proof(ctx: &mut FnCtx<'_>, rec: &str, word_offset: usize, mask: u64) -> (String, ProofRef) {
    let blk = ctx.block();
    let at = blk.gep(I8, rec, &[(I64, &word_offset.to_string())]);
    let word = blk.load(I64, &at);
    let c = (mask as i64).to_string();
    let and = blk.and(I64, &word, &c);
    let icmp = blk.icmp_eq(I64, &and, &c);
    (
        icmp.clone(),
        ProofRef {
            block: ctx.current_block,
            and,
            icmp,
        },
    )
}

/// Add the bit of a follower at `word_offset` to every proof of `test`.
/// Returns false (nothing changed) when the follower's bit lies in another
/// word or the run has no proof to strengthen: it tests its own bit.
fn fold_follower_bit(ctx: &mut FnCtx<'_>, test: &MaskTest, word_offset: usize, bit: u32) -> bool {
    if test.word_offset != word_offset || test.proofs.is_empty() {
        return false;
    }
    let add = 1u64 << (bit % 64);
    for p in &test.proofs {
        let blk = ctx.func.block_mut(p.block).expect("run proof block");
        let c = blk
            .operand_b(&p.and)
            .and_then(|c| c.parse::<i64>().ok())
            .expect("run proof `and` with a constant mask") as u64;
        let c = ((c | add) as i64).to_string();
        let ok = blk.set_operand_b(&p.and, &c) && blk.set_operand_b(&p.icmp, &c);
        debug_assert!(ok);
    }
    true
}

/// What lowering an expression does to the receiver run in flight
/// (`dispatch::lower_expr`, on both sides of the expression).
pub(crate) enum RunTransparency {
    /// Runs no user code and writes no object except through a call (which
    /// ends the run at its emission) or a 2c access of its own.
    Transparent,
    /// A by-name store: the run goes on only when the store was a 2c member
    /// (`FnCtx::recv_run_store_member`).
    Store,
    /// Writes a local: ends the run on that local.
    LocalWrite(perry_hir::types::LocalId),
    /// Anything else ends the run, before and after it.
    Opaque,
}

pub(crate) fn run_transparency(e: &Expr) -> RunTransparency {
    match e {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_)
        | Expr::LocalGet(_)
        | Expr::This
        | Expr::Binary { .. }
        | Expr::Compare { .. }
        | Expr::Unary { .. }
        | Expr::PropertyGet { .. }
        | Expr::Sequence(_) => RunTransparency::Transparent,
        Expr::PropertySet { .. } | Expr::PutValueSet { .. } => RunTransparency::Store,
        Expr::LocalSet(id, _) | Expr::Update { id, .. } => RunTransparency::LocalWrite(*id),
        _ => RunTransparency::Opaque,
    }
}

/// End the receiver run in flight.
pub(crate) fn end_run(ctx: &mut FnCtx<'_>) {
    ctx.recv_run = None;
}

/// [`run_transparency`] before lowering `e`.
pub(crate) fn run_enter(ctx: &mut FnCtx<'_>, t: &RunTransparency) {
    match t {
        RunTransparency::Opaque => end_run(ctx),
        RunTransparency::Store => ctx.recv_run_store_member = false,
        _ => {}
    }
}

/// [`run_transparency`] after lowering `e`.
pub(crate) fn run_exit(ctx: &mut FnCtx<'_>, t: &RunTransparency) {
    match t {
        RunTransparency::Opaque => end_run(ctx),
        RunTransparency::Store => {
            if !std::mem::take(&mut ctx.recv_run_store_member) {
                end_run(ctx);
            }
        }
        RunTransparency::LocalWrite(id) => {
            if ctx
                .recv_run
                .as_ref()
                .is_some_and(|r| r.receiver == RunReceiver::Local(*id))
            {
                end_run(ctx);
            }
        }
        RunTransparency::Transparent => {}
    }
}

/// The run of `receiver` that an access at the current block follows, if
/// any: its pending re-proofs are emitted now.
fn live_run(ctx: &mut FnCtx<'_>, receiver: RunReceiver) -> Option<RecvRun> {
    let mut run = run_continues(ctx, receiver)?;
    if let Some(p) = run.pending.take() {
        let word_offset = run.test.word_offset;
        let mut proofs = Vec::new();
        emit_pending(ctx, *p, word_offset, &mut proofs);
        run.test.proofs.extend(proofs);
        if let Some(r) = ctx.recv_run.as_mut() {
            r.pending = None;
            r.test = run.test.clone();
        }
    }
    Some(run)
}

/// The run of `receiver` that continues at the current block, if any.
fn run_continues(ctx: &mut FnCtx<'_>, receiver: RunReceiver) -> Option<RecvRun> {
    let run = ctx.recv_run.clone()?;
    if run.receiver != receiver || run.epoch != ctx.block().call_epoch() {
        return None;
    }
    if run.block != ctx.current_block && !ctx.proof_dominates_here(&run.ok) {
        return None;
    }
    Some(run)
}

/// The run an access leaves behind, completed at its merge ([`finish_run`]).
struct RunOut {
    receiver: RunReceiver,
    rec: String,
    test: MaskTest,
    head: bool,
    meta_ok: bool,
}

/// At an access's merge (the current block), whose hit ended in `hit_label`
/// and whose ordinary site ended in `site_label`: the run that follows.
fn finish_run(ctx: &mut FnCtx<'_>, out: RunOut, hit_label: &str, site_label: &str) {
    let blk = ctx.block();
    let ok = blk.phi(
        crate::types::I1,
        &[("true", hit_label), ("false", site_label)],
    );
    let rec = if out.head {
        blk.phi(PTR, &[(out.rec.as_str(), hit_label), ("null", site_label)])
    } else {
        out.rec
    };
    let epoch = ctx.block().call_epoch();
    ctx.recv_run = Some(RecvRun {
        receiver: out.receiver,
        ok,
        rec,
        test: out.test,
        meta_ok: out.meta_ok,
        epoch,
        block: ctx.current_block,
        pending: None,
    });
}

/// A follower's biased payload, from the receiver bits its own read of the
/// receiver produced (the current block). The run's `ok` says no call that
/// may collect ran between the head and here on the hit path; on the miss
/// path the ordinary site's calls ran, and only a value derived after them
/// addresses the object where it is now. One `sub`, on the bits the
/// follower's own miss path tests anyway.
fn follower_biased(ctx: &mut FnCtx<'_>, receiver_bits: &str) -> String {
    ctx.block().sub(
        I64,
        receiver_bits,
        crate::expr::receiver_range::RECEIVER_BIAS_LITERAL,
    )
}

/// A receiver run in flight across a construct whose calls sit only on its
/// cold arm: a guarded add's dynamic arm. The hot arm emits no call, so the
/// run's proof holds at its end. The cold arm's calls may run user code that
/// changes the receiver's layout, so the run goes on past the merge only
/// when the cold arm re-runs the head's record test after them. That
/// re-proof is lazy ([`Pending`]): the cold arm hands off through two empty
/// blocks, and the merge's `ok` takes `false` from the cold arm, until an
/// access of the run follows ([`live_run`]). A run nothing follows costs
/// nothing, not even the receiver's liveness across the cold call.
pub(crate) struct ColdSpan {
    run: RecvRun,
    hot_clean: bool,
}

/// The run that is live at the construct's branch (the current block). Its
/// own pending re-proof stays pending.
pub(crate) fn cold_span(ctx: &mut FnCtx<'_>) -> Option<ColdSpan> {
    let receiver = ctx.recv_run.as_ref()?.receiver;
    run_continues(ctx, receiver).map(|run| ColdSpan {
        run,
        hot_clean: false,
    })
}

/// At the end of the construct's hot arm: the run goes on only when the arm
/// emitted no call.
pub(crate) fn cold_hot_end(ctx: &mut FnCtx<'_>, span: &mut ColdSpan) {
    span.hot_clean = ctx.block().call_epoch() == span.run.epoch;
}

/// The cold arm's hand-off blocks (`l2c.reprove`, `l2c.reprove.fin`).
pub(crate) struct Reproof {
    obj_box: String,
    read: StashedRead,
    reprove: usize,
    fin: usize,
}

/// At the end of the construct's cold arm, after its calls: the two empty
/// blocks the re-proof fills when an access follows, and the receiver's read
/// (a local no write has touched, since a write ends the run, or the frame's
/// `this`). The read is lowered here, where it belongs, but its instructions
/// are kept off the block ([`StashedRead`]) until the re-proof is emitted:
/// an unused run leaves no read of the receiver after the cold call, so the
/// receiver is not kept live across it. A read whose lowering branches stays
/// in place (its blocks are already wired). Leaves the current block at
/// `l2c.reprove.fin`, from which the caller branches to the merge.
pub(crate) fn cold_reprove(
    ctx: &mut FnCtx<'_>,
    span: &ColdSpan,
) -> anyhow::Result<Option<Reproof>> {
    if !span.hot_clean {
        return Ok(None);
    }
    let object = match span.run.receiver {
        RunReceiver::This(_) => Expr::This,
        RunReceiver::Local(id) => Expr::LocalGet(id),
    };
    let mut reprove = ctx.new_block("l2c.reprove");
    let reprove_label = ctx.block_label(reprove);
    ctx.block().br(&reprove_label);
    ctx.current_block = reprove;
    let obj_box = crate::expr::lower_expr(ctx, &object)?;
    let read = if ctx.current_block == reprove && !ctx.block().is_terminated() {
        StashedRead(std::mem::take(ctx.block().insts_mut()))
    } else {
        reprove = ctx.new_block("l2c.reprove");
        let reprove_label = ctx.block_label(reprove);
        ctx.block().br(&reprove_label);
        ctx.current_block = reprove;
        StashedRead(Vec::new())
    };
    let fin = ctx.new_block("l2c.reprove.fin");
    let fin_label = ctx.block_label(fin);
    ctx.block().br(&fin_label);
    ctx.current_block = fin;
    Ok(Some(Reproof {
        obj_box,
        read,
        reprove,
        fin,
    }))
}

/// The receiver read of a lazy re-proof, lowered at the cold arm's end and
/// placed at the head of `l2c.reprove` when the re-proof is emitted.
#[derive(Clone)]
pub(crate) struct StashedRead(Vec<crate::inst::LlInst>);

impl std::fmt::Debug for StashedRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StashedRead({} insts)", self.0.len())
    }
}

/// At the construct's merge (the current block), whose hot arm ended in
/// `hot_label`: the run that follows, if the cold arm hands off a re-proof.
pub(crate) fn cold_merge(
    ctx: &mut FnCtx<'_>,
    span: ColdSpan,
    hot_label: &str,
    reproof: Option<Reproof>,
) {
    let Some(rp) = reproof else {
        return;
    };
    let fin_label = ctx.block_label(rp.fin);
    let blk = ctx.block();
    let ok = blk.phi(
        crate::types::I1,
        &[
            (span.run.ok.as_str(), hot_label),
            ("false", fin_label.as_str()),
        ],
    );
    let rec = blk.phi(
        PTR,
        &[
            (span.run.rec.as_str(), hot_label),
            ("null", fin_label.as_str()),
        ],
    );
    let epoch = ctx.block().call_epoch();
    ctx.recv_run = Some(RecvRun {
        receiver: span.run.receiver,
        ok: ok.clone(),
        rec: rec.clone(),
        test: span.run.test,
        // The cold arm may have given the object a metadata record.
        meta_ok: false,
        epoch,
        block: ctx.current_block,
        pending: Some(Box::new(Pending {
            obj_box: rp.obj_box,
            read: rp.read,
            reprove: rp.reprove,
            fin: rp.fin,
            merge: ctx.current_block,
            ok,
            rec,
            prev: span.run.pending,
        })),
    });
}

/// A cold arm's re-proof not yet emitted ([`ColdSpan`]): its receiver read,
/// its empty blocks, the merge whose `ok`/`rec` phis take `false`/`null`
/// from `fin` until it is, and the pending re-proof of the run the
/// construct's hot arm carried (its merge phis feed this one's hot edge).
#[derive(Clone, Debug)]
pub(crate) struct Pending {
    obj_box: String,
    read: StashedRead,
    reprove: usize,
    fin: usize,
    merge: usize,
    ok: String,
    rec: String,
    prev: Option<Box<Pending>>,
}

/// Emit `p`'s re-proof (and the ones it carries): the receiver's read and record,
/// tested exactly as the run's head tests it (an object, a layout word
/// naming a record), in `l2c.reprove`; its `ok`/`rec` phis in
/// `l2c.reprove.fin`; and the merge's phis take them from `fin`.
fn emit_pending(ctx: &mut FnCtx<'_>, p: Pending, word_offset: usize, proofs: &mut Vec<ProofRef>) {
    if let Some(prev) = p.prev {
        emit_pending(ctx, *prev, word_offset, proofs);
    }
    let saved = ctx.current_block;
    let fin_label = ctx.block_label(p.fin);
    ctx.current_block = p.reprove;
    let reopened = ctx.block().reopen_br();
    debug_assert_eq!(reopened.as_deref(), Some(fin_label.as_str()));
    ctx.block().insts_mut().extend(p.read.0);
    let bits = ctx.block().bitcast_double_to_i64(&p.obj_box);
    let word_idx = ctx.new_block("l2c.reprove.word");
    let none_idx = ctx.new_block("l2c.reprove.none");
    let word_label = ctx.block_label(word_idx);
    let none_label = ctx.block_label(none_idx);
    let recv = crate::expr::receiver_range::emit_fused_receiver_test(ctx.block(), &bits);
    ctx.block()
        .cond_br(&recv.is_object_pointer, &word_label, &none_label);
    ctx.current_block = word_idx;
    let rec = emit_record(ctx, &recv.biased, &none_label);
    // The run's followers fold their bits into this proof (`MaskTest`).
    let (holds, proof) = emit_proof(ctx, &rec, word_offset, 0);
    proofs.push(proof);
    let rec_label = ctx.block_label(ctx.current_block);
    ctx.block().br(&fin_label);
    ctx.current_block = none_idx;
    ctx.block().br(&fin_label);
    ctx.current_block = p.fin;
    let merge_label = ctx
        .block()
        .reopen_br()
        .expect("l2c.reprove.fin ends in its br to the merge");
    let blk = ctx.block();
    let ok = blk.phi(
        crate::types::I1,
        &[
            (holds.as_str(), rec_label.as_str()),
            ("false", none_label.as_str()),
        ],
    );
    let rec = blk.phi(
        PTR,
        &[
            (rec.as_str(), rec_label.as_str()),
            ("null", none_label.as_str()),
        ],
    );
    blk.br(&merge_label);
    let merge = ctx.func.block_mut(p.merge).expect("re-proof merge block");
    let set_ok = merge.set_phi_incoming(&p.ok, &fin_label, &ok);
    let set_rec = merge.set_phi_incoming(&p.rec, &fin_label, &rec);
    debug_assert!(set_ok && set_rec);
    ctx.current_block = saved;
}

/// The test of `bit` in the record `rec`'s mask at `mask_offset`.
fn emit_record_bit(
    blk: &mut crate::block::LlBlock,
    rec: &str,
    bit: u32,
    mask_offset: usize,
) -> String {
    let mask_at = blk.gep(
        I8,
        rec,
        &[(I64, &(mask_offset + 8 * (bit / 64) as usize).to_string())],
    );
    let mask_word = blk.load(I64, &mask_at);
    let bit_value = blk.and(I64, &mask_word, &((1u64 << (bit % 64)) as i64).to_string());
    blk.icmp_ne(I64, &bit_value, "0")
}

/// An emitted 2c arm: its hit value and the block it was produced in. The
/// current block, on return from [`begin`], is the miss path.
pub(crate) struct LayoutRead {
    hit_value: String,
    hit_label: String,
    merge_idx: usize,
    run: Option<RunOut>,
}

impl LayoutRead {
    /// An arm whose hit is `hit_value`, produced in `hit_label`, which
    /// branches to `merge_idx` (the native-host global binding probe,
    /// `property_get/host_binding_read.rs`).
    pub(crate) fn hit(hit_value: String, hit_label: String, merge_idx: usize) -> Self {
        LayoutRead {
            hit_value,
            hit_label,
            merge_idx,
            run: None,
        }
    }
}

/// The (mask bit, slot) when `property` is read through the 2c arm.
pub(crate) fn admitted(ctx: &FnCtx<'_>, property: &str) -> Option<(u32, u32)> {
    if property == "length" || property == "size" || property.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if crate::target_layout::target_is_ilp32(ctx.target_triple)
        || ctx.target_triple.contains("wasm")
    {
        return None;
    }
    // A body that never runs takes the complete read.
    if crate::verify_facts::in_cold_body() {
        return None;
    }
    ctx.program_layouts.colored(property)
}

/// The layout record of the receiver whose biased payload is `biased`, in the
/// current block, branching to `miss_label` when its layout word names no
/// record. Leaves the current block at the record's block.
fn emit_record(ctx: &mut FnCtx<'_>, biased: &str, miss_label: &str) -> String {
    let blk = ctx.block();
    let word_ptr = crate::expr::receiver_range::emit_field_ptr(blk, biased, 4);
    let word = blk.load(I32, &word_ptr);
    let id = blk.and(
        I32,
        &word,
        &(crate::runtime_abi::LAYOUT_PROBE_INDEX_MASK as i32).to_string(),
    );
    let rel = blk.sub(
        I32,
        &id,
        &(crate::runtime_abi::LAYOUT_TAG as i32).to_string(),
    );
    let rel64 = blk.zext(I32, &rel, I64);
    let dir = crate::expr::agent_ptr::emit_agent_ptr_or(
        ctx,
        crate::runtime_abi::AGENT_PTR_SHAPE_DIR,
        "@PERRY_EMPTY_SHAPE_DIR",
    );
    let blk = ctx.block();
    let base_ptr = blk.gep(
        I8,
        &dir,
        &[(I64, &crate::runtime_abi::SHAPE_DIR_FLAT_BASE.to_string())],
    );
    let base = blk.load(PTR, &base_ptr);
    let ids_ptr = blk.gep(
        I8,
        &dir,
        &[(
            I64,
            &(crate::runtime_abi::SHAPE_DIR_FLAT_BASE + 8).to_string(),
        )],
    );
    let ids = blk.load(I64, &ids_ptr);
    let inside = blk.icmp_ult(I64, &rel64, &ids);
    let rec_idx = ctx.new_block("l2c.record");
    let rec_label = ctx.block_label(rec_idx);
    ctx.block().cond_br(&inside, &rec_label, miss_label);
    ctx.current_block = rec_idx;
    let blk = ctx.block();
    let offset = blk.mul(
        I64,
        &rel64,
        &crate::runtime_abi::SHAPE_RECORD_SIZE.to_string(),
    );
    blk.gep(I8, &base, &[(I64, &offset)])
}

/// The object whose layout holds the named own keys of the receiver whose
/// biased payload is `biased`, as a biased payload: a function's own store
/// (its bag, `ClosureHeader::props`), else the receiver itself. A function
/// answers a key its bag holds from the bag, before its intrinsic keys and
/// its chain (the probe's `bag_first_get`), so the bag's colour bit and slot
/// are the function's own data property. A forwarded cell (the kind word's
/// flag) is no function here and reads its own record, which names no row; a
/// function without a bag misses. Leaves the current block at the join.
fn emit_own_store(ctx: &mut FnCtx<'_>, biased: &str, miss_label: &str) -> String {
    use crate::expr::receiver_range::emit_field_ptr;
    let fn_idx = ctx.new_block("l2c.fn");
    let bag_idx = ctx.new_block("l2c.bag");
    let join_idx = ctx.new_block("l2c.store");
    let fn_label = ctx.block_label(fn_idx);
    let bag_label = ctx.block_label(bag_idx);
    let join_label = ctx.block_label(join_idx);
    let kind_mask = (0xFFu16 | (u16::from(crate::runtime_abi::GC_FLAG_FORWARDED) << 8)).to_string();
    let blk = ctx.block();
    let kind_ptr = emit_field_ptr(blk, biased, -(crate::runtime_abi::GC_HEADER_SIZE as i64));
    let kind = blk.load(I16, &kind_ptr);
    let kind = blk.and(I16, &kind, &kind_mask);
    let is_fn = blk.icmp_eq(I16, &kind, &crate::runtime_abi::GC_TYPE_CLOSURE.to_string());
    let own_label = ctx.block_label(ctx.current_block);
    ctx.block().cond_br(&is_fn, &fn_label, &join_label);

    ctx.current_block = fn_idx;
    let props = crate::target_layout::closure_props_offset_bytes(ctx.target_triple) as i64;
    let blk = ctx.block();
    let props_ptr = emit_field_ptr(blk, biased, props);
    let bag = blk.load(I64, &props_ptr);
    let has_bag = blk.icmp_ne(I64, &bag, "0");
    blk.cond_br(&has_bag, &bag_label, miss_label);

    ctx.current_block = bag_idx;
    let blk = ctx.block();
    let bag_biased = blk.sub(
        I64,
        &bag,
        &crate::runtime_abi::RECEIVER_HANDLE_FLOOR.to_string(),
    );
    blk.br(&join_label);

    ctx.current_block = join_idx;
    ctx.block().phi(
        I64,
        &[
            (biased, own_label.as_str()),
            (bag_biased.as_str(), bag_label.as_str()),
        ],
    )
}

/// Emit the 2c arm for `receiver_bits.property` if the key is coloured.
/// On `Some`, the caller lowers its ordinary site in the current block (the
/// miss path) and passes its value to [`finish`]. A read of `receiver`'s run
/// in flight ([`RecvRun`]) is the run's follower: its bit and its hole.
pub(crate) fn begin(
    ctx: &mut FnCtx<'_>,
    receiver_bits: &str,
    property: &str,
    receiver: Option<RunReceiver>,
) -> Option<LayoutRead> {
    begin_slot(ctx, receiver_bits, property, receiver, true)
}

/// [`begin`] for a method site, whose value goes straight to the closure
/// test (`method_site::emit_function_value_call`): the slot's word is the
/// arm's value as it is. A hole (the key deleted at its slot) needs no
/// compare of its own there: `TAG_HOLE` is no heap pointer, so the closure
/// test's band compare sends it to the site's complete call, which reads the
/// key again from the receiver's prototypes ([`hole_fails_closure_band`]).
pub(crate) fn begin_method_value(
    ctx: &mut FnCtx<'_>,
    receiver_bits: &str,
    property: &str,
) -> Option<LayoutRead> {
    begin_slot(ctx, receiver_bits, property, None, false)
}

/// `TAG_HOLE` lies outside the heap-pointer band every function-value test
/// starts with (`bits - RECEIVER_BIAS <u RECEIVER_SPAN`).
pub(crate) const fn hole_fails_closure_band() -> bool {
    use crate::expr::receiver_range::{RECEIVER_BIAS, RECEIVER_SPAN};
    crate::nanbox::TAG_HOLE.wrapping_sub(RECEIVER_BIAS) >= RECEIVER_SPAN
}
const _: () = assert!(hole_fails_closure_band());

fn begin_slot(
    ctx: &mut FnCtx<'_>,
    receiver_bits: &str,
    property: &str,
    receiver: Option<RunReceiver>,
    hole_is_miss: bool,
) -> Option<LayoutRead> {
    let (bit, slot) = admitted(ctx, property)?;
    // A key the builtin constructors' bags declare (`prototype`) is read on a
    // function through its bag; the bag is no run receiver.
    let bag_key = perry_abi::realm_constructor_member_slot(property) == Some(slot);
    let receiver = receiver.filter(|_| !bag_key);
    let header =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, ctx.program_layouts.form());
    let follow = receiver.and_then(|r| live_run(ctx, r));
    let load_idx = ctx.new_block("l2c.load");
    let hit_idx = ctx.new_block("l2c.hit");
    let miss_idx = ctx.new_cold_block("l2c.miss");
    let merge_idx = ctx.new_block("l2c.merge");
    let load_label = ctx.block_label(load_idx);
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);

    let (biased, run) = match follow {
        Some(run) => {
            crate::expr::note_site("case2c-run-follow");
            let biased = follower_biased(ctx, receiver_bits);
            let mask = crate::runtime_abi::SHAPE_RECORD_COLOUR_MASK;
            if fold_follower_bit(ctx, &run.test, mask_word_offset(mask, bit), bit) {
                ctx.block().cond_br(&run.ok, &load_label, &miss_label);
            } else {
                let check_idx = ctx.new_block("l2c.follow");
                let check_label = ctx.block_label(check_idx);
                ctx.block().cond_br(&run.ok, &check_label, &miss_label);
                ctx.current_block = check_idx;
                let holds = emit_record_bit(ctx.block(), &run.rec, bit, mask);
                ctx.block().cond_br(&holds, &load_label, &miss_label);
            }
            let out = RunOut {
                receiver: run.receiver,
                rec: run.rec,
                test: run.test,
                head: false,
                meta_ok: run.meta_ok,
            };
            (biased, Some(out))
        }
        None => {
            crate::expr::note_site("case2c");
            let word_idx = ctx.new_block("l2c.word");
            let word_label = ctx.block_label(word_idx);
            let recv =
                crate::expr::receiver_range::emit_fused_receiver_test(ctx.block(), receiver_bits);
            ctx.block()
                .cond_br(&recv.is_object_pointer, &word_label, &miss_label);
            ctx.current_block = word_idx;
            let word_offset = mask_word_offset(crate::runtime_abi::SHAPE_RECORD_COLOUR_MASK, bit);
            let biased = if bag_key {
                emit_own_store(ctx, &recv.biased, &miss_label)
            } else {
                recv.biased
            };
            let rec = emit_record(ctx, &biased, &miss_label);
            let (holds, proof) = emit_proof(ctx, &rec, word_offset, 1u64 << (bit % 64));
            ctx.block().cond_br(&holds, &load_label, &miss_label);
            let out = receiver.map(|receiver| RunOut {
                receiver,
                rec,
                test: MaskTest {
                    word_offset,
                    proofs: vec![proof],
                },
                head: true,
                meta_ok: false,
            });
            (biased, out)
        }
    };

    ctx.current_block = load_idx;
    let blk = ctx.block();
    let value_ptr = crate::expr::receiver_range::emit_field_ptr(
        blk,
        &biased,
        (header + 8 * slot as u64) as i64,
    );
    let value = blk.load(I64, &value_ptr);
    if hole_is_miss {
        let hole = blk.icmp_eq(I64, &value, TAG_HOLE_I64);
        blk.cond_br(&hole, &miss_label, &hit_label);
    } else {
        blk.br(&hit_label);
    }

    ctx.current_block = hit_idx;
    let merge_label = ctx.block_label(merge_idx);
    let blk = ctx.block();
    let hit_value = blk.bitcast_i64_to_double(&value);
    blk.br(&merge_label);
    let hit_label_now = ctx.block_label(ctx.current_block);

    ctx.current_block = miss_idx;
    Some(LayoutRead {
        hit_value,
        hit_label: hit_label_now,
        merge_idx,
        run,
    })
}

/// The global binding read (DYNP2 step 5 rule 1): a static read of the
/// declared data global `property` (`perry_abi::realm_data_global`) whose
/// colour slot is its declared position. The realm global is born on its
/// static layout, every declared key at its declared position, and the agent
/// names it in a pointer slot once the slots the read can reach are bound
/// (`AGENT_PTR_GLOBAL_CORE` after phase A for a core name,
/// `AGENT_PTR_GLOBAL_WHOLE` once the realm is complete for a phase-B name):
///
/// ```text
/// agent slot (null -> miss) -> layout word -> record -> colour bit
///            -> one load at the declared slot -> hole compare
/// ```
///
/// The 2c arm with the receiver from the agent slot instead of the global
/// entry's call: the record's bit says the key is inline data at its slot
/// (an accessor redefinition mints a record without the bit, a delete leaves
/// the hole or a layout without the key), and a store writes the slot, so
/// the load is the binding's value. Everything else is the read's ordinary
/// path (the entry call and its site), which the caller lowers in the miss
/// block. Only on the inline agent-pointer forms: a target that calls an
/// accessor for the block keeps today's read.
pub(crate) fn begin_global(ctx: &mut FnCtx<'_>, property: &str) -> Option<LayoutRead> {
    // Under a native host the entered realm's global is the host's; the agent's
    // realm-global slots name Perry's own realm, so a load from them would hand
    // the program Perry's console / intrinsic. The read is the entry call and
    // its site on the host global.
    if cfg!(feature = "native-frontend-host") {
        return None;
    }
    let position = perry_abi::realm_data_global(property)?;
    let (bit, slot) = admitted(ctx, property)?;
    if slot != position
        || crate::expr::agent_ptr::agent_ptr_access(ctx)
            == crate::expr::agent_ptr::AgentPtrAccess::Call
    {
        return None;
    }
    let agent_slot = if perry_abi::realm_core_global(property) {
        crate::runtime_abi::AGENT_PTR_GLOBAL_CORE
    } else {
        crate::runtime_abi::AGENT_PTR_GLOBAL_WHOLE
    };
    crate::expr::note_site("case2c-global");
    let header =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, ctx.program_layouts.form());
    let word_idx = ctx.new_block("l2g.word");
    let load_idx = ctx.new_block("l2g.load");
    let hit_idx = ctx.new_block("l2g.hit");
    let miss_idx = ctx.new_cold_block("l2g.miss");
    let merge_idx = ctx.new_block("l2g.merge");
    let word_label = ctx.block_label(word_idx);
    let load_label = ctx.block_label(load_idx);
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);

    let global = crate::expr::agent_ptr::emit_agent_ptr_or(ctx, agent_slot, "null");
    let blk = ctx.block();
    let bound = blk.icmp_ne(PTR, &global, "null");
    blk.cond_br(&bound, &word_label, &miss_label);

    ctx.current_block = word_idx;
    let blk = ctx.block();
    let addr = blk.ptrtoint(&global, I64);
    let biased = blk.sub(
        I64,
        &addr,
        &crate::runtime_abi::RECEIVER_HANDLE_FLOOR.to_string(),
    );
    let word_offset = mask_word_offset(crate::runtime_abi::SHAPE_RECORD_COLOUR_MASK, bit);
    let rec = emit_record(ctx, &biased, &miss_label);
    let (holds, _) = emit_proof(ctx, &rec, word_offset, 1u64 << (bit % 64));
    ctx.block().cond_br(&holds, &load_label, &miss_label);

    ctx.current_block = load_idx;
    let blk = ctx.block();
    let value_ptr = crate::expr::receiver_range::emit_field_ptr(
        blk,
        &biased,
        (header + 8 * slot as u64) as i64,
    );
    let value = blk.load(I64, &value_ptr);
    let hole = blk.icmp_eq(I64, &value, TAG_HOLE_I64);
    blk.cond_br(&hole, &miss_label, &hit_label);

    ctx.current_block = hit_idx;
    let merge_label = ctx.block_label(merge_idx);
    let blk = ctx.block();
    let hit_value = blk.bitcast_i64_to_double(&value);
    blk.br(&merge_label);
    let hit_label_now = ctx.block_label(ctx.current_block);

    ctx.current_block = miss_idx;
    Some(LayoutRead {
        hit_value,
        hit_label: hit_label_now,
        merge_idx,
        run: None,
    })
}

/// The accessor global read (LAZY3E): a static read of a declared accessor
/// global (`perry_abi::realm_accessor_global`: `performance`, `navigator`,
/// `crypto`, `localStorage`, `sessionStorage`) calls the getter its slot
/// holds, on the realm's core (`js_global_accessor_get`):
///
/// ```text
/// core global -> current shape's key at the declared position (an accessor
///             entry for this name) -> the pair in its slot -> getter(this = global)
/// ```
///
/// Phase A binds these slots, so the read neither completes the realm nor
/// takes the generic probe and slow read. The shape is read on every call, so
/// a redefinition (a data property, another accessor, a delete) is the next
/// read's answer; a `TAG_HOLE` result is a decline, and the caller lowers the
/// ordinary read (full entry, its site, the absent binding's error) in the
/// miss block.
pub(crate) fn begin_global_accessor(ctx: &mut FnCtx<'_>, property: &str) -> Option<LayoutRead> {
    // Under a native host the entered realm's global is the host's.
    if cfg!(feature = "native-frontend-host") {
        return None;
    }
    let position = perry_abi::realm_accessor_global(property)?;
    crate::expr::note_site("global-accessor");
    let key_idx = ctx.strings.intern(property);
    let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let hit_idx = ctx.new_block("gacc.hit");
    let miss_idx = ctx.new_cold_block("gacc.miss");
    let merge_idx = ctx.new_block("gacc.merge");
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);
    // The site's (ShapeId, slot) word: scalars, not a GC root.
    let site_id = ctx.next_site();
    let memo = ctx.site_global("perry_gacc_site_", site_id);
    // Per agent where the program runs more than one (a layout stamp names
    // a layout of the agent that minted it), as `new_dynamic`'s site words.
    let tls = if ctx.program_has_worker || ctx.program_has_thread_agents {
        "thread_local "
    } else {
        ""
    };
    ctx.typed_parse_rodata
        .push(format!("@{memo} = private {tls}global i64 0, align 8"));
    let memo = format!("@{memo}");
    let blk = ctx.block();
    let key_box = blk.load(DOUBLE, &key_handle_global);
    let key_bits = blk.bitcast_double_to_i64(&key_box);
    let value = blk.call(
        DOUBLE,
        "js_global_accessor_get",
        &[(I32, &position.to_string()), (I64, &key_bits), (PTR, &memo)],
    );
    let bits = blk.bitcast_double_to_i64(&value);
    let hole = blk.icmp_eq(I64, &bits, TAG_HOLE_I64);
    blk.cond_br(&hole, &miss_label, &hit_label);

    ctx.current_block = hit_idx;
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().br(&merge_label);
    let hit_label_now = ctx.block_label(ctx.current_block);

    ctx.current_block = miss_idx;
    Some(LayoutRead {
        hit_value: value,
        hit_label: hit_label_now,
        merge_idx,
        run: None,
    })
}

/// The unbuilt-realm arm of a static read of a declared core data global
/// (`perry_abi::realm_core_global`), lowered where the read's binding slot
/// missed, ahead of the core entry's call:
///
/// ```text
/// v = js_global_unbuilt_get(pos); v == HOLE -> the ordinary read; else v
/// ```
///
/// Before the thread's realm global exists the runtime answers the binding
/// from the declared realm table without building it (a family with its own
/// birth point: its constructor; a namespace the realm builds: that object),
/// and the realm global adopts the same object later. Otherwise it declines,
/// and the core entry builds phase A as before. Only a two-phase realm has a
/// core to skip; a native host's global is the host's.
pub(crate) fn begin_global_unbuilt(ctx: &mut FnCtx<'_>, property: &str) -> Option<LayoutRead> {
    if cfg!(feature = "native-frontend-host")
        || !crate::expr::property_get::globalget::realm_two_phase()
        || !perry_abi::realm_core_global(property)
    {
        return None;
    }
    let position = perry_abi::realm_data_global(property)?;
    crate::expr::note_site("global-unbuilt");
    let hit_idx = ctx.new_block("gunb.hit");
    let miss_idx = ctx.new_cold_block("gunb.miss");
    let merge_idx = ctx.new_block("gunb.merge");
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);
    let blk = ctx.block();
    let value = blk.call(
        DOUBLE,
        "js_global_unbuilt_get",
        &[(I32, &position.to_string())],
    );
    let bits = blk.bitcast_double_to_i64(&value);
    let hole = blk.icmp_eq(I64, &bits, TAG_HOLE_I64);
    blk.cond_br(&hole, &miss_label, &hit_label);

    ctx.current_block = hit_idx;
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().br(&merge_label);
    let hit_label_now = ctx.block_label(ctx.current_block);

    ctx.current_block = miss_idx;
    Some(LayoutRead {
        hit_value: value,
        hit_label: hit_label_now,
        merge_idx,
        run: None,
    })
}

/// Join the 2c hit with the ordinary site's value `generic` (produced in the
/// current block).
pub(crate) fn finish(ctx: &mut FnCtx<'_>, arm: LayoutRead, generic: &str) -> String {
    let merge_label = ctx.block_label(arm.merge_idx);
    let generic_label = ctx.block_label(ctx.current_block);
    ctx.block().br(&merge_label);
    ctx.current_block = arm.merge_idx;
    let value = ctx.block().phi(
        DOUBLE,
        &[
            (arm.hit_value.as_str(), arm.hit_label.as_str()),
            (generic, generic_label.as_str()),
        ],
    );
    if let Some(out) = arm.run {
        finish_run(ctx, out, &arm.hit_label, &generic_label);
    }
    value
}

/// An emitted 2c store arm (see [`begin_store`]).
pub(crate) struct LayoutStore {
    hit_label: String,
    merge_idx: usize,
    run: Option<RunOut>,
}

/// The store form of the 2c site for a coloured key: the receiver's layout
/// holds `property` at its colour slot as a plain writable `Any`-lane data
/// property of a store-admitted layout (the record's store mask), the object
/// carries no metadata record (no prototype role, no exotic receiver) or one
/// that only holds an overflow table of plain writable data entries; then the
/// assignment is one store plus the write barrier's bookkeeping. A slot that
/// holds the hole is an absent key: the store adds it at the site when
/// `perry_hole_fill_admits` answers yes, else it takes the miss path. On `Some`, the caller lowers its ordinary store
/// site in the current block (the miss path) and passes its value to
/// [`finish_store`]. A store of `receiver`'s run in flight ([`RecvRun`]) is
/// the run's follower: its bit (and lane), the metadata word once per run,
/// and its hole.
pub(crate) fn begin_store(
    ctx: &mut FnCtx<'_>,
    receiver_bits: &str,
    property: &str,
    value_double: &str,
    value_bits: &str,
    value_is_scalar: bool,
    receiver: Option<RunReceiver>,
) -> Option<LayoutStore> {
    let (bit, slot) = admitted(ctx, property)?;
    let header =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, ctx.program_layouts.form());
    let follow = receiver.and_then(|r| live_run(ctx, r));
    let load_idx = ctx.new_block("l2s.load");
    let hit_idx = ctx.new_block("l2s.hit");
    let miss_idx = ctx.new_cold_block("l2s.miss");
    let merge_idx = ctx.new_block("l2s.merge");
    let load_label = ctx.block_label(load_idx);
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);
    let merge_label = ctx.block_label(merge_idx);

    let (biased, rec, holds, need_meta, run) = match follow {
        Some(run) => {
            crate::expr::note_site("case2c-run-follow");
            let biased = follower_biased(ctx, receiver_bits);
            let check_idx = ctx.new_block("l2s.follow");
            let check_label = ctx.block_label(check_idx);
            ctx.block().cond_br(&run.ok, &check_label, &miss_label);
            ctx.current_block = check_idx;
            let mask = crate::runtime_abi::SHAPE_RECORD_COLOUR_STORE_MASK;
            let holds = if fold_follower_bit(ctx, &run.test, mask_word_offset(mask, bit), bit) {
                "true".to_string()
            } else {
                emit_record_bit(ctx.block(), &run.rec, bit, mask)
            };
            let need_meta = !run.meta_ok;
            let out = RunOut {
                receiver: run.receiver,
                rec: run.rec.clone(),
                test: run.test,
                head: false,
                meta_ok: true,
            };
            (biased, run.rec, holds, need_meta, Some(out))
        }
        None => {
            crate::expr::note_site("case2c-store");
            let word_idx = ctx.new_block("l2s.word");
            let word_label = ctx.block_label(word_idx);
            let recv =
                crate::expr::receiver_range::emit_fused_receiver_test(ctx.block(), receiver_bits);
            ctx.block()
                .cond_br(&recv.is_object_pointer, &word_label, &miss_label);
            ctx.current_block = word_idx;
            let word_offset =
                mask_word_offset(crate::runtime_abi::SHAPE_RECORD_COLOUR_STORE_MASK, bit);
            let rec = emit_record(ctx, &recv.biased, &miss_label);
            let (holds, proof) = emit_proof(ctx, &rec, word_offset, 1u64 << (bit % 64));
            let out = receiver.map(|receiver| RunOut {
                receiver,
                rec: rec.clone(),
                test: MaskTest {
                    word_offset,
                    proofs: vec![proof],
                },
                head: true,
                meta_ok: true,
            });
            (recv.biased, rec, holds, true, out)
        }
    };
    let meta_idx = need_meta.then(|| ctx.new_block("l2s.meta"));
    let after_lane = match meta_idx {
        Some(idx) => ctx.block_label(idx),
        None => load_label.clone(),
    };

    if slot >= crate::runtime_abi::SHAPE_REP_SLOTS {
        // A slot past the lane word is `Any`: the mask is the whole proof.
        ctx.block().cond_br(&holds, &after_lane, &miss_label);
    } else {
        // The mask admits an `Any` or an `F64` lane. A plain double fits
        // either; anything else needs the record's lane for this slot to be
        // `Any` (`rep` bits 2*slot..2*slot+1 are zero).
        let lane_idx = ctx.new_block("l2s.lane");
        let rep_idx = ctx.new_block("l2s.rep");
        let lane_label = ctx.block_label(lane_idx);
        let rep_label = ctx.block_label(rep_idx);
        ctx.block().cond_br(&holds, &lane_label, &miss_label);

        ctx.current_block = lane_idx;
        let blk = ctx.block();
        let stored_bits = blk.bitcast_double_to_i64(value_double);
        let plain = crate::expr::class_field_inline_guard::emit_plain_finite_number_check(
            blk,
            &stored_bits,
        );
        blk.cond_br(&plain, &after_lane, &rep_label);

        ctx.current_block = rep_idx;
        let blk = ctx.block();
        let rep_ptr = blk.gep(
            I8,
            &rec,
            &[(I64, &crate::runtime_abi::SHAPE_RECORD_REP.to_string())],
        );
        let rep = blk.load(I64, &rep_ptr);
        let lane = blk.lshr(I64, &rep, &(2 * slot).to_string());
        let lane = blk.and(I64, &lane, "3");
        let any = blk.icmp_eq(I64, &lane, "0");
        blk.cond_br(&any, &after_lane, &miss_label);
    }

    // `ObjectHeader.meta` is the header's last word: a pointer, @8 on LP64
    // and @12 on ILP32 (after the slot-alignment pad).
    if let Some(meta_idx) = meta_idx {
        let meta_at = crate::target_layout::object_meta_slot_offset_bytes(
            ctx.target_triple,
            ctx.program_layouts.form(),
        ) as i64;
        ctx.current_block = meta_idx;
        let blk = ctx.block();
        let meta_ptr = crate::expr::receiver_range::emit_field_ptr(blk, &biased, meta_at);
        let meta = blk.load(PTR, &meta_ptr);
        let plain = blk.icmp_eq(PTR, &meta, "null");
        // An object with a metadata record stays on the arm when the record
        // only carries an overflow table of plain writable data entries: a
        // table, no state flag (prototype role, exotic receiver, native
        // alias, sealed intrinsic), and a table whose summary (the OR of
        // every entry's attributes ever recorded: freeze, a non-writable or
        // accessor redefinition and a private name all set it) blocks no
        // store. The table owns the key's attributes; the fixed slot holds
        // its value unless it is the hole (a deleted key, an accessor, a
        // value the entry holds itself), which the load below tests.
        // The table test comes first: most records carry no table (a
        // spill, a prototype role), and their store leaves after one test.
        let table_idx = ctx.new_block("l2s.table");
        let summary_idx = ctx.new_block("l2s.summary");
        let table_label = ctx.block_label(table_idx);
        let summary_label = ctx.block_label(summary_idx);
        ctx.block().cond_br(&plain, &load_label, &table_label);

        // The record's word is loaded again here, off the hit path: the
        // entry test above then has its load as its only use and stays one
        // compare with memory (`cmpq $0, ..; jne`), as on a site with no
        // table arm. Kept in a register for this path, the word cost every
        // store to an object with no record one instruction more.
        ctx.current_block = table_idx;
        let blk = ctx.block();
        let meta_base = blk.load_volatile(PTR, &meta_ptr);
        let table_ptr = blk.gep(
            I8,
            &meta_base,
            &[(
                I64,
                &crate::runtime_abi::OBJECT_META_OVERFLOW_OFFSET.to_string(),
            )],
        );
        let table = blk.load(I64, &table_ptr);
        let has_table = blk.icmp_ne(I64, &table, "0");
        // Each test is its own branch, so the site holds no materialized
        // flags.
        let held_idx = ctx.new_block("l2s.held");
        let held_label = ctx.block_label(held_idx);
        ctx.block().cond_br(&has_table, &held_label, &miss_label);

        ctx.current_block = held_idx;
        let blk = ctx.block();
        let flags_ptr = blk.gep(
            I8,
            &meta_base,
            &[(
                I64,
                &crate::runtime_abi::OBJECT_META_FLAGS_OFFSET.to_string(),
            )],
        );
        let flags = blk.load(I64, &flags_ptr);
        let state = blk.and(
            I64,
            &flags,
            &crate::runtime_abi::OBJECT_META_STATE_FLAGS.to_string(),
        );
        let no_state = blk.icmp_eq(I64, &state, "0");
        ctx.block().cond_br(&no_state, &summary_label, &miss_label);

        ctx.current_block = summary_idx;
        let blk = ctx.block();
        let table_base = blk.inttoptr(I64, &table);
        let summary_ptr = blk.gep(
            I8,
            &table_base,
            &[(
                I64,
                &crate::runtime_abi::OVERFLOW_TABLE_SUMMARY_OFFSET.to_string(),
            )],
        );
        let summary = blk.load(I32, &summary_ptr);
        let blocking = blk.and(
            I32,
            &summary,
            &crate::runtime_abi::OVERFLOW_SUMMARY_BLOCKS_PLAIN_STORE.to_string(),
        );
        let open = blk.icmp_eq(I32, &blocking, "0");
        blk.cond_br(&open, &load_label, &miss_label);
    }

    ctx.current_block = load_idx;
    let blk = ctx.block();
    let slot_ptr = crate::expr::receiver_range::emit_field_ptr(
        blk,
        &biased,
        (header + 8 * slot as u64) as i64,
    );
    let current = blk.load(I64, &slot_ptr);
    let hole = blk.icmp_eq(I64, &current, TAG_HOLE_I64);
    // The hole is an absent key: the store adds it. In a run of adds
    // (`o.a = 1; o.b = 2`) every store does, so the arm asks the leaf and
    // stores here; the leaf reads only, so the run's record stays proved.
    // It answers for every key but `__proto__`.
    if property == "__proto__" {
        blk.cond_br(&hole, &miss_label, &hit_label);
    } else {
        let fill_idx = ctx.new_block("l2s.fill");
        let fill_label = ctx.block_label(fill_idx);
        ctx.block().cond_br(&hole, &fill_label, &hit_label);
        ctx.current_block = fill_idx;
        let handle = crate::expr::receiver_range::emit_handle(ctx.block(), &biased);
        let blk = ctx.block();
        let admits = blk.call(
            I32,
            "perry_hole_fill_admits",
            &[(I64, &handle), (PTR, &rec), (I32, &slot.to_string())],
        );
        let admitted = blk.icmp_ne(I32, &admits, "0");
        blk.cond_br(&admitted, &hit_label, &miss_label);
    }

    ctx.current_block = hit_idx;
    let handle = crate::expr::receiver_range::emit_handle(ctx.block(), &biased);
    crate::expr::put_value_store_ic::emit_static_store_ic_bookkeeping(
        ctx,
        &handle,
        &slot_ptr,
        value_double,
        value_bits,
        "l2s",
        IcStore {
            value_is_scalar,
            site: Some(&miss_label),
            store: crate::expr::SlotStore::Overwrite,
        },
    );
    // GC_STORE_AUDIT(BARRIERED): the bookkeeping above classified the stored
    // bits exactly as the store site's hit does, before the store.
    ctx.block().store(DOUBLE, value_double, &slot_ptr);
    let hit_end = ctx.block_label(ctx.current_block);
    ctx.block().br(&merge_label);
    ctx.current_block = miss_idx;
    Some(LayoutStore {
        hit_label: hit_end,
        merge_idx,
        run,
    })
}

/// Are compiler-owned family stores emitted for this target?
fn family_stores_enabled(ctx: &FnCtx<'_>) -> bool {
    !(crate::target_layout::target_is_ilp32(ctx.target_triple)
        || ctx.target_triple.contains("wasm"))
}

/// One store of a family constructor's run (object model step 2c): `ok` (an
/// `i1`) is the run's check (`perry_family_run_admits`, which proved the
/// receiver a family object of the constructor's class or a descendant),
/// `slot` the slot every family descending from the class gives the key.
pub(crate) struct RunArm {
    pub ok: String,
    pub slot: u32,
    /// The stored key (its `PERRY_PROBE_VERIFY` slot witness).
    pub key: String,
    /// The slot's byte offset when the run is an ordinary function
    /// constructor's (`layout_desc::function_families::run_arm`): its check
    /// proved the receiver at the constructor's own birth layout, so the store
    /// tests no family word.
    pub function_off: Option<u64>,
    /// R-FIELD-HOLE: the store writes a slot still holding its birth hole
    /// ([`FamilyRun::from_birth`]): `SlotStore::Init`, no marking arm.
    pub from_birth: bool,
}

/// A constructor run in flight in the innermost constructor body
/// (`InlineCtorReturn::family_run`): its check `ok` (an `i1`) and the key
/// position its last plain store wrote.
#[derive(Clone)]
pub(crate) struct FamilyRun {
    pub ok: String,
    /// The class whose descendants the check admits.
    pub class_id: u32,
    pub last_pos: u32,
    /// R-FIELD-HOLE (/root/GCCONC3/DESIGN_p4_fieldhole.md): the run began at
    /// the first field definition of a base class's own phase on the instance
    /// its `new` site just allocated (`FieldInitMode::Birth`), and every store
    /// since was a run store of a later key whose value runs no user code. No
    /// code but the run's stores has written the instance, so every key past
    /// `last_pos` still holds its birth hole.
    pub from_birth: bool,
}

/// What evaluating a constructor store's value may do, given the run's check
/// holds (`perry_family_run_admits`: no prototype holds an accessor, a
/// non-writable or a private property named like a family key).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunValue {
    /// Runs no user code: literals, locals, `this`, `this.k` for a key `k`
    /// of the family (a plain data read on a checked chain), function and
    /// plain object and array literals of such values, an empty `new Map()`
    /// or `new Set()`, and `&&` `||` `??` `?:` `!` `===` `!==` `typeof`
    /// `void` of such values.
    Free,
    /// `this.k.bind(<Free>...)`: no user code when the call takes the
    /// builtin (`function_bind::emit_bind_call`, which arms the watch).
    Bind,
    /// May run user code: the run ends at it.
    Runs,
}

pub(crate) fn run_value(e: &Expr, keys: &[&str]) -> RunValue {
    fn free(e: &Expr, keys: &[&str]) -> bool {
        match e {
            Expr::Undefined
            | Expr::Null
            | Expr::Bool(_)
            | Expr::Number(_)
            | Expr::Integer(_)
            | Expr::String(_)
            | Expr::LocalGet(_)
            | Expr::This
            | Expr::Closure { .. } => true,
            Expr::PropertyGet {
                object, property, ..
            } => matches!(object.as_ref(), Expr::This) && keys.contains(&property.as_str()),
            Expr::Object(fields) => fields
                .iter()
                .all(|(k, v)| k != "__proto__" && free(v, keys)),
            Expr::Array(items, _) => items.iter().all(|v| free(v, keys)),
            // An empty collection: a direct runtime allocation, with no
            // constructor lookup and no iterable to drain.
            Expr::MapNew | Expr::SetNew => true,
            // ToBoolean, the nullish test, strict equality, `typeof` and
            // `void` convert nothing, so they call nothing.
            Expr::Logical { left, right, .. } => free(left, keys) && free(right, keys),
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => free(condition, keys) && free(then_expr, keys) && free(else_expr, keys),
            Expr::Unary {
                op: perry_hir::UnaryOp::Not,
                operand,
            }
            | Expr::TypeOf(operand)
            | Expr::Void(operand) => free(operand, keys),
            Expr::Compare {
                op: perry_hir::CompareOp::Eq | perry_hir::CompareOp::Ne,
                left,
                right,
                ..
            } => free(left, keys) && free(right, keys),
            _ => false,
        }
    }
    if free(e, keys) {
        return RunValue::Free;
    }
    if let Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } = e
        && let Expr::PropertyGet {
            object, property, ..
        } = callee.as_ref()
        && property == "bind"
        && args.len() <= 3
        && matches!(object.as_ref(), Expr::PropertyGet { object: o, property: k, .. }
                    if matches!(o.as_ref(), Expr::This) && keys.contains(&k.as_str()))
        && args.iter().all(|a| free(a, keys))
    {
        return RunValue::Bind;
    }
    RunValue::Runs
}

/// A constructor store's place in its body's run of family stores.
pub(crate) struct RunPlan {
    pub pos: u32,
    /// No code since the birth can have run before this store (the chain's
    /// inert prologue, `FamilyLayout::init_count`): every later key is a hole.
    pub order_known: bool,
    /// The constructor's class.
    pub class_id: u32,
    pub slot: u32,
    pub value: RunValue,
    /// The run this store continues, taken from the body.
    pub run_in: Option<FamilyRun>,
    /// R-FIELD-HOLE: the store is a field definition of the birth phase
    /// (`FieldInitMode::Birth`) and no code but the phase's run stores has run
    /// since the instance's allocation (`lower_call::field_init`).
    pub birth: bool,
}

/// The run plan of `this.<property> = value` in the innermost constructor
/// body being lowered, when `property` is a constructor key of the body's
/// class family stored after its unchecked initialization
/// (`FamilyLayout::init_count`) at a position and slot every family
/// descending from the class agrees on. Takes the body's run; a bind value
/// arms the body's bind watch (`function_bind::emit_bind_call`).
pub(crate) fn family_run_plan(
    ctx: &mut FnCtx<'_>,
    property: &str,
    value: &Expr,
) -> Option<RunPlan> {
    if ctx.inline_ctor_return.is_empty() {
        return None;
    }
    let mut plan = run_target(ctx, property, value)?;
    let body = ctx.inline_ctor_return.last_mut()?;
    // The check of one class says nothing about the slots of a class below it,
    // unless `this` is still the instance born for the lowest one.
    let class_id = plan.class_id;
    plan.run_in = body
        .family_run
        .take()
        .filter(|run| !body.this_replaced || run.class_id == class_id);
    body.bind_watch = (plan.value == RunValue::Bind && plan.run_in.is_some()).then_some(None);
    Some(plan)
}

/// [`family_run_plan`] for a field definition (`lower_call::field_init`).
/// A base class's fields are defined at its constructor's entry, before the
/// body exists: their run is the phase's own, kept in `local`, and ends with
/// the phase. Inside a body (a derived class's fields, at its `super()`) it
/// is the body's run. `birth`: the definition is of the birth phase and no
/// code but the phase's run stores ran since the allocation ([`RunPlan::birth`]).
pub(crate) fn field_run_plan(
    ctx: &mut FnCtx<'_>,
    property: &str,
    value: &Expr,
    local: &mut Option<FamilyRun>,
    birth: bool,
) -> Option<RunPlan> {
    let mut plan = if !ctx.inline_ctor_return.is_empty() {
        family_run_plan(ctx, property, value)?
    } else {
        let mut plan = run_target(ctx, property, value)?;
        plan.run_in = local.take();
        plan
    };
    plan.birth = birth;
    Some(plan)
}

/// The key position, slot and value class of a run store of `property`
/// (see [`family_run_plan`]), with no run taken yet.
fn run_target(ctx: &mut FnCtx<'_>, property: &str, value: &Expr) -> Option<RunPlan> {
    if !family_stores_enabled(ctx) {
        return None;
    }
    let class_name = ctx.class_stack.last()?.clone();
    let class_id = *ctx.class_ids.get(&class_name)?;
    let fams = &ctx.program_layouts.families;
    let own = fams.get(&class_id)?;
    let pos = own.keys.iter().position(|(k, _)| k == property)?;
    // A key the constructor defines with attributes (`FamilyKey::Defined`)
    // is no raw store's: its hole is its definition's, and a non-writable
    // key's `[[Set]]` fails (TypeError in strict code).
    if pos >= own.own_count as usize || !own.keys[pos].0.plain() {
        return None;
    }
    let order_known = pos < own.init_count as usize;
    let keys: Vec<&str> = own.keys[..own.own_count as usize]
        .iter()
        .filter_map(|(k, _)| k.name())
        .collect();
    let value = run_value(value, &keys);
    // Every family layout descending from the class holds the key at the
    // same position and slot: the run's check proves the receiver one of
    // them, so each store of the run needs no receiver test of its own.
    let slot = own.keys[pos].1;
    for f in ctx.program_layouts.descending_from(class_id) {
        if f.keys.get(pos).map(|(k, s)| (k.name(), *s)) != Some((Some(property), slot))
            || f.variants.iter().any(|v| {
                v.keys.get(pos).map(|(k, s)| (k.name(), *s)) != Some((Some(property), slot))
            })
        {
            crate::expr::note_site("case2c-run-disagree");
            return None;
        }
    }
    Some(RunPlan {
        pos: pos as u32,
        order_known,
        class_id,
        slot,
        value,
        run_in: None,
        birth: false,
    })
}

/// The run arm of a planned store, emitted after its value: the run it
/// continues when the value runs no user code and the store writes a later
/// key position than the run's last plain store, else a fresh check. Returns
/// the arm (`None`: the store takes the site alone, the run continuing) and
/// records the run that follows the store in the body.
pub(crate) fn family_run_arm(
    ctx: &mut FnCtx<'_>,
    plan: RunPlan,
    this_bits: &str,
    property: &str,
) -> Option<RunArm> {
    let (out, run) = run_arm(ctx, plan, this_bits, property);
    if let Some(body) = ctx.inline_ctor_return.last_mut() {
        body.family_run = Some(run);
    }
    out
}

/// [`family_run_arm`] for a field definition planned by [`field_run_plan`]:
/// the run that follows it goes back where the plan took it from.
pub(crate) fn field_run_arm(
    ctx: &mut FnCtx<'_>,
    plan: RunPlan,
    this_bits: &str,
    property: &str,
    local: &mut Option<FamilyRun>,
) -> Option<RunArm> {
    if !ctx.inline_ctor_return.is_empty() {
        return family_run_arm(ctx, plan, this_bits, property);
    }
    let (out, run) = run_arm(ctx, plan, this_bits, property);
    *local = Some(run);
    out
}

fn run_arm(
    ctx: &mut FnCtx<'_>,
    plan: RunPlan,
    this_bits: &str,
    property: &str,
) -> (Option<RunArm>, FamilyRun) {
    // Lowering visits sibling arms sequentially, but a run established in
    // one arm is not available in the other or beyond a bypassing join.
    // Check after the RHS too: it may introduce control flow of its own.
    // The bind watch is such a proof as well: `emit_bind_call` records it
    // where ITS merge is, and the bind call can be one arm of a larger
    // lowering (a method-dispatch tower over a program's own `bind` methods),
    // whose other arms bypass it to reach this store.
    let dominates = |ctx: &FnCtx<'_>, proof: &str| ctx.proof_dominates_here(proof);
    let watched = ctx
        .inline_ctor_return
        .last_mut()
        .and_then(|b| b.bind_watch.take())
        .flatten()
        .filter(|b| dominates(ctx, b));
    // R-FIELD-HOLE: a fresh check of the birth phase opens a from-birth run
    // at the phase's first store, or past every key the phase's from-birth
    // run stored (a Free value whose own control flow hid the run's check:
    // no code ran, so every later key is still a hole). A bind value opens
    // none: unwatched, its `bind` may be user code.
    let opens_birth = plan.birth
        && plan.value == RunValue::Free
        && plan
            .run_in
            .as_ref()
            .is_none_or(|r| r.from_birth && plan.pos > r.last_pos);
    let run_in = plan
        .run_in
        .filter(|r| plan.value != RunValue::Runs && dominates(ctx, &r.ok));
    let carried = match (plan.value, &run_in) {
        (RunValue::Free, Some(r)) => Some(r.clone()),
        (RunValue::Bind, Some(r)) => watched.map(|b| FamilyRun {
            class_id: r.class_id,
            ok: ctx.block().and(crate::types::I1, &r.ok, &b),
            last_pos: r.last_pos,
            from_birth: r.from_birth,
        }),
        _ => None,
    };
    let (run, arm) = match carried {
        // A key the run already passed: the site stores it (an overwrite,
        // or an out-of-order add the store probe orders), the run goes on.
        Some(r) if plan.pos <= r.last_pos => (r, false),
        // R-HOLES-TRAIL: the run continues only to the next key position; a
        // store past a gap takes a fresh check (the key before it may be a
        // hole, and a fill past a hole is out of order).
        Some(r) if plan.pos == r.last_pos + 1 => (
            FamilyRun {
                ok: r.ok,
                class_id: r.class_id,
                last_pos: plan.pos,
                from_birth: r.from_birth && plan.birth,
            },
            true,
        ),
        _ => {
            crate::expr::note_site("case2c-run-check");
            let (dir, _key_bits, hash) = crate::expr::method_site::emit_site_key(ctx, property);
            // PLAN 3c: the site proves the run from the receiver's class and
            // its static chain (`proto_constants::emit_family_run_proof`) and
            // asks the runtime only when that proof refuses.
            let proof = crate::proto_constants::emit_family_run_proof(
                ctx,
                this_bits,
                &dir,
                property,
                plan.pos,
                plan.order_known,
                plan.class_id,
            );
            if let Some((_, refused)) = proof {
                ctx.current_block = refused;
            }
            // Only an object at a family layout can be admitted: a static
            // layout (a family's), or an unshadowed linked one (a class
            // evaluation's copy of a family's, `layout_desc::family_desc_of`).
            // Any other receiver (an instance of a subclass without a family
            // running its parent's constructor) is refused here, unasked.
            let band = ctx.new_block("crun.band");
            let ask = ctx.new_block("crun.ask");
            let asked_join = ctx.new_block("crun.asked");
            let band_l = ctx.block_label(band);
            let ask_l = ctx.block_label(ask);
            let asked_l = ctx.block_label(asked_join);
            let recv =
                crate::expr::receiver_range::emit_fused_receiver_test(ctx.block(), this_bits);
            let from_entry = ctx.block().label.clone();
            ctx.block()
                .cond_br(&recv.is_object_pointer, &band_l, &asked_l);
            ctx.current_block = band;
            let blk = ctx.block();
            let word_ptr = crate::expr::receiver_range::emit_field_ptr(blk, &recv.biased, 4);
            let word = blk.load(crate::types::I32, &word_ptr);
            let in_band = emit_family_word_test(blk, &word);
            let from_band = blk.label.clone();
            blk.cond_br(&in_band, &ask_l, &asked_l);
            ctx.current_block = ask;
            let c = ctx.block().call(
                crate::types::I32,
                "perry_family_run_admits",
                &[
                    (crate::types::PTR, &dir),
                    (I64, this_bits),
                    (I64, &hash),
                    (crate::types::I32, &plan.pos.to_string()),
                    (crate::types::I32, if plan.order_known { "1" } else { "0" }),
                    (crate::types::I32, &plan.class_id.to_string()),
                ],
            );
            let from_ask = ctx.block().label.clone();
            ctx.block().br(&asked_l);
            ctx.current_block = asked_join;
            let c = ctx.block().phi(
                crate::types::I32,
                &[("0", &from_entry), ("0", &from_band), (&c, &from_ask)],
            );
            let asked = ctx.block().icmp_ne(crate::types::I32, &c, "0");
            let ok = match proof {
                None => asked,
                Some((proved, _)) => {
                    let join = ctx.new_block("crun.join");
                    let join_l = ctx.block_label(join);
                    let asked_end = ctx.block().label.clone();
                    ctx.block().br(&join_l);
                    ctx.current_block = proved;
                    let proved_end = ctx.block().label.clone();
                    ctx.block().br(&join_l);
                    ctx.current_block = join;
                    ctx.block().phi(
                        crate::types::I1,
                        &[("true", &proved_end), (&asked, &asked_end)],
                    )
                }
            };
            (
                FamilyRun {
                    ok,
                    class_id: plan.class_id,
                    last_pos: plan.pos,
                    from_birth: opens_birth,
                },
                true,
            )
        }
    };
    let out = arm.then(|| RunArm {
        ok: run.ok.clone(),
        slot: plan.slot,
        key: property.to_owned(),
        function_off: None,
        from_birth: run.from_birth,
    });
    (out, run)
}

/// Admit a static PLAIN family word in the image's contiguous family range,
/// or an ordinary MIXED evaluation word. The runtime recovers the immutable
/// family descriptor from the live record and verifies the requested family.
fn emit_family_word_test(blk: &mut crate::block::LlBlock, word: &str) -> String {
    let (family_first, family_count) = crate::layout_ordinals::family_block();
    let base = (crate::runtime_abi::LAYOUT_TAG | family_first)
        .wrapping_sub(crate::runtime_abi::LAYOUT_ROW_BIAS);
    let rel = blk.sub(I32, word, &(base as i32).to_string());
    let in_static = blk.icmp_ult(I32, &rel, &family_count.to_string());
    let kind = blk.and(
        I32,
        word,
        &(crate::runtime_abi::LAYOUT_KIND_MASK as i32).to_string(),
    );
    let linked = blk.icmp_eq(
        I32,
        &kind,
        &(crate::runtime_abi::LAYOUT_KIND_MASK as i32).to_string(),
    );
    let ordinary_rel = blk.sub(
        I32,
        word,
        &(crate::runtime_abi::LAYOUT_TAG as i32).to_string(),
    );
    let unshadowed = blk.icmp_ult(
        I32,
        &ordinary_rel,
        &((crate::runtime_abi::LAYOUT_ORDINARY_END - crate::runtime_abi::LAYOUT_TAG) as i32)
            .to_string(),
    );
    let copy = blk.and(crate::types::I1, &linked, &unshadowed);
    blk.or(crate::types::I1, &in_static, &copy)
}

/// Object model step 2c (A): a constructor key's store through `this` in a
/// run of the constructor's family stores ([`family_run_arm`]) is a plain
/// slot store when the run's check holds, the receiver is at one of the
/// family layouts of the constructor's class or of a family descendant
/// (their class ids, and a static layout word without the shadow bit: no
/// overflow orders it). The check proved the store plain (nothing on the
/// chain intercepts a family key) and ordered (from the run's first key on,
/// no key present after a hole), and the run's stores go in key order with no
/// user code between them: a present key's store overwrites its own data, a
/// hole's adds the key with every later key still a hole.
/// Every other case is the site below. The returned arm is joined by
/// [`finish_store`].
pub(crate) fn begin_family_init_store(
    ctx: &mut FnCtx<'_>,
    receiver_bits: &str,
    value_double: &str,
    value_bits: &str,
    value_is_scalar: bool,
    run: Option<&RunArm>,
) -> Option<LayoutStore> {
    let arm = run?;
    debug_assert!(
        ctx.proof_dominates_here(&arm.ok),
        "family-run proof {} must dominate its store gate",
        arm.ok,
    );
    let slot = arm.slot;
    crate::expr::note_site("case2c-run");
    let header =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, ctx.program_layouts.form());
    let gate_idx = ctx.new_block("l2i.gate");
    let word_idx = ctx.new_block("l2i.word");
    let load_idx = ctx.new_block("l2i.load");
    let hit_idx = ctx.new_block("l2i.hit");
    let miss_idx = ctx.new_cold_block("l2i.miss");
    let merge_idx = ctx.new_block("l2i.merge");
    let word_label = ctx.block_label(word_idx);
    let load_label = ctx.block_label(load_idx);
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);

    // A run's store: its run's one check holds, else the site below.
    let gate_label = ctx.block_label(gate_idx);
    ctx.block().cond_br(&arm.ok, &gate_label, &miss_label);
    ctx.current_block = gate_idx;
    let recv = crate::expr::receiver_range::emit_fused_receiver_test(ctx.block(), receiver_bits);
    ctx.block()
        .cond_br(&recv.is_object_pointer, &word_label, &miss_label);

    ctx.current_block = word_idx;
    let off = match arm.function_off {
        // A function constructor's run: every store of it is a slot store
        // while its check holds, so none leaves the birth layout.
        Some(off) => {
            ctx.block().br(&load_label);
            off
        }
        None => {
            // The run's check proved the receiver a family object of the
            // class (or a descendant), whose layouts all hold the key at
            // `slot`; its word still carries no shadow bit (a store of the
            // run that took the site below may have given it an overflow,
            // which orders its keys from then on).
            let blk = ctx.block();
            let word_ptr = crate::expr::receiver_range::emit_field_ptr(blk, &recv.biased, 4);
            let word = blk.load(I32, &word_ptr);
            let in_band = emit_family_word_test(blk, &word);
            blk.cond_br(&in_band, &load_label, &miss_label);
            header + 8 * slot as u64
        }
    };

    ctx.current_block = load_idx;
    if arm.function_off.is_none() {
        super::class_family_read::emit_slot_verify(ctx, receiver_bits, &arm.key, slot);
    }
    let blk = ctx.block();
    let slot_ptr = crate::expr::receiver_range::emit_field_ptr(blk, &recv.biased, off as i64);
    blk.br(&hit_label);

    ctx.current_block = hit_idx;
    let handle = crate::expr::receiver_range::emit_handle(ctx.block(), &recv.biased);
    // R-FIELD-HOLE: a from-birth field definition overwrites its birth hole.
    if arm.from_birth {
        crate::expr::put_value_store_ic::emit_static_store_ic_bookkeeping(
            ctx,
            &handle,
            &slot_ptr,
            value_double,
            value_bits,
            "l2b",
            IcStore {
                value_is_scalar,
                site: Some(&miss_label),
                store: crate::expr::SlotStore::Init,
            },
        );
    } else {
        crate::expr::put_value_store_ic::emit_static_store_ic_bookkeeping(
            ctx,
            &handle,
            &slot_ptr,
            value_double,
            value_bits,
            "l2i",
            IcStore {
                value_is_scalar,
                site: Some(&miss_label),
                store: crate::expr::SlotStore::Overwrite,
            },
        );
    }
    // GC_STORE_AUDIT(BARRIERED): the bookkeeping above classified the stored
    // bits exactly as the store site's hit does, before the store.
    ctx.block().store(DOUBLE, value_double, &slot_ptr);
    let hit_end = ctx.block_label(ctx.current_block);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().br(&merge_label);
    ctx.current_block = miss_idx;
    Some(LayoutStore {
        hit_label: hit_end,
        merge_idx,
        run: None,
    })
}

/// Join the 2c store hit (whose value is `value_double`) with the ordinary
/// site's result `generic` (produced in the current block).
pub(crate) fn finish_store(
    ctx: &mut FnCtx<'_>,
    arm: LayoutStore,
    value_double: &str,
    generic: &str,
) -> String {
    let merge_label = ctx.block_label(arm.merge_idx);
    let generic_label = ctx.block_label(ctx.current_block);
    ctx.block().br(&merge_label);
    ctx.current_block = arm.merge_idx;
    let value = ctx.block().phi(
        DOUBLE,
        &[
            (value_double, arm.hit_label.as_str()),
            (generic, generic_label.as_str()),
        ],
    );
    if let Some(out) = arm.run {
        finish_run(ctx, out, &arm.hit_label, &generic_label);
    }
    value
}
