//! R-INT-CELL: a scope-object cell that holds an int32 as its i32 word.
//!
//! A binding that lives in a scope object (`access::slot`: captured and
//! written) is an **int cell** when the whole-program facts prove that every
//! value it holds is an int32 Number with no observable `-0`
//! (`ElisionFacts::int32_inputs`), or that it holds such Numbers, `undefined`
//! or `null` and every read of it is a use ToInt32 of the value answers alike
//! (R-TOINT-USES, `ElisionFacts::toint32_inputs`: the slot then holds the
//! ToInt32, `undefined` and `null` entering as 0), and it is not excluded
//! below. Its slot
//! then holds the I32-at-rest word `INT32_TAG | zext(v)`
//! (`0x7FFE_0000_xxxx_xxxx`, representation.md §7), never a NaN-boxed value:
//! a read is `load i64` + `trunc`, a write one full `store i64` of the tagged
//! word, `++`/`--` an `add/sub i32`.
//!
//! **One decision per binding, per module.** The decision is made once, in
//! [`admit`], before any body is lowered, and is carried by the binding's
//! [`ScopeSlot`](super::ScopeSlot) (`int32`). Every body that names the
//! binding (its declaring function, every closure over it, a body inlined or
//! outlined from either, module entry chunks) reads the same `ScopeMap`, so
//! every place sees the same set: no reader can take the i32 word for a
//! NaN-boxed value or the other way round. A closure copied into several
//! frames (the specializations of a generic function) has one emitted body,
//! which names each frame's binding by its own id: ids that name one binding
//! that way (`perry_hir::shared_capture_bindings`) are int cells together or
//! not at all.
//!
//! **The int word never leaves the cell.** It is not a JS value (the word
//! `0x7FFE_0000_B0B0_0B0B` of -1330639093 is `REALM_UNBOUND_POISON`), so it
//! never reaches a global, a field, an element, a capture slot, an argument
//! or a return value. Every read converts it to an i32 (or a Number), every
//! write builds it from the stored value. The raw cell address is never handed
//! out (`expr::load_boxed_local_pointer` refuses an int cell), a plain
//! barriered word store into one is impossible (`access::write_cell_bits` is
//! the only door, and it takes the int arm), and a closure body that is just
//! `return x` gets no `ReturnedCapture` fact for an int cell.
//!
//! **Exclusions** (a binding with any of these keeps its NaN-boxed slot):
//! - a TDZ-seeded group (`ScopeSlot::tdz`): a dead-zone read must see `TAG_TDZ`;
//! - a `const_numbers` binding: R-CONST-CELL already folds its reads;
//! - a binding that an async function, a generator (or a body the
//!   async-to-generator pass made one), a CPS async step closure, or any
//!   closure nested in one declares, names or captures: those bodies reach
//!   cells through resumable state (`resume_locals`) that does not know the
//!   word. The set is computed over the whole module up front;
//! - a compiler-private async control cell (its own i32/i1 cell kind);
//! - a defaulted parameter: its facts describe the value after the default,
//!   and the word cannot hold the `undefined` the default is tested against.
//!
//! **Collector.** The word is in the 0x7FFE band: never traced, rewritten or
//! remembered (`layout_pointer_bearing_bits`). It is seeded at the scope
//! object's birth before the object is published, and every store writes a
//! full 0x7FFE word, so the cell is never pointer-bearing and its stores take
//! no write barrier. A torn read on a 32-bit target still sees the high half
//! 0x7FFE0000.
//!
//! **Check mode** (`PERRY_VERIFY_FACTS=1`): every read checks the high half
//! is 0x7FFE0000 (a missed seed would leave `undefined`, whose low half reads
//! as 1) and aborts naming the binding; every store of a double witnesses the
//! exact int32 and the interval (`facts_int32_locals::witness_exact`).
//!
//! `PERRY_FACTS_INT_CELLS=0` turns the rule off for A/B comparison.

use crate::expr::record_value::ValueRecord;
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use perry_hir::{Expr, Module as HirModule, Param, Stmt, UpdateOp};

