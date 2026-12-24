//! R-TA-RESOLVE-ONCE: where a typed array's elements are is computed once per
//! binding, not once per loop (R-TA-HOLD) or per access.
//!
//! **Which bindings.** A parameter nothing in the body writes, or a `const`
//! with one declaration, that is no capture and lives in its own plain slot;
//! whose every value the facts prove an owner of one kind and one length that
//! nothing can take away (`expr::fixed_owner`: never detached, transferred,
//! resized, exposed or handed to code the facts do not know); and that a loop
//! of the body reads or writes elements of. The bodies are those of R-TA-HOLD:
//! no `try` (also none an inlined callee brought), nothing that suspends.
//!
//! **What is computed.** The element base, at the body's entry for a
//! parameter and right behind the declaration for a `const`. The length is the
//! facts' constant. Both live in two frame slots that every access of the
//! binding takes in place of a loop's held pair, and nothing writes them again.
//!
//! **Why they stay true.** The binding never changes, and an array the facts
//! give a fixed length keeps its storage: a byte cell never moves
//! (`runtime_abi::BYTE_CELLS_MOVE`), its elements are behind its own header or
//! in a native block that only a detach, a transfer, a resize or a native host
//! replaces. The facts rule out the first three; a build with a native host
//! (`native-frontend-host`) has no such binding.
//!
//! **Keeping the array alive.** The base is a plain integer the collector
//! does not know. Behind every call that may collect the binding is read again
//! from its rooted slot into an empty instruction LLVM cannot remove
//! (`LlBlock::keep_byte_owners_after_call`), so the array is a root across the
//! call. [`prove_uses`] walks the finished body: where the base may be used
//! without being computed, or behind such a call without such a use, the
//! binding is not resolved after all.
//!
//! Today every access also reads the binding itself, which is a use as well;
//! nothing relies on that.
//!
//! `PERRY_TA_RESOLVE=0` resolves nothing. Controls, for programs that do no
//! more with a resolved binding than access elements in range:
//! `PERRY_TA_RESOLVE_SABOTAGE=noreceiver` takes the read of the binding out of
//! its accesses, and the uses alone keep the array alive;
//! `PERRY_TA_RESOLVE_SABOTAGE=refuse` gives every binding back;
//! `PERRY_TA_RESOLVE_SABOTAGE=nouse` takes both reads and proves nothing, and an
//! array only the binding names is collected too early.
use std::collections::{BTreeMap, HashMap, HashSet};

use perry_hir::{Expr, Stmt};

use super::fixed_owner::{self, FixedOwner};
use super::FnCtx;
use crate::block::LlBlock;
use crate::inst::LlInst;
use crate::types::{DOUBLE, I32, I64};

const _: () = assert!(!crate::runtime_abi::BYTE_CELLS_MOVE);

/// One binding whose element base is known for the rest of the body.
#[derive(Clone, Debug)]
pub(crate) struct Resolved {
    kind: u8,
    /// The binding's rooted slot.
    home: String,
    len_slot: String,
    data_slot: String,
    /// Where the elements are, when the facts know (`FixedOwner`).
    native: Option<bool>,
}

impl Resolved {
    /// Store the element base of the array the binding holds now.
    fn compute(&self, blk: &mut LlBlock) {
        let boxed = blk.load(DOUBLE, &self.home);
        let address = super::typed_element::owner_address(blk, &boxed);
        let data = match self.native {
            Some(native) => fixed_owner::data_base(blk, &address, native),
            None => super::typed_element::emit_data_base(blk, &address),
        };
        blk.store(I64, &data, &self.data_slot);
    }
}

/// The resolved bindings of a body, and the `const`s that become one where
/// their declaration is lowered.
#[derive(Clone, Debug, Default)]
pub(crate) struct Resolves {
    done: BTreeMap<u32, Resolved>,
    /// A `const` whose declaration was lowered again (in another copy of a
    /// loop around it): what the earlier copy took, for the proof.
    earlier: Vec<Resolved>,
    lets: BTreeMap<u32, u8>,
}

fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !cfg!(feature = "native-frontend-host")
            && !matches!(
                std::env::var("PERRY_TA_RESOLVE").as_deref(),
                Ok("0") | Ok("off") | Ok("false")
            )
    })
}

/// Negative control `nouse`.
fn sabotaged() -> bool {
    sabotage() == Some("nouse")
}

fn sabotage() -> Option<&'static str> {
    static V: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| std::env::var("PERRY_TA_RESOLVE_SABOTAGE").ok())
        .as_deref()
}

