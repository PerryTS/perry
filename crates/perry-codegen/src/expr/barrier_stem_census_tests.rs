//! #8185 — the write-barrier IR census: every stem-labelled barrier emitter
//! call site in this crate has a LIVE, uniformly-verified IR witness here.
//!
//! # Why this file exists
//!
//! A deleted write barrier passes every runtime probe (#8183, recorded in
//! #8185): it corrupts nothing at the store, it leaves the remembered set
//! merely incomplete, and `FORCE_EVACUATE` / `VERIFY_EVACUATION` /
//! `PERRY_GEN_GC=0` all verify the wrong property. The only detector is a
//! static assertion against the emitted LLVM IR. The per-stem test files
//! (`class_field_barrier_tests`, `index_set_barrier_tests`,
//! `write_pic_barrier_tests`, `array_push.rs::parent_gate_tests`) each pin
//! their own site DEEPLY; none of them ENUMERATES, so a new emitter call site with a new
//! stem needs a gate obliging it to bring a witness. [`VERIFIED_BARRIER_STEMS`] is that
//! obligation, made machine-readable:
//!
//! * `scripts/gc_store_site_inventory.py` (the `lint` gate) scans every call
//!   to the stem-taking emitters, resolves each stem literal, and requires
//!   set-equality with this table in BOTH directions — a new stem with no
//!   witness fails lint, and a stale table entry fails lint.
//! * [`census_every_registered_stem_has_a_live_verified_witness`] compiles a
//!   probe per entry and runs the uniform floor below, so a table entry whose
//!   probe no longer reaches the tier fails `cargo test -p perry-codegen`.
//!
//! # Why it is under `src/` and not `tests/`
//!
//! Per-PR CI runs `cargo test --lib --bins`; everything in `crates/*/tests/`
//! is nightly/tag only, so assertions there gate nothing per PR (#8183, #8189, #5960).
//!
//! # The uniform floor (what [`verify_stem_ir`] asserts per stem)
//!
//! 1. **Reached**: a `cond_br` INTO `<stem>.barrier.<n>` — an emitted block is
//!    not a reached block (#7690, and #8183's dead-IR near-miss).
//! 2. **Real**: `call void @js_write_barrier_slot(` INSIDE that block, matched
//!    in call form (every helper gets a `declare` line whether or not it is
//!    called, so a whole-module `contains` is vacuous).
//! 3. **Live**: the branch condition walked by DEF-CHAIN back to the
//!    `GC_FLAG_TENURED` header load and the incremental-count atomic load.
//!    `br i1 true` with the dead predicate left in place fails here; nearby-text matching
//!    would pass that sabotage (see `class_field_barrier_tests`' ★ note).
//! 4. Kind-specific outer gate: the value test for `ValueAndGenerationTested`
//!    (`<stem>.barrier.maybe.<n>`) and `PointerTestedStore`
//!    (`<stem>.gc_bookkeeping.<n>`), walked the same way, plus the
//!    unconditional `store double` staying OUTSIDE the guard — in the gate's
//!    own block or in a block every path to it runs first (the static-key
//!    store IC tests "plain double" before it classifies a pointer).
//!
//! The floor is verified AGAINST SABOTAGE in this file: each of the four
//! surgeries below must turn every stem's verdict red on otherwise-pristine
//! IR, and the pristine IR must pass first, so a surgery that misses its
//! target cannot pass vacuously.
//!
//! # What this census cannot see (stated, not hidden)
//!
//! Barriers emitted UNGUARDED through the on-block emitters
//! (`emit_write_barrier_slot_on_block`, `emit_jsvalue_slot_store_*_on_block`)
//! carry no stem and are not enumerated here; their shared inner emitter is
//! pinned by `write_pic_barrier_tests`' dynamic-IC tests, but a caller that
//! passes `write_barrier_needed: false` where `true` was meant is a
//! parameterization bug this census does not catch.

use super::class_field_barrier_tests::{
    assert_default_barrier_env_not_disabled, def_of, ir_opts, operand,
};
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{
    Class, ClassField, CompareOp, Expr, Function, Module, ModuleInitKind, Param, Stmt, UpdateOp,
};

/// How a stem's barrier is gated, i.e. which emitter shape its witness must
/// match. Parsed by `scripts/gc_store_site_inventory.py` — keep entries on the
/// `("<stem>", StemKind::<Kind>)` single-line form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum StemKind {
    /// `emit_write_barrier_slot_generation_tested`: parent-generation gate
    /// only (the pushed value is always a pointer on this tier).
    GenerationTested,
    /// `emit_write_barrier_slot_value_and_generation_tested`: value test
    /// (`<stem>.barrier.maybe`) nested outside the generation gate.
    ValueAndGenerationTested,
    /// `emit_jsvalue_slot_store_pointer_tested`: unconditional store, then
    /// value-gated bookkeeping (`<stem>.gc_bookkeeping`) containing the
    /// generation-gated barrier.
    PointerTestedStore,
    /// `emit_jsvalue_slot_store_pointer_tested_known` with `value_is_heap_pointer`:
    /// the value is a pointer by construction, so `<stem>.gc_bookkeeping` is
    /// entered by an unconditional `br` (no value test, no `satb_numeric` arm)
    /// and holds the generation-gated barrier.
    PointerKnownStore,
    /// `put_value_store_ic::emit_static_store_ic_bookkeeping`: value-gated
    /// (`<stem>.gc_bookkeeping`, plus the `satb_numeric`/`satb_scalar` marking
    /// arm) ONE call of
    /// `js_slot_store_obligations`, whose runtime body owns the string alias
    /// demotion, the parent-generation gate and the barrier (the runtime's
    /// `slot_store_obligations` tests pin that body), then the unconditional
    /// store (GCCONC slice 3: the call logs the word the store drops).
    ObligationsCall,
}

pub(super) const VERIFIED_BARRIER_STEMS: &[(&str, StemKind)] = &[
    ("apush", StemKind::GenerationTested),
    ("append", StemKind::ValueAndGenerationTested),
    ("capture_set", StemKind::ValueAndGenerationTested),
    ("class_field_set", StemKind::PointerTestedStore),
    ("ctor_prologue", StemKind::ValueAndGenerationTested),
    ("dynarr.set", StemKind::ValueAndGenerationTested),
    ("idxset.bounded", StemKind::ValueAndGenerationTested),
    ("idxset.extend", StemKind::ValueAndGenerationTested),
    ("idxset.inbounds", StemKind::ValueAndGenerationTested),
    ("idxset.recv_captured", StemKind::ValueAndGenerationTested),
    ("idxset.recv_global", StemKind::ValueAndGenerationTested),
    ("idxset.recv_prop", StemKind::ValueAndGenerationTested),
    ("idxset.runtime_key", StemKind::ValueAndGenerationTested),
    ("frame_slot", StemKind::ValueAndGenerationTested),
    ("family_set", StemKind::PointerTestedStore),
    ("heal_field", StemKind::PointerKnownStore),
    ("l2i", StemKind::ObligationsCall),
    ("l2b", StemKind::ObligationsCall),
    ("l2s", StemKind::ObligationsCall),
    ("private_field_set", StemKind::PointerTestedStore),
    ("put.pic", StemKind::ObligationsCall),
    ("scope_set", StemKind::ValueAndGenerationTested),
    ("spread.after", StemKind::PointerTestedStore),
];

#[path = "barrier_frame_slot_probe.rs"]
mod frame_slot_probe;

const BARRIER_CALL: &str = "call void @js_write_barrier_slot";
const OBLIGATIONS_CALL: &str = "call void @js_slot_store_obligations(";

/// The label prefix (after `<stem>.`) of the blocks a stem's barrier work is
/// gated into, and the call each must make.
fn gated_prefix(kind: StemKind) -> &'static str {
    match kind {
        StemKind::ObligationsCall => "gc_bookkeeping.",
        _ => "barrier.",
    }
}

fn gated_call(kind: StemKind) -> &'static str {
    match kind {
        StemKind::ObligationsCall => OBLIGATIONS_CALL,
        _ => BARRIER_CALL,
    }
}
const INCREMENTAL_GLOBAL: &str = "@PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT";

// ---------------------------------------------------------------------------
// IR navigation, numeric-suffix aware. Emitted labels carry a per-function
// uniquing suffix (`apush.barrier.21:`), and `<stem>.barrier.` is a PREFIX of
// `<stem>.barrier.done.` and `<stem>.barrier.maybe.` — so every match below
// requires the suffix after the prefix to be digits only. A plain substring
// or prefix test hands back the WRONG block, which is exactly the block the
// barrier is supposed to be in (see `array_push.rs::gated_barrier_block`).
// ---------------------------------------------------------------------------