use super::ScopeMap;
use crate::expr::FnCtx;
use crate::native_value::{LoweredValue, NativeRep};
use crate::types::{DOUBLE, I1, I32, I64};

/// High 32 bits of every word an int cell ever holds.
const INT_WORD_HIGH: &str = "2147352576"; // 0x7FFE0000

fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_FACTS_INT_CELLS"))
}

/// The module's int cells (id -> source name), decided once before any body
/// is lowered. See the module docs for the rule and the exclusions.
pub(crate) fn admit(
    hir: &HirModule,
    map: &ScopeMap,
    facts: &crate::codegen::ElisionFacts,
    generator_funcs: &HashSet<u32>,
    step_closures: &HashSet<u32>,
    defaulted_params: &HashSet<u32>,
    private_controls: &dyn Fn(u32) -> bool,
) -> HashMap<u32, String> {
    if !enabled() || map.is_empty() {
        return HashMap::new();
    }
    let candidates: HashSet<u32> = facts
        .int32_inputs
        .iter()
        .chain(facts.toint32_inputs.iter())
        .copied()
        .filter(|id| {
            map.slot(*id).is_some_and(|s| !s.tdz)
                && !facts.const_numbers.contains_key(id)
                && !defaulted_params.contains(id)
                && !private_controls(*id)
        })
        .collect();
    if candidates.is_empty() {
        return HashMap::new();
    }
    let excluded = resumable_body_ids(hir, generator_funcs, step_closures);
    let mut names = binding_names(hir);
    let mut admitted: HashSet<u32> = candidates
        .into_iter()
        .filter(|id| !excluded.contains(id))
        .collect();
    keep_whole_bindings(&mut admitted, &perry_hir::shared_capture_bindings(hir));
    let cells: HashMap<u32, String> = admitted
        .into_iter()
        .map(|id| (id, names.remove(&id).unwrap_or_default()))
        .collect();
    if std::env::var("PERRY_FACTS_INT_CELLS_CENSUS").as_deref() == Ok("1") {
        let mut ids: Vec<_> = cells.iter().collect();
        ids.sort();
        for (id, name) in ids {
            eprintln!("INT-CELL module={} id={id} name={name}", hir.name);
        }
    }
    cells
}

/// Drop every id one of whose other names (`pairs`) is not admitted: the
/// emitted body and all creating frames access one slot, in one encoding.
fn keep_whole_bindings(admitted: &mut HashSet<u32>, pairs: &[(u32, u32)]) {
    loop {
        let before = admitted.len();
        for (a, b) in pairs {
            if admitted.contains(a) != admitted.contains(b) {
                admitted.remove(a);
                admitted.remove(b);
            }
        }
        if admitted.len() == before {
            return;
        }
    }
}

/// Every binding an async, generator or CPS-step body (or a closure nested in
/// one) declares, names or captures.
fn resumable_body_ids(
    hir: &HirModule,
    generator_funcs: &HashSet<u32>,
    step_closures: &HashSet<u32>,
) -> HashSet<u32> {
    let mut out = HashSet::new();
    let resumable_fn = |f: &perry_hir::Function| {
        f.is_async || f.is_generator || f.was_plain_async || generator_funcs.contains(&f.id)
    };
    let mut members: Vec<&perry_hir::Function> = hir.functions.iter().collect();
    for c in &hir.classes {
        members.extend(c.constructor.iter());
        members.extend(c.methods.iter().chain(&c.static_methods));
        members.extend(c.getters.iter().chain(&c.setters).map(|(_, f)| f));
        members.extend(c.computed_members.iter().map(|m| &m.function));
    }
    for f in members {
        if resumable_fn(f) {
            body_ids(&f.params, &f.body, &mut out);
        }
    }
    perry_hir::walker::module_for_each_expr(hir, &mut |e| {
        if let Expr::Closure {
            func_id,
            params,
            body,
            captures,
            mutable_captures,
            is_async,
            is_generator,
            ..
        } = e
            && (*is_async
                || *is_generator
                || step_closures.contains(func_id)
                || generator_funcs.contains(func_id))
        {
            out.extend(captures.iter().copied());
            out.extend(mutable_captures.iter().copied());
            body_ids(params, body, &mut out);
        }
    });
    out
}