/// Controls `noreceiver` and `nouse`: what stands for the read of a resolved
/// binding.
pub(crate) fn sabotaged_read(ctx: &FnCtx<'_>, e: &Expr) -> Option<String> {
    let mode = sabotage()?;
    let Expr::LocalGet(id) = e else { return None };
    (matches!(mode, "noreceiver" | "nouse") && is_resolved(ctx, *id))
        .then(|| crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
}

fn fixed(ctx: &FnCtx<'_>, id: u32, kind: u8) -> Option<FixedOwner> {
    // An empty array has no element, and no word to read its place from.
    fixed_owner::of(ctx, id, kind).filter(|f| f.len > 0)
}

/// The parameter `id` in its slot `home`, at the body's entry. `false`: it
/// stays with R-TA-HOLD.
pub(crate) fn param(ctx: &mut FnCtx<'_>, id: u32, kind: u8, home: &str) -> bool {
    let Some(fixed) = fixed(ctx, id, kind).filter(|_| enabled()) else {
        return false;
    };
    resolve(ctx, id, kind, home, fixed);
    true
}

/// The `const` `id` is resolved where it is declared ([`declared`]).
pub(crate) fn expect_let(ctx: &mut FnCtx<'_>, id: u32, kind: u8) {
    if enabled() && fixed(ctx, id, kind).is_some() {
        ctx.ta_resolves.lets.insert(id, kind);
    }
}

/// The declaration `stmt` was lowered: resolve it when it is one. Every
/// lowering of it has slots of its own, computed where that one runs.
pub(crate) fn declared(ctx: &mut FnCtx<'_>, stmt: &Stmt) {
    let Stmt::Let { id, .. } = stmt else {
        return;
    };
    let Some(kind) = ctx.ta_resolves.lets.get(id).copied() else {
        return;
    };
    if let Some(earlier) = ctx.ta_resolves.done.remove(id) {
        ctx.ta_resolves.earlier.push(earlier);
    }
    if ctx.block().is_terminated() {
        return;
    }
    if let (Some(home), Some(fixed)) = (super::ta_hold::local_home(ctx, *id), fixed(ctx, *id, kind))
    {
        resolve(ctx, *id, kind, &home, fixed);
    }
}

fn resolve(ctx: &mut FnCtx<'_>, id: u32, kind: u8, home: &str, fixed: FixedOwner) {
    let len_slot = ctx.func.alloca_entry(I32);
    ctx.func
        .entry_allocas_push_store(I32, &fixed.len.to_string(), &len_slot);
    let data_slot = ctx.func.alloca_entry(I64);
    ctx.func.entry_allocas_push_store(I64, "0", &data_slot);
    ctx.block().emit_raw("; ta.resolve");
    let boxed = ctx.block().load(DOUBLE, home);
    fixed_owner::verify(ctx, &boxed, kind, fixed);
    let r = Resolved {
        kind,
        home: home.to_owned(),
        len_slot,
        data_slot,
        native: fixed.native,
    };
    r.compute(ctx.block());
    if !sabotaged() {
        ctx.block().retain_byte_owner_root_slot(home);
    }
    ctx.ta_resolves.done.insert(id, r);
}

/// The length and element base slots of `id`, when it is resolved here.
pub(crate) fn slots(ctx: &FnCtx<'_>, id: u32, kind: u8) -> Option<(String, String)> {
    let r = ctx.ta_resolves.done.get(&id).filter(|r| r.kind == kind)?;
    Some((r.len_slot.clone(), r.data_slot.clone()))
}

/// Whether R-TA-HOLD has nothing left to hold for `id`.
pub(crate) fn is_resolved(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.ta_resolves.done.contains_key(&id)
}

/// Run [`prove`] for every resolved binding of the finished body. A binding it
/// refuses is given back ([`give_back`]): its accesses compute the place of
/// the elements themselves, and the body compiles. Only a check build
/// (`PERRY_VERIFY_FACTS=1`), which looks for such mistakes, stops.
pub(crate) fn prove_uses(ctx: &mut FnCtx<'_>) -> anyhow::Result<()> {
    let resolves = std::mem::take(&mut ctx.ta_resolves);
    if sabotaged() {
        return Ok(());
    }
    for r in resolves.done.values().chain(&resolves.earlier) {
        let proof = |func: &crate::function::LlFunction| {
            prove(func.blocks(), func.reg_counter(), &r.home, &r.data_slot).map_err(|why| {
                format!(
                    "R-TA-RESOLVE-ONCE lifetime proof failed in {}: {why}",
                    func.name
                )
            })
        };
        let refused = proof(ctx.func).err();
        if let Some(why) = &refused {
            if crate::verify_facts::enabled() {
                anyhow::bail!("{why}");
            }
            if super::ta_hold::diag() {
                eprintln!("[ta-resolve] given back: {why}");
            }
        }
        if refused.is_some() || sabotage() == Some("refuse") {
            for block in ctx.func.blocks_mut() {
                give_back(block, r);
            }
            if let Some(entry) = ctx.func.blocks_mut().first_mut() {
                entry.emit_before(0, |b| b.emit_raw("; ta.resolve.given_back"));
            }
            // Refused twice: no code is better than wrong code.
            proof(ctx.func).map_err(|why| anyhow::anyhow!("given back, {why}"))?;
        }
    }
    Ok(())
}

/// Compute the element base from the binding in front of every read of its
/// slot, and use the binding behind every call that may collect: what an
/// access does without this step.
fn give_back(block: &mut LlBlock, r: &Resolved) {
    for at in (0..block.insts().len()).rev() {
        let inst = &block.insts()[at];
        if matches!(inst, LlInst::Store { ptr, .. } if *ptr == r.data_slot) {
            continue;
        }
        let mut text = String::new();
        inst.render_into(&mut text);
        let lines = || text.lines().map(str::trim_start);
        let code = || lines().filter(|t| !t.starts_with(';'));
        if code().any(|t| super::ta_hold::collecting_call(block.counter(), t).is_some()) {
            // An `invoke` ends its LLVM block: the edge that returns starts
            // behind the label the emitter put next (`emit_inline_label`).
            let label = matches!(block.insts().get(at + 1),
                Some(LlInst::Raw(next)) if next.trim_end().ends_with(':'));
            let behind = at + 1 + usize::from(label);
            block.emit_before(behind, |b| b.keep_byte_owners(&[r.home.clone()]));
        }
        if code().any(|t| words(t).any(|w| w == r.data_slot)) {
            block.emit_before(at, |b| r.compute(b));
        }
    }
}

/// What one block does, as far as the proof is concerned, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    /// A call that may collect.
    Call(String),
    /// The array, read from its home behind the last such call, reaches an
    /// empty instruction.
    Use,
    /// The element base is computed.
    Set,
    /// The binding gets another value, or the base none: it is not known.
    Lost,
    /// The element base, or an address made from it, is used.
    Base,
    /// Nothing runs past here.
    End,
}