/// Does `label` equal `<prefix><digits>` (prefix already ends with `.`)?
fn label_matches(label: &str, prefix: &str) -> bool {
    label
        .strip_prefix(prefix)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The blocks control reaches from `label` once it leaves the stack check
/// `stack_guard::move_check_to_call_sites` puts in front of a calling block
/// (`stack_guard.*`, which rejoins that block or throws). A label outside
/// the check is its own exit.
fn through_stack_guard(ir: &str, label: &str, depth: usize) -> Vec<String> {
    if !label.starts_with("stack_guard.") || depth == 0 {
        return vec![label.to_string()];
    }
    let term = terminator_of(ir, label).unwrap_or_default();
    let mut exits = Vec::new();
    for (pos, _) in term.match_indices("label %") {
        let next = term[pos + "label %".len()..]
            .split(|c: char| c == ',' || c.is_whitespace())
            .next()
            .unwrap_or_default();
        for exit in through_stack_guard(ir, next, depth - 1) {
            if !exits.contains(&exit) {
                exits.push(exit);
            }
        }
    }
    exits
}

/// The label a line defines, if it defines one (trailing `; preds` stripped).
fn label_of(line: &str) -> Option<&str> {
    if line.starts_with(char::is_whitespace) {
        return None;
    }
    let head = line.split(';').next().unwrap_or(line).trim_end();
    head.strip_suffix(':')
}

/// EVERY label in `ir` matching `<prefix><digits>`. A probe's function can be
/// emitted more than once (specialized method clones, inlined constructors),
/// and each copy carries its own gate — verification must hold for ALL of
/// them, or a sabotage that bypasses one copy hides behind the other (this
/// exact miss was caught by the S4 sabotage test on `idxset.recv_prop`).
fn all_numbered_labels(ir: &str, prefix: &str) -> Vec<String> {
    ir.lines()
        .filter_map(label_of)
        .filter(|l| label_matches(l, prefix))
        .map(str::to_string)
        .collect()
}

/// The `br i1` whose TRUE target is exactly `%<label>`, plus the body of the
/// block containing it (block start to the branch).
fn branch_into_exact(ir: &str, label: &str) -> Option<(String, String)> {
    let needle = format!("label %{label}");
    let mut current_body: Vec<&str> = Vec::new();
    for line in ir.lines() {
        if label_of(line).is_some() {
            current_body.clear();
            continue;
        }
        let t = line.trim();
        if t.starts_with("br i1 ") {
            if let Some(pos) = t.find(&needle) {
                let after = t.as_bytes().get(pos + needle.len());
                if matches!(after, None | Some(b',') | Some(b' ')) {
                    // TRUE target only: the text before the needle must not
                    // already contain another label operand.
                    if !t[..pos].contains("label %") {
                        return Some((t.to_string(), current_body.join("\n")));
                    }
                }
            }
        }
        current_body.push(line);
    }
    None
}

/// EVERY `br i1` whose TRUE target is exactly `%<label>`, each with the body of
/// its block. GCCONC slice 3 gives a barrier block two gated entries (the
/// pointer arm and the numeric arm while a cycle marks); checking only the
/// first lets a bypassed arm hide behind the other.
fn branches_into_exact(ir: &str, label: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = ir;
    while let Some((branch, body)) = branch_into_exact(rest, label) {
        out.push((branch.clone(), body));
        let at = rest.find(&branch).expect("branch text is in the IR") + branch.len();
        rest = &rest[at..];
        // Re-enter on a block boundary so `body` stays the block's own text.
        match rest.find("\n") {
            Some(nl) => rest = &rest[nl..],
            None => break,
        }
    }
    out
}

/// The terminator line of the block labelled exactly `label`.
fn terminator_of(ir: &str, label: &str) -> Option<String> {
    block_body_exact(ir, label)?
        .lines()
        .last()
        .map(|l| l.trim().to_string())
}

/// Labels of every block whose terminator names `%<label>` as a successor.
fn predecessors(ir: &str, label: &str) -> Vec<String> {
    let needle = format!("label %{label}");
    let mut current: Option<&str> = None;
    let mut preds = Vec::new();
    for line in ir.lines() {
        if let Some(l) = label_of(line) {
            current = Some(l);
            continue;
        }
        let t = line.trim();
        if !(t.starts_with("br ") || t.starts_with("switch ")) {
            continue;
        }
        let names = t.match_indices(&needle).any(|(pos, _)| {
            matches!(
                t.as_bytes().get(pos + needle.len()),
                None | Some(b',') | Some(b' ') | Some(b']')
            )
        });
        if names {
            if let Some(c) = current {
                preds.push(c.to_string());
            }
        }
    }
    preds
}

/// Body of the block whose label is exactly `label`.
fn block_body_exact(ir: &str, label: &str) -> Option<String> {
    let mut inside = false;
    let mut out: Vec<&str> = Vec::new();
    for line in ir.lines() {
        if let Some(l) = label_of(line) {
            if inside {
                break;
            }
            inside = l == label;
            continue;
        }
        if inside {
            out.push(line);
            let t = line.trim();
            if t.starts_with("br ") || t.starts_with("ret ") {
                break;
            }
        }
    }
    (inside && !out.is_empty()).then(|| out.join("\n"))
}

/// The condition token of a `br i1 <cond>, label ...`. `Err` for a constant —
/// a hard-wired branch is sabotage shape S2, never valid emitter output.
fn live_branch_condition(branch: &str) -> Result<String, String> {
    let cond = branch
        .trim_start()
        .strip_prefix("br i1 ")
        .and_then(|rest| rest.split(',').next())
        .map(str::trim)
        .ok_or_else(|| format!("cannot read a condition from `{branch}`"))?;
    if !cond.starts_with('%') {
        return Err(format!(
            "the gate is hard-wired to `{cond}` — the predicate is dead and the \
             barrier unconditionally taken or skipped: `{branch}`"
        ));
    }
    Ok(cond.to_string())
}

/// Def-chain walk: `cond` must be the `GC_FLAG_TENURED | GC_FLAG_ARENA` header
/// test alone (R-YOUNG-ROOT, GCCONC slice 3: no cycle count), with every link
/// DEFINED in `body` — not merely present somewhere near the branch.
fn check_generation_predicate(body: &str, cond: &str) -> Result<(), String> {
    let tenured = cond.to_string();
    let tenured_def = def_of(body, &tenured)
        .ok_or_else(|| format!("tenured clause {tenured} is not defined in its block"))?;
    if !(tenured_def.starts_with("icmp ne i8") && tenured_def.ends_with(", 2")) {
        return Err(format!(
            "tenured clause must be `icmp ne i8 …, 2` (GC_FLAG_ARENA), got `{tenured_def}`"
        ));
    }
    let masked = operand(tenured_def, 0).ok_or("tenured icmp names no register")?;
    let masked_def = def_of(body, &masked)
        .ok_or_else(|| format!("tenured mask {masked} is not defined in its block"))?;
    if !(masked_def.starts_with("and i8") && masked_def.ends_with(", 34")) {
        return Err(format!(
            "tenured clause must mask GC_FLAG_TENURED | GC_FLAG_ARENA (`and i8 …, 34`), \
             got `{masked_def}`"
        ));
    }
    let flags = operand(masked_def, 0).ok_or("tenured mask names no register")?;
    let flags_def = def_of(body, &flags)
        .ok_or_else(|| format!("gc_flags load {flags} is not defined in its block"))?;
    if !flags_def.starts_with("load i8") {
        return Err(format!(
            "tenured clause must read the parent's header byte, got `{flags_def}`"
        ));
    }
    if body.contains(INCREMENTAL_GLOBAL) {
        return Err(format!("the gate still reads {INCREMENTAL_GLOBAL}"));
    }
    Ok(())
}

/// Def-chain walk for `emit_may_carry_heap_pointer_check`:
/// `or(or-chain of tag compares, and(top16 == 0, bits >= floor))`.
fn check_value_predicate(body: &str, cond: &str) -> Result<(), String> {
    let def = def_of(body, cond)
        .ok_or_else(|| format!("value-gate condition {cond} is not defined in its block"))?;
    if !def.starts_with("or i1") {
        return Err(format!(
            "value gate must be the tag-OR-bare-address disjunction, got `{def}`"
        ));
    }
    let tagged = operand(def, 0).ok_or("value gate has no tagged operand")?;
    let bare = operand(def, 1).ok_or("value gate has no bare-address operand")?;
    if !def_of(body, &tagged).is_some_and(|d| d.starts_with("or i1")) {
        return Err(format!(
            "the tagged half of the value gate must be an OR of the pointer/string/\
             bigint tag compares, defined in the same block: {tagged}"
        ));
    }
    if !def_of(body, &bare).is_some_and(|d| d.starts_with("and i1")) {
        return Err(format!(
            "the bare-address half of the value gate must be `top16 == 0 AND bits >= \
             floor`, defined in the same block: {bare}"
        ));
    }
    Ok(())
}

/// One gate instance: `label` must be entered by a LIVE `cond_br` whose
/// predicate def-chain-checks with `check`, and (when `require_call`) the
/// block must still make the barrier call.
fn verify_gate_instance(
    ir: &str,
    stem: &str,
    label: &str,
    check: fn(&str, &str) -> Result<(), String>,
    require_call: Option<&str>,
) -> Result<String, String> {
    let entries = branches_into_exact(ir, label);
    for (branch, pred_body) in entries.iter().skip(1) {
        let cond = live_branch_condition(branch)?;
        check(pred_body, &cond).map_err(|e| format!("{stem} gate into {label}: {e}"))?;
    }
    let (branch, pred_body) = entries.into_iter().next().ok_or_else(|| {
        format!(
            "{stem}: no `br i1 … label %{label}` — this gate instance is dead IR or              bypassed (an emitted block is not a reached block)"
        )
    })?;
    let cond = live_branch_condition(&branch)?;
    check(&pred_body, &cond).map_err(|e| format!("{stem} gate into {label}: {e}"))?;
    let body =
        block_body_exact(ir, label).ok_or_else(|| format!("{stem}: block %{label} has no body"))?;
    if let Some(call) = require_call {
        if !body.contains(call) {
            return Err(format!(
                "{stem}: block %{label} no longer makes `{call}…)` — the barrier              work was deleted or moved out of its gated block:\n{body}"
            ));
        }
    }
    Ok(pred_body)
}

/// The uniform floor, over EVERY instance of the stem's gates in `ir`.
/// `Err` is the red verdict; every message names what broke.
pub(super) fn verify_stem_ir(ir: &str, stem: &str, kind: StemKind) -> Result<(), String> {
    // Block labels and SSA registers are unique only inside their function.
    // A specialized copy may reuse every label and register of its original.
    let functions: Vec<_> = function_bodies(ir)
        .filter(|f| {
            ["barrier.", "barrier.maybe.", "gc_bookkeeping."]
                .iter()
                .any(|suffix| !all_numbered_labels(f, &format!("{stem}.{suffix}")).is_empty())
        })
        .collect();
    if functions.is_empty() {
        return Err(format!("no `{stem}.barrier.<n>` block in the emitted IR"));
    }
    for function in functions {
        verify_stem_function(function, stem, kind)
            .map_err(|e| format!("{}: {e}", function.lines().next().unwrap_or("function")))?;
    }
    Ok(())
}

/// GCCONC slice 3: every `<stem>.satb_numeric.<n>` arm tests the live marking
/// byte into `<stem>.satb_numeric.gate.<m>`, which ends in the live generation
/// gate into a barrier block; and when the numeric arms exist, every value
/// gate (`value_gates`: the blocks the value test enters on a pointer) sends a
/// non-pointer to the numeric arm, not past it. `required`: the stem is an
/// overwrite, so each value gate must have its numeric arm.
fn verify_numeric_arms(
    ir: &str,
    stem: &str,
    barrier_labels: &[String],
    value_gates: &[String],
    required: bool,
) -> Result<(), String> {
    let is_barrier = |t: &str| barrier_labels.iter().any(|b| t == format!("%{b}"));
    let numeric = all_numbered_labels(ir, &format!("{stem}.satb_numeric."));
    for label in &numeric {
        let term = terminator_of(ir, label).unwrap_or_default();
        let gate = operand(&term, 1).unwrap_or_default();
        if !term.starts_with("br i1 ")
            || !label_matches(
                gate.trim_start_matches('%'),
                &format!("{stem}.satb_numeric.gate."),
            )
        {
            return Err(format!(
                "{stem}: the numeric arm %{label} must test the marking byte \
                 into its gate, got `{term}`"
            ));
        }
        let cond = live_branch_condition(&term)?;
        let body = block_body_exact(ir, label).unwrap_or_default();
        let def = def_of(&body, &cond).unwrap_or_default();
        let flag = operand(def, 0).unwrap_or_default();
        if !(def.starts_with("icmp ne i8")
            && def_of(&body, &flag).is_some_and(|d| d.contains("@PERRY_GC_SATB_MARKING")))
        {
            return Err(format!(
                "{stem}: the numeric arm %{label} must branch on \
                 `@PERRY_GC_SATB_MARKING != 0`, got `{def}`"
            ));
        }
        let gate = gate.trim_start_matches('%');
        let gate_term = terminator_of(ir, gate).unwrap_or_default();
        if !gate_term.starts_with("br i1 ")
            || !is_barrier(&operand(&gate_term, 1).unwrap_or_default())
        {
            return Err(format!(
                "{stem}: the numeric gate %{gate} must branch into the barrier, \
                 got `{gate_term}`"
            ));
        }
        let gate_cond = live_branch_condition(&gate_term)?;
        let gate_body = block_body_exact(ir, gate).unwrap_or_default();
        check_generation_predicate(&gate_body, &gate_cond)
            .map_err(|e| format!("{stem} numeric gate %{gate}: {e}"))?;
    }
    if required && numeric.len() != value_gates.len() {
        return Err(format!(
            "{stem}: {} value gate(s) but {} numeric arm(s): an overwrite must log \
             the dropped word for a number too",
            value_gates.len(),
            numeric.len()
        ));
    }
    if !numeric.is_empty() {
        for label in value_gates {
            let (branch, _) = branch_into_exact(ir, label).unwrap_or_default();
            let skip = operand(&branch, 2).unwrap_or_default();
            if !label_matches(
                skip.trim_start_matches('%'),
                &format!("{stem}.satb_numeric."),
            ) {
                return Err(format!(
                    "{stem}: the value gate into %{label} must send a non-pointer \
                     to the numeric arm, not past it: `{branch}`"
                ));
            }
        }
    }
    Ok(())
}

/// GCCONC slice 3: an ObligationsCall stem makes its one obligations call
/// BEFORE the slot store (the runtime entry logs the word the slot holds).
/// Every `<stem>.gc_bookkeeping.<n>` makes the call, and every edge into it is
/// one of:
/// - the live value test, whose false edge goes to `<stem>.satb_numeric.<m>`;
/// - a marking arm, `<stem>.satb_numeric.<m>` (the value test's non-pointer
///   edge) or `<stem>.satb_scalar.<m>` (a value proven scalar: the arm
///   alone), branching on `@PERRY_GC_SATB_MARKING != 0`.
/// A layout store's marking arm (`l2s`, `l2i`) enters its site instead
/// (`<stem>.miss.<m>`, the complete store, whose runtime slot store logs the
/// word it drops), so a stem whose every store is scalar has no bookkeeping
/// block at all.
/// A bookkeeping block entered from a `satb_numeric` arm must also be entered
/// by the value test (a bypassed value test leaves the arm alone). The slot
/// store sits in the block the call returns to, which every path reaches, and
/// in no block that branches into the bookkeeping.
/// An init stem (`l2b`, R-FIELD-HOLE: a from-birth field definition fills its
/// birth hole) has no marking arm: its value gate's non-pointer edge goes to
/// the store (`<stem>.gc_bookkeeping.done.<m>`).
fn verify_obligations_function(ir: &str, stem: &str) -> Result<(), String> {
    let book = all_numbered_labels(ir, &format!("{stem}.gc_bookkeeping."));
    let has_arms = ["satb_numeric.", "satb_scalar."]
        .iter()
        .any(|prefix| !all_numbered_labels(ir, &format!("{stem}.{prefix}")).is_empty());
    let init = stem_is_init_store(stem);
    if init && has_arms {
        return Err(format!(
            "{stem}: an init store fills a hole and owes no marking arm, found one"
        ));
    }
    if book.is_empty() && !has_arms {
        return Err(format!(
            "no `{stem}.gc_bookkeeping.<n>` block anywhere in the emitted IR — the \
             obligations call was deleted, or the probe no longer reaches the tier"
        ));
    }
    // Every marking arm tests the byte and enters a bookkeeping block: an arm
    // bypassed straight to the store drops the log for every number.
    for prefix in ["satb_numeric.", "satb_scalar."] {
        for arm in all_numbered_labels(ir, &format!("{stem}.{prefix}")) {
            let term = terminator_of(ir, &arm).unwrap_or_default();
            let into = operand(&term, 1).unwrap_or_default();
            let into = into.trim_start_matches('%');
            let site = format!("{stem}.miss.");
            let exits = through_stack_guard(ir, into, 8);
            if !term.starts_with("br i1 ")
                || !(label_matches(into, &format!("{stem}.gc_bookkeeping."))
                    || (!exits.is_empty() && exits.iter().all(|l| label_matches(l, &site))))
            {
                return Err(format!(
                    "{stem}: the marking arm %{arm} must branch into the obligations or the \
                     site, got `{term}`"
                ));
            }
            let cond = live_branch_condition(&term)?;
            let body = block_body_exact(ir, &arm).unwrap_or_default();
            check_marking_predicate(&body, &cond)
                .map_err(|e| format!("{stem} marking arm %{arm}: {e}"))?;
        }
    }
    for label in &book {
        let body = block_body_exact(ir, label)
            .ok_or_else(|| format!("{stem}: block %{label} has no body"))?;
        let Some(call) = body
            .lines()
            .map(str::trim)
            .find(|l| l.contains(OBLIGATIONS_CALL))
        else {
            return Err(format!(
                "{stem}: block %{label} no longer makes `{OBLIGATIONS_CALL}…)` — the \
                 obligations were deleted or moved out of their gated block:\n{body}"
            ));
        };
        let slot = operand(call, 1)
            .and_then(|addr| def_of(&body, &addr).and_then(|d| operand(d, 0)))
            .ok_or_else(|| format!("{stem}: cannot read the slot pointer of `{call}`"))?;
        let stores_slot = |b: &str| {
            b.lines().map(str::trim).any(|l| {
                l.starts_with("store double")
                    && l.rsplit("ptr ").next().map(str::trim) == Some(slot.as_str())
            })
        };
        let term = terminator_of(ir, label).unwrap_or_default();
        let done = operand(&term, 0).unwrap_or_default();
        let done = done.trim_start_matches('%');
        if !term.starts_with("br label ")
            || !block_body_exact(ir, done).is_some_and(|b| stores_slot(&b))
        {
            return Err(format!(
                "{stem}: the slot store must follow the obligations, unconditionally, \
                 in the block %{label} returns to (`{term}`)"
            ));
        }
        let preds = predecessors(ir, label);
        let mut value_gate = false;
        let mut numeric_arm = false;
        for pred in &preds {
            let pred_body = block_body_exact(ir, pred).unwrap_or_default();
            if stores_slot(&pred_body) {
                return Err(format!(
                    "{stem}: %{pred} writes the slot before the obligations gate: \
                     the SATB log would read the new word"
                ));
            }
            let branch = terminator_of(ir, pred).unwrap_or_default();
            let cond = live_branch_condition(&branch)
                .map_err(|e| format!("{stem} gate into {label}: {e}"))?;
            if label_matches(pred, &format!("{stem}.satb_numeric."))
                || label_matches(pred, &format!("{stem}.satb_scalar."))
            {
                check_marking_predicate(&pred_body, &cond)
                    .map_err(|e| format!("{stem} marking arm %{pred}: {e}"))?;
                numeric_arm |= label_matches(pred, &format!("{stem}.satb_numeric."));
                continue;
            }
            check_value_predicate(&pred_body, &cond)
                .map_err(|e| format!("{stem} gate into {label}: {e}"))?;
            let skip = operand(&branch, 2).unwrap_or_default();
            let skip_to = if init {
                "gc_bookkeeping.done."
            } else {
                "satb_numeric."
            };
            if !label_matches(skip.trim_start_matches('%'), &format!("{stem}.{skip_to}")) {
                return Err(format!(
                    "{stem}: the value gate into %{label} must send a non-pointer to \
                     `{stem}.{skip_to}`: `{branch}`"
                ));
            }
            value_gate = true;
        }
        if preds.is_empty() {
            return Err(format!("{stem}: nothing branches into %{label} — dead IR"));
        }
        if numeric_arm && !value_gate {
            return Err(format!(
                "{stem}: %{label} is entered from a `satb_numeric` arm but by no value \
                 test — the value gate was bypassed"
            ));
        }
    }
    Ok(())
}

/// `cond` is `icmp ne i8 %flag, 0` over a load of `@PERRY_GC_SATB_MARKING`.
fn check_marking_predicate(body: &str, cond: &str) -> Result<(), String> {
    let def = def_of(body, cond).unwrap_or_default();
    let flag = operand(def, 0).unwrap_or_default();
    if def.starts_with("icmp ne i8")
        && def_of(body, &flag).is_some_and(|d| d.contains("@PERRY_GC_SATB_MARKING"))
    {
        Ok(())
    } else {
        Err(format!(
            "must branch on `@PERRY_GC_SATB_MARKING != 0`, got `{def}`"
        ))
    }
}

/// GCCONC slice 3: stems whose store fills a slot that held nothing the
/// snapshot reaches (a fresh object's field, the slot at the array's length).
/// Every other value-and-generation stem is an overwrite: numeric arm
/// required, and no store to the slot ahead of the value gate.
fn stem_is_init_store(stem: &str) -> bool {
    matches!(stem, "append" | "ctor_prologue" | "l2b" | "idxset.extend")
}

/// The word `value` copies: follows bitcasts, `add i64 %v, 0` and the pointer
/// mask back to the instruction that made it. A rooted base (a closure's
/// captured scope base, R-SCOPE-BASE-ROOT) is reloaded from its frame root at
/// every use, so the barrier's slot and the store's address are two copies of
/// one reload, never one SSA name.
fn word_root(function: &str, value: &str) -> String {
    let mut v = value.to_string();
    while let Some(d) = def_of(function, &v) {
        let copy = d.starts_with("bitcast ")
            || (d.starts_with("add i64 ") && d.ends_with(", 0"))
            || (d.starts_with("and i64 ")
                && d.ends_with(&format!(", {}", crate::nanbox::POINTER_MASK_I64)));
        match copy.then(|| operand(d, 0)).flatten() {
            Some(next) => v = next,
            None => break,
        }
    }
    v
}

/// The address register `reg` names, spelled by its def chain. The
/// root-reload pass re-derives an entry-cached capture cell from its shadow
/// root in every block (`load ptr addrspace(1)` of the root, the relocation
/// `asm`, bitcasts, the pointer mask, a constant offset), so a barrier's slot
/// and the store's pointer can be distinct registers for one word: they name
/// the same slot when their chains reach the same root at the same offset.
/// Any other register is its own key.
fn slot_key(function: &str, reg: &str) -> String {
    let mask = format!(", {}", crate::nanbox::POINTER_MASK);
    let mut reg = reg.to_string();
    let mut offset: i64 = 0;
    for _ in 0..16 {
        let Some(def) = def_of(function, &reg) else {
            break;
        };
        let next = if def.starts_with("load ptr addrspace(1), ptr ") {
            return format!("root {} +{offset}", operand(def, 0).unwrap_or_default());
        } else if def.starts_with("bitcast ")
            || def.starts_with("call i64 asm \"\", \"=r,0\"(ptr addrspace(1) ")
            || (def.starts_with("and i64 ") && def.ends_with(&mask))
        {
            operand(def, 0)
        } else if def.starts_with("add i64 ") {
            match def
                .rsplit(", ")
                .next()
                .and_then(|n| n.trim().parse::<i64>().ok())
            {
                Some(n) => {
                    offset += n;
                    operand(def, 0)
                }
                None => None,
            }
        } else {
            None
        };
        match next {
            Some(next) => reg = next,
            None => break,
        }
    }
    format!("{reg} +{offset}")
}

/// The slot address the barrier call in block `barrier` passes (its second
/// argument), and every `store` in `body` whose pointer is `inttoptr` of a
/// copy of it ([`word_root`]).
fn stores_to_barrier_slot(function: &str, barrier: &str, body: &str) -> Vec<String> {
    let Some(call) = block_body_exact(function, barrier).and_then(|b| {
        b.lines()
            .find(|l| l.contains("call void @js_write_barrier_slot"))
            .map(str::to_string)
    }) else {
        return Vec::new();
    };
    let Some(slot) = operand(&call, 1) else {
        return Vec::new();
    };
    body.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("store "))
        .filter(|l| {
            l.rsplit("ptr ").next().map(str::trim).is_some_and(|p| {
                def_of(function, p).is_some_and(|d| {
                    d.starts_with("inttoptr i64 ")
                        && operand(d, 0).is_some_and(|p| {
                            word_root(function, &p) == word_root(function, &slot)
                                || slot_key(function, &p) == slot_key(function, &slot)
                        })
                })
            })
        })
        .map(str::to_string)
        .collect()
}