/// The ids a body (and every closure nested in it) declares, names or
/// captures.
fn body_ids(params: &[Param], body: &[Stmt], out: &mut HashSet<u32>) {
    for p in params {
        out.insert(p.id);
        if let Some(d) = &p.default {
            perry_hir::tdz_check::for_each_expr_in(d, &mut |e| expr_ids(e, out));
        }
    }
    perry_hir::tdz_check::for_each_stmts_expr(body, &mut |e| expr_ids(e, out));
    perry_hir::tdz_check::for_each_stmt_deep(body, &mut |s| match s {
        Stmt::Let { id, .. } => {
            out.insert(*id);
        }
        Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) => {
            out.extend(ids.iter().copied());
        }
        _ => {}
    });
    let mut refs = Vec::new();
    let mut visited = HashSet::new();
    for s in body {
        perry_hir::collect_local_refs_stmt(s, &mut refs, &mut visited);
    }
    out.extend(refs);
}

fn expr_ids(e: &Expr, out: &mut HashSet<u32>) {
    match e {
        Expr::LocalGet(id) | Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
            out.insert(*id);
        }
        Expr::Closure {
            params,
            captures,
            mutable_captures,
            ..
        } => {
            out.extend(captures.iter().copied());
            out.extend(mutable_captures.iter().copied());
            out.extend(params.iter().map(|p| p.id));
        }
        _ => {}
    }
}

/// Source names of the module's bindings, for check-mode messages.
fn binding_names(hir: &HirModule) -> HashMap<u32, String> {
    let mut names = HashMap::new();
    let note_stmts = |stmts: &[Stmt], names: &mut HashMap<u32, String>| {
        perry_hir::tdz_check::for_each_stmt_deep(stmts, &mut |s| {
            if let Stmt::Let { id, name, .. } = s {
                names.entry(*id).or_insert_with(|| name.clone());
            }
        });
    };
    note_stmts(&hir.init, &mut names);
    let mut members: Vec<&perry_hir::Function> = hir.functions.iter().collect();
    for c in &hir.classes {
        members.extend(c.constructor.iter());
        members.extend(c.methods.iter().chain(&c.static_methods));
        members.extend(c.getters.iter().chain(&c.setters).map(|(_, f)| f));
        members.extend(c.computed_members.iter().map(|m| &m.function));
    }
    for f in members {
        for p in &f.params {
            names.entry(p.id).or_insert_with(|| p.name.clone());
        }
        note_stmts(&f.body, &mut names);
    }
    perry_hir::walker::module_for_each_expr(hir, &mut |e| {
        if let Expr::Closure { params, .. } = e {
            for p in params {
                names.entry(p.id).or_insert_with(|| p.name.clone());
            }
        }
    });
    names
}

/// `id` is an int cell in this module (its scope slot says so).
pub(crate) fn is_int_cell(ctx: &FnCtx<'_>, id: u32) -> bool {
    super::access::slot(ctx, id).is_some_and(|s| s.int32)
}

/// The cell's address (`ptr`) through the binding's current base.
fn cell_ptr(ctx: &mut FnCtx<'_>, id: u32) -> Result<Option<String>> {
    let Some((slot, base)) = super::access::load_base(ctx, id)? else {
        return Ok(None);
    };
    let addr = super::access::cell_addr(ctx, slot, &base);
    Ok(Some(ctx.block().inttoptr(I64, &addr)))
}

/// Load the word at `ptr` and return its i32. Check mode aborts unless the
/// word is an int word (high half 0x7FFE0000).
pub(crate) fn load_word_i32(ctx: &mut FnCtx<'_>, id: u32, ptr: &str) -> String {
    let word = ctx.block().load(I64, ptr);
    if crate::verify_facts::enabled() {
        verify_word(ctx, id, &word);
    }
    ctx.block().trunc(I64, &word, I32)
}