/// What may be missing where a block starts.
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    /// The base was computed on every path here.
    known: bool,
    /// A call that may collect, with no use of the array since, on some path.
    owed: Option<String>,
}

/// SOUNDNESS of a resolved base, on every path of the finished body:
/// the base is computed, and the binding not written since, before anything
/// reads it; and between a call that may collect and whatever uses the base or
/// an address made from it, also one a register took before the call, the array
/// is read from its home and used. The array is then live at the call, and its
/// root is the slot the use reads.
fn prove(
    blocks: &[LlBlock],
    counter: &crate::block::RegCounter,
    home: &str,
    data_slot: &str,
) -> Result<(), String> {
    let made = made_from_base(blocks, data_slot);
    let steps: Vec<Vec<Step>> = blocks
        .iter()
        .map(|b| steps_of(b, counter, home, data_slot, &made))
        .collect();
    let by_label: HashMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    // The body starts in its first block, where the slot holds a zero.
    let mut heads: Vec<State> = (0..blocks.len())
        .map(|b| State {
            known: b != 0,
            owed: None,
        })
        .collect();
    let mut open: Vec<usize> = (0..blocks.len()).rev().collect();
    while let Some(b) = open.pop() {
        let mut state = heads[b].clone();
        let mut ends = false;
        for step in &steps[b] {
            match step {
                Step::Call(callee) => state.owed = Some(callee.clone()),
                Step::Use => state.owed = None,
                Step::Set => {
                    state = State {
                        known: true,
                        owed: None,
                    }
                }
                Step::Lost => state.known = false,
                Step::Base if !state.known => {
                    return Err(format!(
                        "block {}: the element base is used where it may not be computed",
                        blocks[b].label
                    ));
                }
                Step::Base => {
                    if let Some(call) = &state.owed {
                        return Err(format!(
                            "block {}: the element base is used behind `{call}` with no use of the array between them",
                            blocks[b].label
                        ));
                    }
                }
                Step::End => {
                    ends = true;
                    break;
                }
            }
        }
        if ends {
            continue;
        }
        for next in crate::stmt::block_successors(&blocks[b]) {
            let Some(&n) = by_label.get(next.as_str()) else {
                continue;
            };
            let head = &mut heads[n];
            let worse =
                (head.known && !state.known) || (head.owed.is_none() && state.owed.is_some());
            if worse {
                head.known &= state.known;
                if head.owed.is_none() {
                    head.owed.clone_from(&state.owed);
                }
                open.push(n);
            }
        }
    }
    Ok(())
}