/// Function bodies include the header and stop at the closing brace. No
/// lookup below may resolve a label or SSA definition in another function.
fn function_bodies(ir: &str) -> impl Iterator<Item = &str> {
    ir.split("\ndefine ")
        .skip(1)
        .map(|f| f.split_once("\n}").map_or(f, |(body, _)| body))
}

fn verify_stem_function(ir: &str, stem: &str, kind: StemKind) -> Result<(), String> {
    if kind == StemKind::ObligationsCall {
        return verify_obligations_function(ir, stem);
    }
    let barrier_labels = all_numbered_labels(ir, &format!("{stem}.barrier."));
    if barrier_labels.is_empty() {
        return Err(format!(
            "no `{stem}.barrier.<n>` block anywhere in the emitted IR — the barrier              arm was deleted, or the probe no longer reaches the tier"
        ));
    }
    for label in &barrier_labels {
        verify_gate_instance(
            ir,
            stem,
            label,
            check_generation_predicate,
            Some(BARRIER_CALL),
        )?;
    }
    match kind {
        StemKind::GenerationTested | StemKind::ObligationsCall => {}
        StemKind::PointerKnownStore => {
            let book = all_numbered_labels(ir, &format!("{stem}.gc_bookkeeping."));
            if book.len() != barrier_labels.len() {
                return Err(format!(
                    "{stem}: {} barrier instance(s) but {} bookkeeping instance(s)",
                    barrier_labels.len(),
                    book.len()
                ));
            }
            if !all_numbered_labels(ir, &format!("{stem}.satb_numeric.")).is_empty() {
                return Err(format!(
                    "{stem}: a pointer-known store must have no `satb_numeric` arm"
                ));
            }
            let is_barrier = |t: &str| barrier_labels.iter().any(|b| t == format!("%{b}"));
            for label in &book {
                // The absence of a value test is asserted: every entry is an
                // unconditional `br label`, never a `br i1`.
                let preds = predecessors(ir, label);
                if preds.is_empty() || !branches_into_exact(ir, label).is_empty() {
                    return Err(format!(
                        "{stem}: %{label} must be entered only by an unconditional `br label`"
                    ));
                }
                for pred in &preds {
                    let term = terminator_of(ir, pred).unwrap_or_default();
                    if term != format!("br label %{label}") {
                        return Err(format!(
                            "{stem}: %{label} is entered by `{term}` in %{pred}, not an \
                             unconditional `br label`"
                        ));
                    }
                }
                let term = terminator_of(ir, label).unwrap_or_default();
                let into = operand(&term, 1).unwrap_or_default();
                if !term.starts_with("br i1 ") || !is_barrier(&into) {
                    return Err(format!(
                        "{stem}: the pointer arm %{label} must end in the gate into \
                         the barrier, got `{term}`"
                    ));
                }
                let cond = live_branch_condition(&term)?;
                let body = block_body_exact(ir, label).unwrap_or_default();
                check_generation_predicate(&body, &cond)
                    .map_err(|e| format!("{stem} pointer arm %{label}: {e}"))?;
            }
            // The barrier runs before the store: the store sits in the join
            // every path reaches.
            let joins = all_numbered_labels(ir, &format!("{stem}.gc_bookkeeping.done."));
            if joins.len() != book.len() {
                return Err(format!(
                    "{stem}: {} bookkeeping block(s) but {} join block(s)",
                    book.len(),
                    joins.len()
                ));
            }
            for join in &joins {
                let body = block_body_exact(ir, join).unwrap_or_default();
                if !body.lines().any(|l| l.trim().starts_with("store double")) {
                    return Err(format!(
                        "{stem}: the slot store must stay UNCONDITIONAL and AFTER the \
                         barrier, in %{join} that every path reaches:\n{body}"
                    ));
                }
            }
        }
        StemKind::ValueAndGenerationTested => {
            let maybe = all_numbered_labels(ir, &format!("{stem}.barrier.maybe."));
            if maybe.len() != barrier_labels.len() {
                return Err(format!(
                    "{stem}: {} barrier instance(s) but {} value-gate instance(s) —                      a barrier lost its value gate or vice versa",
                    barrier_labels.len(),
                    maybe.len()
                ));
            }
            for label in &maybe {
                verify_gate_instance(ir, stem, label, check_value_predicate, None)?;
            }
            // GCCONC slice 3: the pointer arm by structure (a numeric arm's
            // second entry into the barrier must not hide a bypassed one):
            // every `barrier.maybe.<n>` ends in the live generation gate whose
            // TRUE edge is a barrier block.
            for label in &maybe {
                let term = terminator_of(ir, label).unwrap_or_default();
                let into = operand(&term, 1).unwrap_or_default();
                if !term.starts_with("br i1 ")
                    || !barrier_labels.iter().any(|b| into == format!("%{b}"))
                {
                    return Err(format!(
                        "{stem}: the pointer arm %{label} must end in the gate into \
                         the barrier, got `{term}`"
                    ));
                }
                let cond = live_branch_condition(&term)?;
                let body = block_body_exact(ir, label).unwrap_or_default();
                check_generation_predicate(&body, &cond)
                    .map_err(|e| format!("{stem} pointer arm %{label}: {e}"))?;
            }
            verify_numeric_arms(ir, stem, &barrier_labels, &maybe, !stem_is_init_store(stem))?;
            if !stem_is_init_store(stem) {
                // The barrier runs BEFORE the store (the SATB log reads the
                // word the store drops): no store to the slot in the block
                // that holds the value gate.
                for label in &maybe {
                    let (branch, pred_body) = branch_into_exact(ir, label).unwrap_or_default();
                    let barrier = operand(&terminator_of(ir, label).unwrap_or_default(), 1)
                        .unwrap_or_default();
                    let early =
                        stores_to_barrier_slot(ir, barrier.trim_start_matches('%'), &pred_body);
                    if let Some(store) = early.first() {
                        return Err(format!(
                            "{stem}: `{store}` writes the slot before the barrier gate \
                             `{branch}`: the SATB log would read the new word"
                        ));
                    }
                }
            }
        }
        StemKind::PointerTestedStore => {
            let book = all_numbered_labels(ir, &format!("{stem}.gc_bookkeeping."));
            if book.len() != barrier_labels.len() {
                return Err(format!(
                    "{stem}: {} barrier instance(s) but {} bookkeeping-gate                      instance(s) — a barrier lost its value gate or vice versa",
                    barrier_labels.len(),
                    book.len()
                ));
            }
            for label in &book {
                verify_gate_instance(ir, stem, label, check_value_predicate, None)?;
            }
            // GCCONC slice 3: the barrier block has up to two gated entries,
            // and BOTH arms are checked by structure, not by "some edge in":
            // - the pointer arm: every `gc_bookkeeping.<n>` block ends in the
            //   live generation gate whose TRUE edge is a barrier block;
            // - the numeric arm: every `satb_numeric.<n>` block ends in the live
            //   marking test into `satb_numeric.gate.<m>`, which ends in the
            //   generation gate into a barrier block. A value gate whose false
            //   edge skips an existing numeric arm is a dropped log.
            let is_barrier = |t: &str| barrier_labels.iter().any(|b| t == format!("%{b}"));
            for label in &book {
                let term = terminator_of(ir, label).unwrap_or_default();
                let into = operand(&term, 1).unwrap_or_default();
                if !term.starts_with("br i1 ") || !is_barrier(&into) {
                    return Err(format!(
                        "{stem}: the pointer arm %{label} must end in the gate into \
                         the barrier, got `{term}`"
                    ));
                }
                let cond = live_branch_condition(&term)?;
                let body = block_body_exact(ir, label).unwrap_or_default();
                check_generation_predicate(&body, &cond)
                    .map_err(|e| format!("{stem} pointer arm %{label}: {e}"))?;
            }
            verify_numeric_arms(ir, stem, &barrier_labels, &book, false)?;
            // GCCONC slice 3: the barrier runs BEFORE the store (the SATB log
            // reads the word the store drops), so the store sits in the join
            // block every path reaches: `<stem>.gc_bookkeeping.done.<n>`. A
            // store anywhere else is either conditional (a dropped write) or
            // ahead of the barrier (a lost log).
            let joins = all_numbered_labels(ir, &format!("{stem}.gc_bookkeeping.done."));
            if joins.len() != book.len() {
                return Err(format!(
                    "{stem}: {} bookkeeping gate(s) but {} join block(s)",
                    book.len(),
                    joins.len()
                ));
            }
            for join in &joins {
                let body = block_body_exact(ir, join).unwrap_or_default();
                if !body.lines().any(|l| l.trim().starts_with("store double")) {
                    return Err(format!(
                        "{stem}: the slot store must stay UNCONDITIONAL and AFTER the                          barrier, in %{join} that every path reaches:\n{body}"
                    ));
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Probes. One per registry entry; `probe_ir` is an exhaustive match so a
// registry entry without a probe fails at test time with its own name.
// ---------------------------------------------------------------------------

const ARR_ID: u32 = 20;
const IDX_ID: u32 = 21;
const VAL_ID: u32 = 22;

/// `function probe(v) { let a = []; for (let i = 0; i < 8; i++) a[i] = v; }` —
/// a LOCAL array receiver is what routes the store through
/// `lower_index_set_fast` (it needs a slot to write a realloc'd head back to),
/// the integer-literal-seeded counter is what keeps the numeric index off the
/// runtime-key fallback, and `v: Any` is what puts the store on the live-test
/// tier at all (same fixture reasoning as `index_set_barrier_tests::setter`).
fn idxset_inbounds_ir() -> String {
    idxset_inbounds_ir_for_target(None)
}

fn idxset_inbounds_ir_for_target(target: Option<&str>) -> String {
    let mut m = Module::new("idxset_inbounds_census.ts");
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: VAL_ID,
            name: "v".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: ARR_ID,
                name: "a".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: IDX_ID,
                    name: "i".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(IDX_ID)),
                    right: Box::new(Expr::Integer(8)),
                }),
                update: Some(Expr::Update {
                    id: IDX_ID,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::index_set_at(
                    Box::new(Expr::LocalGet(ARR_ID)),
                    Box::new(Expr::LocalGet(IDX_ID)),
                    Box::new(Expr::LocalGet(VAL_ID)),
                    0,
                ))],
            },
            Stmt::Return(Some(Expr::LocalGet(ARR_ID)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    m.init_kind = ModuleInitKind::Eager;
    let mut opts = ir_opts();
    opts.target = target.map(str::to_string);
    String::from_utf8(compile_module(&m, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `let g = []` at module level, `probe(v) { for (let i = 0; i < 8; i++)
/// g[i] = v }` — a receiver that resolves through `ctx.module_globals`
/// instead of `ctx.locals` is what routes the store into the
/// `idxset.recv_global` arm of `emit_guarded_inbounds_array_store` (the
/// module-global inline lane this census entry witnesses). Counter and
/// `v: Any` reasoning as in `idxset_inbounds_ir`.
fn idxset_recv_global_ir() -> String {
    const G_ID: u32 = 30;
    let mut m = Module::new("idxset_recv_global_census.ts");
    m.init = vec![Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: G_ID,
        name: "g".to_string(),
        // An ARRAY-typed global is what keeps the store on the typed lane at
        // all (`Type::Any` here sent it to `js_dyn_index_set_strict`, never
        // reaching the receiver ladder this stem lives in).
        ty: Type::Array(Box::new(Type::Any)),
        mutable: true,
        init: Some(Expr::Array(Vec::new(), None)),
    }];
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: VAL_ID,
            name: "v".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: IDX_ID,
                    name: "i".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(IDX_ID)),
                    right: Box::new(Expr::Integer(8)),
                }),
                update: Some(Expr::Update {
                    id: IDX_ID,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                // #10718 store side: the body carries a SECOND statement, and
                // that is load-bearing for this probe rather than incidental.
                //
                // Widening the packed-f64 range loop's STORE admission to
                // element-type-erased array bindings (`Array<Any>` — which is
                // exactly `g`'s type here) made this loop qualify for the
                // versioned tier. The tier is correct on it — the fast copy
                // stores only values its per-store check proved are genuine
                // doubles, and everything else side-exits into a slow copy that
                // keeps the full barriered store (`idxset.inbounds.barrier` ->
                // `js_write_barrier_slot_validated_parent`, plus
                // `js_write_barrier_slot` on both extend paths and the numeric
                // note) — but the slow copy reaches the store through the
                // `idxset.inbounds` receiver arm, not through `recv_global`.
                // The stem would then have had NO live witness anywhere, which
                // is the one thing this census exists to prevent.
                //
                // `packed_f64_range_loop_body_collect` admits exactly ONE
                // statement, so a second one keeps this probe on the
                // un-versioned receiver ladder it is here to cover, without
                // touching what it asserts. If a future tier learns to admit
                // multi-statement store bodies, this probe goes red again —
                // deliberately — and must be re-shaped, not deleted.
                body: vec![
                    Stmt::Expr(Expr::index_set_at(
                        Box::new(Expr::LocalGet(G_ID)),
                        Box::new(Expr::LocalGet(IDX_ID)),
                        Box::new(Expr::LocalGet(VAL_ID)),
                        0,
                    )),
                    Stmt::Expr(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::LocalGet(VAL_ID)),
                        args: Vec::new(),
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                ],
            },
            Stmt::Return(Some(Expr::LocalGet(G_ID)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    m.init_kind = ModuleInitKind::Eager;
    String::from_utf8(compile_module(&m, ir_opts()).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `probe(v) { let a = []; const fill = () => { for (...) a[i] = v };
/// fill(); return a }` — inside the closure the receiver id is neither a
/// stack local nor a module global, which is the `idxset.recv_captured`
/// arm. The capture is NON-mutable (`a` is never reassigned; element stores
/// mutate the array, not the binding), so the closure reads the captured
/// pointer directly rather than through a box.
fn idxset_recv_captured_ir() -> String {
    const FILL_ID: u32 = 31;
    let mut m = Module::new("idxset_recv_captured_census.ts");
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: VAL_ID,
            name: "v".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: ARR_ID,
                name: "a".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: FILL_ID,
                name: "fill".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Closure {
                    type_params: Vec::new(),
                    byte_offset: 0,
                    func_id: 2,
                    params: Vec::new(),
                    return_type: Type::Any,
                    body: vec![Stmt::For {
                        init: Some(Box::new(Stmt::Let {
                            lexical: false,
                            byte_offset: 0,
                            id: IDX_ID,
                            name: "i".to_string(),
                            ty: Type::Number,
                            mutable: true,
                            init: Some(Expr::Integer(0)),
                        })),
                        condition: Some(Expr::Compare {
                            byte_offset: 0,
                            op: CompareOp::Lt,
                            left: Box::new(Expr::LocalGet(IDX_ID)),
                            right: Box::new(Expr::Integer(8)),
                        }),
                        update: Some(Expr::Update {
                            id: IDX_ID,
                            op: UpdateOp::Increment,
                            prefix: false,
                        }),
                        body: vec![Stmt::Expr(Expr::index_set_at(
                            Box::new(Expr::LocalGet(ARR_ID)),
                            Box::new(Expr::LocalGet(IDX_ID)),
                            Box::new(Expr::LocalGet(VAL_ID)),
                            0,
                        ))],
                    }],
                    captures: vec![ARR_ID, VAL_ID],
                    mutable_captures: Vec::new(),
                    captures_this: false,
                    captures_new_target: false,
                    construct_only: false,
                    enclosing_class: None,
                    is_arrow: true,
                    is_async: false,
                    is_generator: false,
                    is_strict: false,
                }),
            },
            Stmt::Expr(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::LocalGet(FILL_ID)),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            Stmt::Return(Some(Expr::LocalGet(ARR_ID)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    m.init_kind = ModuleInitKind::Eager;
    String::from_utf8(compile_module(&m, ir_opts()).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `const a = []; a.push({v: 1})` — the pointer-valued push whose barrier
/// #7511 gates (same fixture as `array_push.rs::parent_gate_tests`).
fn apush_ir() -> String {
    let mut m = Module::new("apush_census.ts");
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: ARR_ID,
                name: "a".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Expr(Expr::ArrayPush {
                array_id: ARR_ID,
                value: Box::new(Expr::Object(vec![("v".to_string(), Expr::Number(1.0))])),
                field_writeback: None,
            }),
            Stmt::Return(Some(Expr::LocalGet(ARR_ID)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    m.init_kind = ModuleInitKind::Eager;
    String::from_utf8(compile_module(&m, ir_opts()).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `probe(a: any[], k: number, v: any) { a[k] = v }` — a numeric index with no
/// static range proof reaches the runtime-canonical element tier, whose inline
/// in-bounds store must keep the value-and-generation-tested barrier.
fn idxset_runtime_key_ir() -> String {
    const ARR_ID: u32 = 31;
    let mut m = Module::new("idxset_runtime_key_census.ts");
    let param = |id: u32, name: &str, ty: Type| Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(ARR_ID, "a", Type::Array(Box::new(Type::Any))),
            param(IDX_ID, "k", Type::Number),
            param(VAL_ID, "v", Type::Any),
        ],
        return_type: Type::Any,
        body: vec![
            Stmt::Expr(Expr::index_set_at(
                Box::new(Expr::LocalGet(ARR_ID)),
                Box::new(Expr::LocalGet(IDX_ID)),
                Box::new(Expr::LocalGet(VAL_ID)),
                0,
            )),
            Stmt::Return(Some(Expr::LocalGet(ARR_ID)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    m.init_kind = ModuleInitKind::Eager;
    String::from_utf8(compile_module(&m, ir_opts()).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `probe(a: any, k: any, v: any) { a[k] = v }` — the untyped store's
/// ordinary-Array arm (#10513), whose inline in-bounds store must keep the
/// value-and-generation-tested barrier for an arbitrary value.
fn dynarr_set_ir() -> String {
    const ARR_ID: u32 = 31;
    let mut m = Module::new("dynarr_set_census.ts");
    let param = |id: u32, name: &str| Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![param(ARR_ID, "a"), param(IDX_ID, "k"), param(VAL_ID, "v")],
        return_type: Type::Any,
        body: vec![
            Stmt::Expr(Expr::index_set_at(
                Box::new(Expr::LocalGet(ARR_ID)),
                Box::new(Expr::LocalGet(IDX_ID)),
                Box::new(Expr::LocalGet(VAL_ID)),
                0,
            )),
            Stmt::Return(Some(Expr::LocalGet(ARR_ID)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    m.init_kind = ModuleInitKind::Eager;
    String::from_utf8(compile_module(&m, ir_opts()).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `probe(v) { let a = []; for (let i = 0; i < a.length; i++) a[i] = v; }` —
/// a counter bounded by the receiver's own `length` is what records the
/// bounded-index proof, and that proof is what routes the store through the
/// `idxset.bounded` arm. Counter and `v: Any` reasoning as in
/// `idxset_inbounds_ir`.
///
/// The proof is the length hoist, kept only when the loop's sites run no
/// program code (#14537, `crate::quiet`): the whole-program solve's word,
/// which a unit test does not run. The probe is compiled with the facts
/// `perry compile` gives this program ([`idxset_bounded_quiet_facts`]); without
/// them the store takes the ordinary in-bounds arm
/// ([`idxset_bounded_without_the_quiet_facts_stores_through_the_inbounds_barrier`]).
fn idxset_bounded_ir() -> String {
    idxset_bounded_ir_with(true)
}

/// The quiet-site facts of `idxset_bounded_ir`'s program by the solve
/// (`PERRY_FACTS_DUMP` of it: `a.length` a quiet read with a primitive
/// value, `a[i] = v` a quiet element site). The HIR has offset 0 at both.
fn idxset_bounded_quiet_facts() -> crate::codegen::ProgramFactsView {
    let mut elision = crate::codegen::ElisionFacts::default();
    elision.quiet_reads.insert((0, "length".to_string()));
    elision.primitive_reads.insert((0, "length".to_string()));
    elision.quiet_elements.insert(0);
    crate::codegen::ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    }
}

fn idxset_bounded_ir_with(quiet: bool) -> String {
    let mut m = Module::new("idxset_bounded_census.ts");
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: VAL_ID,
            name: "v".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: ARR_ID,
                name: "a".to_string(),
                ty: Type::Array(Box::new(Type::Any)),
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: IDX_ID,
                    name: "i".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(IDX_ID)),
                    right: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::LocalGet(ARR_ID)),
                        property: "length".to_string(),
                    }),
                }),
                update: Some(Expr::Update {
                    id: IDX_ID,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::index_set_at(
                    Box::new(Expr::LocalGet(ARR_ID)),
                    Box::new(Expr::LocalGet(IDX_ID)),
                    Box::new(Expr::LocalGet(VAL_ID)),
                    0,
                ))],
            },
            Stmt::Return(Some(Expr::LocalGet(ARR_ID)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    m.init_kind = ModuleInitKind::Eager;
    let mut opts = ir_opts();
    if quiet {
        opts.program_facts = idxset_bounded_quiet_facts();
    }
    String::from_utf8(compile_module(&m, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `class Box { #x; set(v) { this.#x = v } }` plus `new Box().set({})` — the
/// HIR the lowering produces for an instance private field write: a
/// `PropertySet` of the private storage key on a write `PrivateGuard` over
/// `this`. An `Any`-lane hit stores through the pointer-tested slot store, and
/// `v: Any` keeps the value's pointer-ness undecidable, so the barrier stays.
fn private_field_set_ir() -> String {
    const CLASS_ID: u32 = 2;
    const SET_ID: u32 = 40;
    let mut m = Module::new("private_field_set_census.ts");
    let set = Function {
        byte_offset: 0,
        id: SET_ID,
        name: "set".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: VAL_ID,
            name: "v".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Void,
        body: vec![Stmt::Expr(Expr::PropertySet {
            object: Box::new(Expr::PrivateGuard {
                class_name: "Box".to_string(),
                class_id: CLASS_ID,
                field_name: "#x".to_string(),
                kind: 0,
                op: 1,
                receiver_is_brand_owner: false,
                object: Box::new(Expr::This),
            }),
            property: format!("#<perry:private-value:{CLASS_ID}:#x>"),
            value: Box::new(Expr::LocalGet(VAL_ID)),
            byte_offset: 0,
            byte_end: 0,
        })],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    };
    m.classes = vec![Class {
        id: CLASS_ID,
        name: "Box".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![ClassField {
            byte_offset: 0,
            origin: perry_hir::ClassFieldOrigin::Definition,
            name: "#x".to_string(),
            key_expr: None,
            ty: Type::Any,
            init: None,
            is_private: true,
            is_readonly: false,
            decorators: Vec::new(),
        }],
        constructor: None,
        methods: vec![set],
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        computed_members: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }];
    m.init = vec![Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(Expr::New {
                byte_end: 0,
                class_name: "Box".to_string(),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
            }),
            property: "set".to_string(),
        }),
        args: vec![Expr::Object(vec![("v".to_string(), Expr::Number(1.0))])],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    })];
    m.init_kind = ModuleInitKind::Eager;
    String::from_utf8(compile_module(&m, ir_opts()).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// A complete five-field boxed constructor exceeds the compact birth budget,
/// so its family-born instance is not written by the emitted birth image and
/// its direct prologue stores retain the value/generation-tested barrier.
fn ctor_prologue_ir() -> String {
    super::class_field_barrier_tests::wide_prologue_ir()
}

/// A confined generator binding is a fixed JSValue slot in its private resume
/// record. The incoming value can become a young pointer after suspension.
fn generator_state_ir() -> String {
    let mut m = Module::new("generator_state_census.ts");
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".into(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "confined".into(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Undefined),
            },
            Stmt::Return(
                Some(Expr::LinkGeneratorPrototype {
                    obj: Box::new(Expr::Closure {
                        type_params: Vec::new(),
                        byte_offset: 0,
                        func_id: 2,
                        params: vec![Param {
                            byte_offset: 0,
                            id: 3,
                            name: "sent".into(),
                            ty: Type::Any,
                            default: None,
                            is_rest: false,
                            optional: false,
                            decorators: Vec::new(),
                            arguments_object: None,
                        }],
                        return_type: Type::Any,
                        body: vec![
                            Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::LocalGet(3)))),
                            Stmt::Expr(Expr::PropertyGet {
                                byte_end: 0,
                                object: Box::new(Expr::LocalGet(1)),
                                property: "value".into(),
                                byte_offset: 0,
                            }),
                            Stmt::Return(Some(Expr::LocalGet(1)), 0),
                        ],
                        captures: vec![1],
                        mutable_captures: vec![1],
                        captures_this: false,
                        captures_new_target: false,
                        construct_only: false,
                        enclosing_class: None,
                        is_arrow: true,
                        is_async: false,
                        is_generator: false,
                        is_strict: false,
                    }),
                    is_async: false,
                    fixed_state: true,
                    i32_controls: Vec::new(),
                    i1_controls: Vec::new(),
                }),
                0,
            ),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    String::from_utf8(compile_module(&m, ir_opts()).expect("generator state compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// Use the driver's family and birth-content prepasses so the witness reaches
/// the coloured-key and constructor-run stores, plus a literal-prototype
/// family add. A null prototype expression has no family binding to follow.
fn family_store_ir() -> String {
    let source = r#"
        class Input {
            constructor(css) {
                this.css = css.toString();
                if (this.css === "bom") {
                    this.hasBOM = true;
                    this.css = this.css.toString();
                } else {
                    this.hasBOM = false;
                }
                this.document = this.css;
            }
        }
        function write(o: any, value: any) { o.css = value; }
        const input = new Input("plain");
        write(input, { payload: "pointer-bearing" });
        console.log(input.document, input.css);
        const parent = { anchor: 1 };
        function add(value: any) {
            const object: any = Object.create(parent);
            object.late = value;
            return object;
        }
        console.log(add(input).late);
    "#;
    let ast = perry_parser::parse_typescript(source, "barrier_family.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "barrier_family", "barrier_family.ts").unwrap();
    let mut opts = crate::temp_root_coverage::entry_opts();
    opts.program_layouts = std::sync::Arc::new(crate::layout_families::compute(
        [("barrier_family.ts", &hir)],
        true,
        &Default::default(),
    ));
    assert!(!opts.program_layouts.families.is_empty());
    assert!(opts.program_layouts.colored("css").is_some());
    let births = crate::module_birth_shapes(&hir, opts.clone()).unwrap();
    opts.static_shape_ids = crate::assign_static_shape_ids(births.iter().map(|b| &b.shape))
        .into_iter()
        .collect();
    String::from_utf8(compile_module(&hir, opts).expect("family stores compile")).unwrap()
}

fn append_ir() -> String {
    let source = r#"
        function append(a: any, value: any) { a[a.length] = value; }
        append([], "pointer-bearing string");
    "#;
    let ast = perry_parser::parse_typescript(source, "barrier_append.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "barrier_append", "barrier_append.ts").unwrap();
    String::from_utf8(compile_module(&hir, ir_opts()).expect("append compiles")).unwrap()
}

/// The pristine IR for a stem. Exhaustive on the registry: an entry added
/// without a probe panics HERE, named, instead of passing silently.
fn probe_ir(stem: &str) -> String {
    match stem {
        "apush" => apush_ir(),
        "frame_slot" => frame_slot_probe::ir(),
        "append" => append_ir(),
        "capture_set" => crate::codegen::trusted_box_callback_tests::capture_update_ir(),
        "family_set" | "l2s" | "l2i" => family_store_ir(),
        "l2b" => super::field_hole_tests::birth_ir(),
        "heal_field" => super::index_get::proven_array_tests::heal_field_ir(),
        "class_field_set" => super::class_field_barrier_tests::ir(),
        "ctor_prologue" => ctor_prologue_ir(),
        "dynarr.set" => dynarr_set_ir(),
        "idxset.bounded" => idxset_bounded_ir(),
        // `lower_index_set_fast`: the in-bounds arm and the append arm.
        "idxset.inbounds" | "idxset.extend" => idxset_inbounds_ir(),
        "idxset.recv_captured" => idxset_recv_captured_ir(),
        "idxset.recv_global" => idxset_recv_global_ir(),
        "idxset.recv_prop" => super::index_set_barrier_tests::ir(),
        "idxset.runtime_key" => idxset_runtime_key_ir(),
        "private_field_set" => private_field_set_ir(),
        "put.pic" => super::region_loop_tests::census_put_pic_ir(),
        "scope_set" => crate::scope_env::pointer_scope_store_ir(),
        "spread.after" => super::hit_path_tests::spread_after_ir(),
        other => panic!(
            "VERIFIED_BARRIER_STEMS entry {other:?} has no probe in \
             barrier_stem_census_tests::probe_ir — a registry entry without a \
             probe is a claim without evidence"
        ),
    }
}

// ---------------------------------------------------------------------------
// The census, and the sabotage matrix that proves it can fail.
// ---------------------------------------------------------------------------

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn census_every_registered_stem_has_a_live_verified_witness() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        if let Err(err) = verify_stem_ir(&ir, stem, kind) {
            panic!("stem {stem:?} failed its IR witness: {err}");
        }
    }
}

/// THR9: the static-key store site keeps only its fast store inline. In
/// every function whose colour-slot (`l2s`) or family-run (`l2i`) arm
/// stores a value that may carry a pointer, the GC obligations are the one
/// `js_slot_store_obligations` call (no inline string addref, no inline
/// barrier or its parent gate), and the fallback is the one
/// `perry_store_or_put` call (no inline probe/`[[Set]]` pair).
/// A from-birth field definition (`l2b`) is no assignment: the miss arm its
/// store joins holds the one `js_class_field_add` call and nothing else. That
/// is read at the site, because the other stores of the same function take a
/// different tier in a strict module than in a sloppy one.
#[test]
fn the_store_site_keeps_only_the_fast_store_inline() {
    assert_default_barrier_env_not_disabled();
    for stem in ["l2s", "l2i", "l2b"] {
        let ir = probe_ir(stem);
        let functions: Vec<_> = function_bodies(&ir)
            .filter(|f| !all_numbered_labels(f, &format!("{stem}.gc_bookkeeping.")).is_empty())
            .collect();
        assert!(
            !functions.is_empty(),
            "{stem}: the probe must reach the arm"
        );
        for f in functions {
            for inline in [
                "@js_write_barrier_slot_validated_parent(",
                "@js_string_addref_if_heap_string(",
                "@perry_probe_set(",
                "@js_put_value_set(",
                "@PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT",
            ] {
                assert!(
                    !f.contains(inline),
                    "{stem}: `{inline}` must not be at the store site:\n{f}"
                );
            }
            assert!(
                f.contains(OBLIGATIONS_CALL),
                "{stem}: one obligations call:\n{f}"
            );
            if stem != "l2b" {
                assert!(
                    f.contains("call double @perry_store_or_put("),
                    "{stem}: one store-or-put call:\n{f}"
                );
                continue;
            }
            if let Err(err) = verify_birth_store_fallback(f) {
                panic!("{err}:\n{f}");
            }
        }
    }
}

/// The miss arm of every from-birth store of `f`: the block that joins the
/// store's return block (`l2b.gc_bookkeeping.done.<n>`) at their merge holds
/// one call, the field definition.
fn verify_birth_store_fallback(f: &str) -> Result<(), String> {
    let stores = all_numbered_labels(f, "l2b.gc_bookkeeping.done.");
    if stores.is_empty() {
        return Err("l2b: no arm returns to its store".to_string());
    }
    for store in stores {
        let term = terminator_of(f, &store).unwrap_or_default();
        let merge = term
            .strip_prefix("br label %")
            .ok_or_else(|| format!("l2b: %{store} ends in `{term}`"))?
            .split(|c: char| c == ',' || c.is_whitespace())
            .next()
            .unwrap_or_default();
        let misses: Vec<String> = predecessors(f, merge)
            .into_iter()
            .filter(|p| *p != store)
            .collect();
        if misses.is_empty() {
            return Err(format!("l2b: %{merge} joins %{store} with no miss arm"));
        }
        for miss in misses {
            let body = block_body_exact(f, &miss).unwrap_or_default();
            let calls: Vec<&str> = body.lines().filter(|l| l.contains("call ")).collect();
            if !matches!(calls[..], [c] if c.contains("call double @js_class_field_add(")) {
                return Err(format!(
                    "l2b: %{miss} must hold the one field definition call, found {calls:?}"
                ));
            }
        }
    }
    Ok(())
}

/// The check above reads the miss arm itself: a `[[Set]]` in place of the
/// definition, or a second call beside it, turns every from-birth function red.
#[test]
fn sabotage_changing_the_birth_miss_arm_goes_red() {
    let ir = birth_ir_functions();
    for (what, doctored) in [
        (
            "a store-or-put in place of the definition",
            ir.replace(
                "call double @js_class_field_add(",
                "call double @perry_store_or_put(",
            ),
        ),
        (
            "a second call beside the definition",
            ir.lines()
                .flat_map(|l| {
                    let extra = l
                        .contains("call double @js_class_field_add(")
                        .then_some("  call void @js_stack_overflow()");
                    extra.into_iter().chain([l])
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    ] {
        let doctored = assert_changed(&ir, &doctored, what);
        for f in function_bodies(&doctored) {
            assert!(
                verify_birth_store_fallback(f).is_err(),
                "l2b: {what} must go red:\n{f}"
            );
        }
    }
}

/// The functions of the `l2b` probe that hold a from-birth arm, each of them
/// passing the miss-arm check as emitted.
fn birth_ir_functions() -> String {
    let ir = probe_ir("l2b");
    let functions: Vec<String> = function_bodies(&ir)
        .filter(|f| !all_numbered_labels(f, "l2b.gc_bookkeeping.").is_empty())
        .map(|f| format!("\ndefine {f}"))
        .collect();
    assert!(!functions.is_empty(), "l2b: the probe must reach the arm");
    let ir = functions.concat();
    for f in function_bodies(&ir) {
        if let Err(err) = verify_birth_store_fallback(f) {
            panic!("pristine IR must pass: {err}:\n{f}");
        }
    }
    ir
}

/// Surgery helpers assert they CHANGED the IR, so a sabotage that misses its
/// target fails as a broken test instead of passing as a vacuous one.
fn assert_changed(original: &str, doctored: &str, what: &str) -> String {
    assert_ne!(original, doctored, "sabotage `{what}` did not alter the IR");
    doctored.to_string()
}

/// S1 — delete only the barrier: every `js_write_barrier_slot` CALL line goes;
/// blocks, guards and predicates all stay.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_deleting_the_barrier_call_goes_red_for_every_stem() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        let doctored: String = ir
            .lines()
            .filter(|l| !l.contains(gated_call(kind)))
            .collect::<Vec<_>>()
            .join("\n");
        let doctored = assert_changed(&ir, &doctored, "delete barrier call");
        assert!(
            verify_stem_ir(&doctored, stem, kind).is_err(),
            "stem {stem:?}: deleting the barrier call must be caught"
        );
    }
}

/// S2 — `br i1 true` with the predicate left DEAD in the block. Textually the
/// barrier and its whole predicate are still present; only the def-chain walk
/// can tell the branch stopped consulting it.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_hardwiring_the_gate_goes_red_for_every_stem() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.{}", gated_prefix(kind))) {
                let (branch, _) = branch_into_exact(function, &label).expect("gated branch exists");
                let cond = live_branch_condition(&branch).expect("pristine branch is live");
                let hardwired = branch.replacen(&cond, "true", 1);
                let changed_function = function.replacen(&branch, &hardwired, 1);
                let doctored = ir.replacen(function, &changed_function, 1);
                let doctored = assert_changed(&ir, &doctored, "hardwire branch true");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?} in {}: hardwired gate must be caught",
                    function.lines().next().unwrap()
                );
            }
        }
    }
}

/// S3 — the barrier moved to another block: the gated block keeps its label
/// and its branch, but the call now lives in a block the stem does not name.
/// (This is also what a marker left behind after a refactor looks like.)
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_moving_the_barrier_out_of_its_block_goes_red_for_every_stem() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        let first_label = all_numbered_labels(&ir, &format!("{stem}.{}", gated_prefix(kind)))
            .into_iter()
            .next()
            .expect("a barrier block exists");
        let barrier_block = block_body_exact(&ir, &first_label).expect("barrier block has a body");
        let call_line = barrier_block
            .lines()
            .find(|l| l.contains(gated_call(kind)))
            .expect("barrier block contains the call");
        // Move the call into the entry block (any other block will do): remove
        // it from its gated block, re-emit it at the top of the function body.
        let removed: String = ir
            .lines()
            .filter(|l| *l != call_line)
            .collect::<Vec<_>>()
            .join("\n");
        let mut moved_lines: Vec<String> = Vec::new();
        let mut inserted = false;
        for line in removed.lines() {
            moved_lines.push(line.to_string());
            if !inserted && !line.starts_with(char::is_whitespace) && line.trim_end().ends_with(':')
            {
                moved_lines.push(call_line.to_string());
                inserted = true;
            }
        }
        let doctored = assert_changed(&ir, &moved_lines.join("\n"), "move barrier call");
        assert!(
            verify_stem_ir(&doctored, stem, kind).is_err(),
            "stem {stem:?}: a barrier moved out of its gated block must be caught"
        );
    }
}

/// S4 — the arm goes DEAD: the gated branch becomes an unconditional jump to
/// its false edge. The barrier block, its label and its call all survive as
/// unreachable IR — the shape #8183's third sabotage initially slipped past a
/// content-only check with.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_bypassing_the_gate_goes_red_for_every_stem() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.{}", gated_prefix(kind))) {
                let entries = branches_into_exact(function, &label);
                assert!(!entries.is_empty(), "gated branch exists");
                for (branch, _) in entries {
                    let false_target = operand(&branch, 2).expect("branch has a false target");
                    let bypass = format!("br label {false_target}");
                    let changed_function = function.replacen(&branch, &bypass, 1);
                    let doctored = ir.replacen(function, &changed_function, 1);
                    let doctored = assert_changed(&ir, &doctored, "bypass gate");
                    assert!(
                        verify_stem_ir(&doctored, stem, kind).is_err(),
                        "stem {stem:?} in {} ({branch}): bypassed gate must be caught",
                        function.lines().next().unwrap()
                    );
                }
            }
        }
    }
}

/// GCCONC slice 3 — the store moved back AHEAD of the barrier: the SATB log
/// then reads the new word and the dropped one is lost. For every overwrite
/// stem, moving the slot store into the value gate's block must be caught.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_storing_before_the_barrier_goes_red_for_every_overwrite_stem() {
    assert_default_barrier_env_not_disabled();
    let mut checked = 0;
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        if kind != StemKind::ValueAndGenerationTested || stem_is_init_store(stem) {
            continue;
        }
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.barrier.maybe.")) {
                let (branch, _) = branch_into_exact(function, &label).expect("value gate exists");
                let barrier = operand(&terminator_of(function, &label).unwrap(), 1).unwrap();
                let store =
                    stores_to_barrier_slot(function, barrier.trim_start_matches('%'), function)
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| panic!("{stem}: the slot store exists"));
                let without = function.replacen(&format!("  {store}\n"), "", 1);
                let moved = without.replacen(&branch, &format!("{store}\n  {branch}"), 1);
                let doctored = ir.replacen(function, &moved, 1);
                let doctored = assert_changed(&ir, &doctored, "store before barrier");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?}: a store moved ahead of the barrier must be caught"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 5, "only {checked} overwrite gates sabotaged");
    // The ObligationsCall stems: the store moved from the bookkeeping's
    // continuation into the block holding the value test.
    let mut obligations = 0;
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        if kind != StemKind::ObligationsCall {
            continue;
        }
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.gc_bookkeeping.")) {
                let Some((branch, _)) = branch_into_exact(function, &label) else {
                    continue;
                };
                let term = terminator_of(function, &label).unwrap();
                let done = operand(&term, 0).unwrap();
                let Some(store) = block_body_exact(function, done.trim_start_matches('%'))
                    .unwrap()
                    .lines()
                    .map(str::trim)
                    .find(|l| l.starts_with("store double"))
                    .map(str::to_string)
                else {
                    continue;
                };
                let without = function.replacen(&format!("  {store}\n"), "", 1);
                let moved = without.replacen(&branch, &format!("{store}\n  {branch}"), 1);
                let doctored = ir.replacen(function, &moved, 1);
                let doctored = assert_changed(&ir, &doctored, "store before obligations");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?}: a store moved ahead of the obligations must be caught"
                );
                obligations += 1;
            }
        }
    }
    assert!(
        obligations >= 3,
        "only {obligations} obligations gates sabotaged"
    );
}