fn verify_word(ctx: &mut FnCtx<'_>, id: u32, word: &str) {
    let high = ctx.block().lshr(I64, word, "32");
    let ok = ctx.block().icmp_eq(I64, &high, INT_WORD_HIGH);
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_block("int_cell.verify_miss");
    let next = ctx.new_block("int_cell.word_ok");
    let miss_l = ctx.block_label(miss);
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let name = ctx.scope_map.int_cell_name(id).unwrap_or("").to_string();
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("int cell local {id} `{name}` holds a word that is not an int32 word"),
        crate::verify_facts::Fact::Int32Input,
        &[],
    );
    let value = ctx.block().bitcast_i64_to_double(word);
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, &value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// Check mode: `value` (a double stored into int cell `id`) is an exact
/// int32 (`witness_exact`) inside the binding's whole-program interval.
fn witness(ctx: &mut FnCtx<'_>, id: u32, value: &str) {
    if !crate::verify_facts::enabled() {
        return;
    }
    crate::codegen::facts_int32_locals::witness_exact(ctx, value, id);
    let Some(&(min, max)) = ctx.wpfacts.int32_ranges.get(&id) else {
        return;
    };
    let blk = ctx.block();
    let ge = blk.fcmp("oge", value, &crate::nanbox::double_literal(min as f64));
    let le = blk.fcmp("ole", value, &crate::nanbox::double_literal(max as f64));
    let inside = blk.and(I1, &ge, &le);
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_block("int_cell.range_miss");
    let next = ctx.new_block("int_cell.range_ok");
    let miss_l = ctx.block_label(miss);
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(&inside, &next_l, &miss_l);
    ctx.current_block = miss;
    let name = ctx.scope_map.int_cell_name(id).unwrap_or("").to_string();
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("int cell local {id} `{name}` stores a value outside [{min}, {max}]"),
        crate::verify_facts::Fact::Int32Input,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// The cell is admitted by R-TOINT-USES alone (not an int32 Number binding).
fn is_toint(ctx: &FnCtx<'_>, id: u32) -> bool {
    !ctx.wpfacts.int32_inputs.contains(&id) && ctx.wpfacts.toint32_inputs.contains(&id)
}

/// Check mode, R-TOINT-USES: `value` stored into toint cell `id` is
/// `undefined`, `null` or an exact int32 Number.
fn witness_toint(ctx: &mut FnCtx<'_>, id: u32, value: &str) {
    let bits = ctx.block().bitcast_double_to_i64(value);
    let undef = ctx
        .block()
        .icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let null = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_NULL_I64);
    let nullish = ctx.block().or(I1, &undef, &null);
    let checked = ctx.block().select(I1, &nullish, DOUBLE, "0.0", value);
    crate::codegen::facts_int32_locals::witness_exact(ctx, &checked, id);
}

fn witness_i32(ctx: &mut FnCtx<'_>, id: u32, v: &str) {
    if crate::verify_facts::enabled() {
        let d = ctx.block().sitofp(I32, v, DOUBLE);
        witness(ctx, id, &d);
    }
}

/// The int word of `v` (an i32).
fn word_of(ctx: &mut FnCtx<'_>, v: &str) -> String {
    let wide = ctx.block().zext(I32, v, I64);
    ctx.block().or(I64, &wide, crate::nanbox::INT32_TAG_I64)
}

/// Store i32 `v` at `ptr`: one full word store, no barrier (the dropped and
/// the written word are both in the 0x7FFE band).
pub(crate) fn store_word_i32(ctx: &mut FnCtx<'_>, ptr: &str, v: &str) {
    let word = word_of(ctx, v);
    ctx.block().store(I64, &word, ptr);
}

/// The seed word of an int cell at its scope object's birth (`0`; no read
/// can tell it from the hoisted `undefined`, which the facts exclude).
pub(crate) const SEED_WORD: &str = crate::nanbox::INT32_TAG_I64;