/// The registers that hold the element base or an address made from it, and
/// the slots one is stored in. Whatever is loaded through such an address is
/// an element and none of them.
fn made_from_base(blocks: &[LlBlock], data_slot: &str) -> HashSet<String> {
    let mut made: HashSet<String> = HashSet::new();
    let mut slots: HashSet<String> = HashSet::from([data_slot.to_owned()]);
    loop {
        let before = made.len() + slots.len();
        for inst in blocks.iter().flat_map(|b| b.insts()) {
            let dst = match inst {
                LlInst::Load { dst, ptr, .. } => slots.contains(ptr).then_some(dst),
                LlInst::Store { val, ptr, .. } => {
                    if made.contains(val) {
                        slots.insert(ptr.clone());
                    }
                    None
                }
                LlInst::Bin { dst, a, b, .. } | LlInst::Select { dst, a, b, .. } => {
                    (made.contains(a) || made.contains(b)).then_some(dst)
                }
                LlInst::Cast { dst, v, .. } | LlInst::Freeze { dst, a: v, .. } => {
                    made.contains(v).then_some(dst)
                }
                LlInst::Gep { dst, ptr, idxs, .. } => (made.contains(ptr)
                    || idxs.iter().any(|(_, v)| made.contains(v)))
                .then_some(dst),
                LlInst::Phi { dst, pairs, .. } => {
                    pairs.iter().any(|(v, _)| made.contains(v)).then_some(dst)
                }
                LlInst::FCmp { .. } | LlInst::ICmp { .. } => None,
                // Whatever else makes a result of such an address, a form no
                // emitter has today included: an address, unless it is loaded,
                // compared, or the answer of a call that gives none.
                other => {
                    let mut text = String::new();
                    other.render_into(&mut text);
                    for line in text.lines() {
                        let Some((dst, rest)) = line.trim_start().split_once(" = ") else {
                            continue;
                        };
                        let mut op = words(rest);
                        let followed = match op.next() {
                            Some("load") => words(rest).any(|w| slots.contains(w)),
                            Some("icmp" | "fcmp") => false,
                            Some("call" | "invoke" | "tail" | "musttail" | "notail")
                                if !rest.split('(').next().is_some_and(|h| {
                                    words(h).any(|w| w == "i64" || w == "ptr")
                                }) =>
                            {
                                false
                            }
                            _ => words(rest).any(|w| made.contains(w)),
                        };
                        if followed {
                            made.insert(dst.to_owned());
                        }
                    }
                    None
                }
            };
            if let Some(dst) = dst {
                made.insert(dst.clone());
            }
        }
        if made.len() + slots.len() == before {
            return made;
        }
    }
}

fn steps_of(
    block: &LlBlock,
    counter: &crate::block::RegCounter,
    home: &str,
    data_slot: &str,
    made: &HashSet<String>,
) -> Vec<Step> {
    let mut steps = Vec::new();
    // Registers that hold the array as its home has it now. One loaded before
    // a call is a plain integer behind it: no root, and no use.
    let mut arrays: HashSet<String> = HashSet::new();
    for inst in block.insts() {
        match inst {
            LlInst::Load { dst, ptr, .. } if ptr == home => {
                arrays.insert(dst.clone());
                continue;
            }
            LlInst::Store { ptr, val, .. } if ptr == data_slot => {
                steps.push(if val == "0" { Step::Lost } else { Step::Set });
                continue;
            }
            LlInst::Store { ptr, .. } if ptr == home => {
                arrays.clear();
                steps.push(Step::Lost);
                continue;
            }
            LlInst::Unreachable => {
                steps.push(Step::End);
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
            if t.contains(" asm sideeffect ") {
                if words(t).any(|w| arrays.contains(w)) {
                    steps.push(Step::Use);
                }
                continue;
            }
            // A copy of the array in another register type.
            if let Some((dst, rest)) = t.split_once(" = bitcast ") {
                if words(rest).any(|w| arrays.contains(w)) {
                    arrays.insert(dst.to_owned());
                }
                continue;
            }
            if words(t).any(|w| w == data_slot || made.contains(w)) {
                steps.push(Step::Base);
            }
            if t.starts_with("store ") && words(t).any(|w| w == home) {
                arrays.clear();
                steps.push(Step::Lost);
            }
            if let Some(callee) = super::ta_hold::collecting_call(counter, t) {
                arrays.clear();
                steps.push(Step::Call(callee));
            }
        }
    }
    steps
}

fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || "%@._$".contains(c)))
}

#[cfg(test)]
#[path = "ta_resolve_tests.rs"]
mod tests;