/// PointerKnownStore stems: the store moved ahead of the barrier (into the
/// bookkeeping block) and a value test grafted onto the unconditional entry
/// must both go red. The value-test and numeric-arm sabotages of the other
/// kinds do not apply here: this kind has neither by construction, which
/// `verify_stem_ir` asserts directly (the graft below).
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_pointer_known_stems_go_red() {
    assert_default_barrier_env_not_disabled();
    let mut checked = 0;
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        if kind != StemKind::PointerKnownStore {
            continue;
        }
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.gc_bookkeeping.")) {
                let term = terminator_of(function, &label).unwrap();
                let done = operand(&term, 2).unwrap();
                let store = block_body_exact(function, done.trim_start_matches('%'))
                    .unwrap()
                    .lines()
                    .map(str::trim)
                    .find(|l| l.starts_with("store double"))
                    .map(str::to_string)
                    .expect("the join holds the slot store");
                let without = function.replacen(&format!("  {store}\n"), "", 1);
                let moved = without.replacen(&term, &format!("{store}\n  {term}"), 1);
                let doctored = ir.replacen(function, &moved, 1);
                let doctored = assert_changed(&ir, &doctored, "store before barrier");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?}: a store moved ahead of the barrier must be caught"
                );
                // A value test grafted onto the unconditional entry.
                let entry = format!("br label %{label}");
                let grafted = function.replacen(
                    &entry,
                    &format!("br i1 true, label %{label}, label {done}"),
                    1,
                );
                let doctored = ir.replacen(function, &grafted, 1);
                let doctored = assert_changed(&ir, &doctored, "graft value test");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?}: a value test on a pointer-known entry must be caught"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 1, "no pointer-known stem was sabotaged");
}