/// Read int cell `id` as an i32.
pub(crate) fn load_i32(ctx: &mut FnCtx<'_>, id: u32) -> Result<String> {
    let Some(ptr) = cell_ptr(ctx, id)? else {
        anyhow::bail!("int cell {id} has no storage in {}", ctx.func.name);
    };
    Ok(load_word_i32(ctx, id, &ptr))
}

/// Store i32 `v` into int cell `id`.
pub(crate) fn store_i32(ctx: &mut FnCtx<'_>, id: u32, v: &str) -> Result<()> {
    if ctx.block().is_terminated() {
        return Ok(());
    }
    let Some(ptr) = cell_ptr(ctx, id)? else {
        anyhow::bail!("int cell {id} has no storage in {}", ctx.func.name);
    };
    store_word_i32(ctx, &ptr, v);
    Ok(())
}

/// The i32 of a Number (as a double) stored into int cell `id`. The facts
/// prove an exact int32, so `fptosi` is exact; check mode witnesses it. The
/// HIR's `x = undefined` release of a temp (which wpfacts skips: no read
/// observes it) and any other `undefined` enters as 0.
pub(crate) fn i32_of_stored_double(
    ctx: &mut FnCtx<'_>,
    id: u32,
    value: &str,
    rhs: Option<&Expr>,
) -> String {
    if matches!(rhs, Some(Expr::Undefined)) {
        return "0".to_string();
    }
    if let Some(int) = ctx.block().widened_i32_source(value) {
        witness_i32(ctx, id, &int);
        return int;
    }
    if is_toint(ctx, id) {
        // R-TOINT-USES: `undefined` and `null` (NaN-boxed words, NaNs as
        // doubles) enter as 0, an int32 Number as itself.
        if crate::verify_facts::enabled() {
            witness_toint(ctx, id, value);
        }
        return ctx.toint32_wrap(value);
    }
    witness(ctx, id, value);
    let int = ctx.block().fptosi(DOUBLE, value, I32);
    ctx.block().freeze(I32, &int)
}

/// The i32 of a value word (`bits`, an i64) stored into int cell `id`
/// through the generic slot door (`access::write_cell_bits`): parameter
/// seeds, capture write-backs, dead-zone ends. `undefined` enters as 0.
pub(crate) fn i32_of_stored_bits(ctx: &mut FnCtx<'_>, id: u32, bits: &str) -> String {
    if bits == crate::nanbox::TAG_UNDEFINED_I64 {
        return "0".to_string();
    }
    let d = ctx.block().bitcast_i64_to_double(bits);
    if crate::verify_facts::enabled() && is_toint(ctx, id) {
        witness_toint(ctx, id, &d);
    } else if crate::verify_facts::enabled() {
        // A NaN-boxed `undefined` is the one non-Number the slot doors may
        // carry (a hoisted placeholder no read observes).
        let undef = ctx
            .block()
            .icmp_eq(I64, bits, crate::nanbox::TAG_UNDEFINED_I64);
        let checked = ctx.block().select(I1, &undef, DOUBLE, "0.0", &d);
        witness(ctx, id, &checked);
    }
    ctx.toint32_wrap(&d)
}

/// `access::read_bits` arm: the cell as a Number word.
pub(crate) fn read_bits(ctx: &mut FnCtx<'_>, id: u32, ptr: &str) -> String {
    let v = load_word_i32(ctx, id, ptr);
    let d = ctx.block().sitofp(I32, &v, DOUBLE);
    ctx.block().bitcast_double_to_i64(&d)
}

/// `access::write_cell_bits` arm.
pub(crate) fn write_bits(ctx: &mut FnCtx<'_>, id: u32, ptr: &str, bits: &str) {
    let v = i32_of_stored_bits(ctx, id, bits);
    store_word_i32(ctx, ptr, &v);
}

/// The i32 to store for `value` and the value the assignment yields.
fn store_value(ctx: &mut FnCtx<'_>, id: u32, value: &Expr) -> Result<(String, LoweredValue)> {
    if matches!(value, Expr::Undefined) {
        let d = crate::expr::lower_expr(ctx, value)?;
        return Ok(("0".to_string(), LoweredValue::js_value(d)));
    }
    if let Some(lowered) = crate::expr::lower_expr_value(ctx, value)? {
        let v = match lowered.rep {
            NativeRep::I32 => {
                witness_i32(ctx, id, &lowered.value);
                lowered.value.clone()
            }
            NativeRep::F64 => i32_of_stored_double(ctx, id, &lowered.value, Some(value)),
            _ => {
                let d = crate::native_value::materialize_js_value(
                    ctx,
                    lowered,
                    crate::native_value::MaterializationReason::RuntimeApi,
                );
                let v = i32_of_stored_double(ctx, id, &d, Some(value));
                return Ok((v, LoweredValue::js_value(d)));
            }
        };
        return Ok((v, lowered));
    }
    let d = crate::expr::lower_expr(ctx, value)?;
    let v = i32_of_stored_double(ctx, id, &d, Some(value));
    Ok((v, LoweredValue::js_value(d)))
}

/// `LocalGet(id)` as a native i32.
pub(crate) fn lower_get(ctx: &mut FnCtx<'_>, id: u32) -> Result<LoweredValue> {
    let v = load_i32(ctx, id)?;
    let lowered = LoweredValue::i32(v);
    ctx.record_lowered_value(
        "LocalGet",
        Some(id),
        "int_cell.read_i32",
        &lowered,
        ValueRecord {
            bounds_state: None,
            alias_state: None,
            materialization_reason: None,
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: Vec::new(),
        },
    );
    Ok(lowered)
}

/// `LocalGet(id)` as a Number (a double).
pub(crate) fn lower_get_double(ctx: &mut FnCtx<'_>, id: u32) -> Result<String> {
    let v = load_i32(ctx, id)?;
    Ok(ctx.block().sitofp(I32, &v, DOUBLE))
}

/// `LocalSet(id, value)`: stores the i32 and yields the assigned value.
pub(crate) fn lower_set(ctx: &mut FnCtx<'_>, id: u32, value: &Expr) -> Result<LoweredValue> {
    crate::expr::invalidate_local_write_facts(ctx, id);
    let (v, result) = store_value(ctx, id, value)?;
    store_i32(ctx, id, &v)?;
    Ok(result)
}

/// `bind_lowered_value_to_local` arm: `v` (a double) is already lowered.
pub(crate) fn bind_double(ctx: &mut FnCtx<'_>, id: u32, v: &str, rhs: &Expr) -> Result<()> {
    let int = i32_of_stored_double(ctx, id, v, Some(rhs));
    store_i32(ctx, id, &int)
}

/// `x++` / `--x`: an i32 step. The interval proof keeps the result inside
/// int32, so no overflow check (check mode witnesses the stepped double).
pub(crate) fn lower_update(
    ctx: &mut FnCtx<'_>,
    id: u32,
    op: &UpdateOp,
    prefix: bool,
) -> Result<String> {
    crate::expr::invalidate_local_write_facts(ctx, id);
    // R-TOINT-USES admits no updated binding: `undefined++` is NaN, which the
    // toint cell would have entered as 0.
    debug_assert!(!is_toint(ctx, id), "update of toint cell {id}");
    let old = load_i32(ctx, id)?;
    let new = match op {
        UpdateOp::Increment => ctx.block().add(I32, &old, "1"),
        UpdateOp::Decrement => ctx.block().sub(I32, &old, "1"),
    };
    if crate::verify_facts::enabled() {
        let old_d = ctx.block().sitofp(I32, &old, DOUBLE);
        let stepped = match op {
            UpdateOp::Increment => ctx.block().fadd(&old_d, "1.0"),
            UpdateOp::Decrement => ctx.block().fsub(&old_d, "1.0"),
        };
        witness(ctx, id, &stepped);
    }
    store_i32(ctx, id, &new)?;
    let r = if prefix { new } else { old };
    Ok(ctx.block().sitofp(I32, &r, DOUBLE))
}