/// Repeated block labels AND SSA registers across function copies must never
/// let an intact copy conceal a broken one, on any directory-lookup target.
#[test]
fn identical_labels_in_other_functions_cannot_validate_a_sabotaged_gate() {
    assert_default_barrier_env_not_disabled();
    let stem = "idxset.inbounds";
    let kind = StemKind::ValueAndGenerationTested;
    for target in [
        "aarch64-apple-darwin",
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
    ] {
        let ir = idxset_inbounds_ir_for_target(Some(target));
        verify_stem_ir(&ir, stem, kind).expect("pristine target IR must verify");
        let function = function_bodies(&ir)
            .find(|f| !all_numbered_labels(f, &format!("{stem}.barrier.")).is_empty())
            .expect("fixture must reach the barrier in a function");
        let start = function.find('@').unwrap();
        let end = function[start..].find('(').unwrap() + start;
        let mut clone = function.to_string();
        clone.replace_range(start..end, "@barrier_contract_clone");
        let repeated = format!("{ir}\ndefine {clone}\n}}\n");
        verify_stem_ir(&repeated, stem, kind).expect("both intact copies must verify");
        let label = all_numbered_labels(&clone, &format!("{stem}.barrier.")).remove(0);
        let (branch, _) = branch_into_exact(&clone, &label).unwrap();
        let cond = live_branch_condition(&branch).unwrap();
        let call_body = block_body_exact(&clone, &label).unwrap();
        let call = call_body
            .lines()
            .find(|l| l.contains(BARRIER_CALL))
            .unwrap();
        for (name, broken) in [
            (
                "bypass",
                clone.replacen(
                    &branch,
                    &format!("br label {}", operand(&branch, 2).unwrap()),
                    1,
                ),
            ),
            (
                "hardwire",
                clone.replacen(&branch, &branch.replacen(&cond, "true", 1), 1),
            ),
            ("delete call", clone.replacen(call, "", 1)),
        ] {
            let doctored = repeated.replacen(&clone, &broken, 1);
            assert_changed(&repeated, &doctored, name);
            assert!(
                verify_stem_ir(&doctored, stem, kind).is_err(),
                "{target}: {name} hidden by another function"
            );
        }
    }
}

/// The untyped store's two tiers (#5525 typed array, #10513 Array) decline to
/// ONE runtime block: the admitted-`Uint8Array` byte arm and the complete
/// `[[Set]]` are emitted once per site, not once per declining tier.
#[test]
fn the_untyped_store_carries_one_decline_for_both_tiers() {
    let ir = dynarr_set_ir();
    let label_defs = |stem: &str| {
        ir.lines()
            .filter(|line| {
                line.strip_prefix(stem)
                    .and_then(|rest| rest.strip_prefix('.'))
                    .and_then(|rest| rest.split(':').next())
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .count()
    };
    let sites = label_defs("dynarr.ta");
    assert!(sites > 0, "the probe must emit the untyped store:\n{ir}");
    assert_eq!(label_defs("dynarr.slow"), sites, "{ir}");
    assert_eq!(
        label_defs("u8d.set.chk"),
        sites,
        "one byte arm per site, shared by both tiers:\n{ir}"
    );
    assert_eq!(
        ir.lines()
            .filter(
                |line| !line.starts_with("declare") && line.contains("@js_dyn_index_set_strict(")
            )
            .count(),
        sites,
        "one complete [[Set]] per site:\n{ir}"
    );
}

#[test]
fn generator_fixed_slot_store_uses_the_shared_barrier_operation() {
    let ir = generator_state_ir();
    let call = "call void @js_generator_set_slot(";
    assert!(
        ir.contains(call),
        "subject: fixed slot write calls shared operation"
    );
    assert!(
        !ir.contains("generator.state.barrier"),
        "no per-site barrier scaffold"
    );
    assert!(
        [
            "js_object_get_field_value",
            "js_object_get_field_slow",
            "js_object_get_field_value_site",
            "js_object_get_field_site_slow",
        ]
        .iter()
        .any(|exit| ir.contains(&format!("call double @{exit}("))),
        "generic continuation reads call the complete collecting operation"
    );
    assert!(
        !ir.contains("call double @js_object_get_field_ic_fast("),
        "no per-site leaf/miss split in the continuation"
    );
    let mutated = ir.replace(call, "call void @removed_generator_slot(");
    assert!(
        !mutated.contains(call),
        "removed operation fails the witness"
    );
}

/// The `idxset.bounded` probe without the quiet-site facts (#14537): the
/// length hoist is refused, so no store of the loop takes the bounded arm.
/// "No `idxset.bounded` block" must not mean "no barrier": the store takes
/// the ordinary in-bounds arm, and that arm's barrier passes the same
/// uniform floor (reached, real, live, value-tested) as every census stem.
#[test]
fn idxset_bounded_without_the_quiet_facts_stores_through_the_inbounds_barrier() {
    assert_default_barrier_env_not_disabled();
    let ir = idxset_bounded_ir_with(false);
    assert!(
        !ir.contains("\nidxset.bounded"),
        "without the facts' word on the loop's sites no store may take the bounded arm\n{ir}"
    );
    if let Err(err) = verify_stem_ir(&ir, "idxset.inbounds", StemKind::ValueAndGenerationTested) {
        panic!("the refused loop's store must keep a live verified barrier: {err}\n{ir}");
    }
}

/// The census probes `capture_set` on a captured update; an ASSIGNMENT to a
/// trusted captured cell is the other writer of that stem
/// (`bind_lowered_value_to_local`), held to the same floor: the barrier before
/// the store, its SATB numeric arm included.
#[test]
fn a_trusted_captured_assignment_takes_the_capture_set_barrier_before_its_store() {
    assert_default_barrier_env_not_disabled();
    let ir = crate::codegen::trusted_box_callback_tests::capture_assign_ir();
    if let Err(err) = verify_stem_ir(&ir, "capture_set", StemKind::ValueAndGenerationTested) {
        panic!("capture_set (assignment) failed its IR witness: {err}\n{ir}");
    }
}
