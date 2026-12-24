//! Bindings the whole-program facts prove hold only Numbers.
//!
//! wpfacts' value flow is inclusion-based over every write the program can
//! make: each initializer and assignment, the `undefined` of a declaration
//! without one, the `undefined` a short call passes for a missing argument
//! (`perry-wpfacts` `solve/call_and_construct.rs`), and the ⊤ an escaping
//! function receives from unknown callers. A binding whose node holds the
//! Number primitive and nothing else (`ElisionFacts::number_inputs`) holds a
//! Number at every read, through every body variant.
//!
//! Such a binding owns no root slot, and each read is the slot's raw double,
//! on the footing of the field proof (`expr/wpfacts_access.rs`,
//! `FieldProof::number`): a Number has one encoding. A facts-verification
//! build checks every consumed claim, at the parameter entry and at each
//! store into a proven `let` (`accept_let_value`).
//!
//! A parameter the body never rebinds or mutates is a Number by construction:
//! its argument, a plain double, is its only write. A
//! `let` only answers `local_is_number` (`FnCtx::facts_number_locals`). It
//! does not join `number_by_construction_locals`, whose members also promise
//! that every write's operands are Numbers: `total += x.length` keeps
//! Number `total` while `x.length` may be `undefined`, and that write must
//! keep its guarded `+`.
//!
//! A parameter the body assigns or steps (`pos++`, `pos = end`) is a proven
//! `let` whose first write is the call's argument
//! (`facts_number_written_params`): the binding's node took that argument
//! from every entry and each of the body's writes, so the proof does not
//! depend on the body leaving the parameter alone. It joins the `let` set,
//! not the by-construction one: same slot, same reads, same witness at the
//! entry and at each store.
//!
//! A module binding (R-NUM-GLOBAL, `global_is_number`): the module's own
//! `let`, `const` or `var` whose node holds only Numbers. Its node takes every
//! write of the program as a local's does: the declarator, each assignment
//! and step in any function of the module, and nothing else, because no other
//! module can write it (ECMA-262 16.2.1.6.2: an import binding is immutable).
//! A read without a TDZ check in the HIR runs after the declarator
//! (`perry_hir::tdz_check`); a read with one throws before its value is used
//! while the slot still holds the sentinel. The binding keeps its storage,
//! the registered global slot, and its read path; it is no member of the
//! `let` set, whose members own a frame slot and no root. It only answers
//! `local_is_number`, so an operator takes its read as the raw double it is.
//! A verification build checks each store (`accept_let_value`).
//! A program with perry/thread agents is left out: they share the canonical
//! slot, and without the guard's cold call nothing makes a later read look at
//! it again.
//!
//! `PERRY_FACTS_NUMBER_LOCALS=0` turns the proof off for A/B comparison;
//! `PERRY_FACTS_NUMBER_GLOBALS=0` the module-binding part alone.

use std::collections::{HashMap, HashSet};

use perry_hir::{Param, Stmt};

use crate::types::{DOUBLE, I1, I64};

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_FACTS_NUMBER_LOCALS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// The plain parameters of `params` whose binding holds only Numbers: not a
/// rest parameter, no default initializer, not the hidden `arguments`
/// binding, not a cell.
fn number_param_candidates(
    facts: &super::ElisionFacts,
    params: &[Param],
    boxed_vars: &HashSet<u32>,
) -> Vec<u32> {
    if !enabled() || facts.number_inputs.is_empty() {
        return Vec::new();
    }
    params
        .iter()
        .filter(|p| {
            !p.is_rest
                && p.default.is_none()
                && p.arguments_object.is_none()
                && facts.number_inputs.contains(&p.id)
                && !boxed_vars.contains(&p.id)
        })
        .map(|p| p.id)
        .collect()
}

/// The parameters of `params` that enter as Numbers and stay one for the
/// whole `body`: never rebound, never mutated, so the entry conversion is the
/// only write the body sees.
pub(crate) fn facts_number_params(
    facts: &super::ElisionFacts,
    params: &[Param],
    body: &[Stmt],
    boxed_vars: &HashSet<u32>,
) -> HashSet<u32> {
    let candidates = number_param_candidates(facts, params, boxed_vars);
    if candidates.is_empty() {
        return HashSet::new();
    }
    let rebound = crate::collectors::reassigned_locals(body);
    candidates
        .into_iter()
        .filter(|id| !rebound.contains(id) && !crate::collectors::has_any_mutation(body, *id))
        .collect()
}

/// The parameters of `params` that `body` assigns or steps and that still
/// hold only Numbers (module docs). The binding's node is inclusion-based
/// over every write: each entry's argument (the `undefined` of a short call
/// and the ⊤ of an unknown caller included) and each assignment of the body,
/// so a member holds a Number at every read whatever the body writes. Each
/// is a proven `let` from here on: the caller adds the set to its `let` set
/// before the root slots are bound.
///
/// Left out by shape, each keeping its slot and guarded lowering:
/// - a `resumable` body (generator, async, their step and resume frames),
///   whose parameters may live in saved state;
/// - a sloppy body with a mapped `arguments` object, whose indices alias its
///   parameters;
/// - a parameter redeclared in the body (`var p`, a catch binding of its id):
///   only plain assignments and steps are the `let` store path;
/// - a destructuring parameter (`Param::is_pattern`): every member is a plain
///   identifier parameter by this filter, whether or not the body can name
///   the pattern's hidden binding.
pub(crate) fn facts_number_written_params(
    facts: &super::ElisionFacts,
    params: &[Param],
    body: &[Stmt],
    boxed_vars: &HashSet<u32>,
    resumable: bool,
) -> HashSet<u32> {
    if resumable || !super::arguments::mapped_arguments_params(params).is_empty() {
        return HashSet::new();
    }
    let candidates = number_param_candidates(facts, params, boxed_vars);
    if candidates.is_empty() {
        return HashSet::new();
    }
    let plain: HashSet<u32> = params
        .iter()
        .filter(|p| !p.is_pattern())
        .map(|p| p.id)
        .collect();
    let rebound = crate::collectors::reassigned_locals(body);
    candidates
        .into_iter()
        .filter(|id| {
            plain.contains(id)
                && rebound.contains(id)
                && !crate::collectors::declares_local(body, *id)
        })
        .collect()
}

/// The `let` bindings declared in `body` that hold only Numbers. A boxed
/// binding lives in a heap cell and a module global in its global slot; both
/// keep their own read path.
pub(crate) fn facts_number_lets(
    facts: &super::ElisionFacts,
    body: &[Stmt],
    boxed_vars: &HashSet<u32>,
    module_globals: &HashMap<u32, String>,
) -> HashSet<u32> {
    if !enabled() || facts.number_inputs.is_empty() {
        return HashSet::new();
    }
    let mut lets = HashSet::new();
    crate::collectors::collect_let_ids(body, &mut lets);
    lets.retain(|id| {
        facts.number_inputs.contains(id)
            && !boxed_vars.contains(id)
            && !module_globals.contains_key(id)
    });
    lets
}

/// R-NUM-GLOBAL: `PERRY_FACTS_NUMBER_GLOBALS=0` turns the module-binding
/// proof off for A/B comparison (it is also off with
/// `PERRY_FACTS_NUMBER_LOCALS=0`).
pub(crate) fn globals_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    enabled()
        && *ON.get_or_init(|| {
            !matches!(
                std::env::var("PERRY_FACTS_NUMBER_GLOBALS").as_deref(),
                Ok("0") | Ok("off") | Ok("false")
            )
        })
}

/// R-NUM-GLOBAL (module docs): `id` is a binding this module declares, kept
/// in its own global slot, whose node holds only Numbers. A binding another
/// module declares (`Module::imported_globals`) is not asked: its node
/// belongs to the declaring module's facts.
pub(crate) fn global_is_number(ctx: &crate::expr::FnCtx<'_>, id: u32) -> bool {
    if !ctx.wpfacts.number_inputs.contains(&id)
        || !globals_enabled()
        || ctx.program_has_thread_agents
    {
        return false;
    }
    ctx.module_globals.get(&id).is_some_and(|name| {
        name.strip_prefix("perry_global_")
            .and_then(|rest| rest.strip_prefix(ctx.strings.module_prefix()))
            .and_then(|rest| rest.strip_prefix("__"))
            .is_some_and(|rest| rest.parse::<u32>() == Ok(id))
    })
}

/// R-NUM-UNDEF-LOCAL: `PERRY_FACTS_NUM_UNDEF_LOCALS=0` turns the
/// Number-or-`undefined` local proof off for A/B comparison (it is also off
/// with `PERRY_FACTS_NUMBER_LOCALS=0`).
pub(crate) fn undef_locals_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    enabled()
        && *ON.get_or_init(|| {
            !matches!(
                std::env::var("PERRY_FACTS_NUM_UNDEF_LOCALS").as_deref(),
                Ok("0") | Ok("off") | Ok("false")
            )
        })
}

/// R-NUM-UNDEF-LOCAL: the `let` bindings declared in `body` whose facts node
/// holds only Number and `undefined` (`ElisionFacts::undef_number_inputs`).
/// Neither kind is a heap pointer, so such a binding owns no root slot. Its
/// reads keep their lowering; an IEEE operand of one converts with the
/// element reads' test (`expr::facts_number::operand`).
pub(crate) fn number_or_undefined_lets(
    facts: &super::ElisionFacts,
    body: &[Stmt],
    boxed_vars: &HashSet<u32>,
    module_globals: &HashMap<u32, String>,
) -> HashSet<u32> {
    if !undef_locals_enabled() || facts.undef_number_inputs.is_empty() {
        return HashSet::new();
    }
    let mut lets = HashSet::new();
    crate::collectors::collect_let_ids(body, &mut lets);
    lets.retain(|id| {
        facts.undef_number_inputs.contains(id)
            && !boxed_vars.contains(id)
            && !module_globals.contains_key(id)
    });
    lets
}

/// Record that this body consumes the facts' Number proof for `id`.
fn note_consumed(id: u32) {
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::NumberInput,
        || serde_json::json!({ "local": id }),
    );
    crate::facts_consumed::used();
}

/// A facts-verification build checks the claim where it is consumed: the
/// value is a plain Number, or the witness reports the binding.
fn emit_witness(ctx: &mut crate::expr::FnCtx<'_>, value: &str, id: u32) {
    if !crate::verify_facts::enabled() {
        return;
    }
    let bits = ctx.block().bitcast_double_to_i64(value);
    let number = super::emit_plain_number_bits_test(ctx.block(), &bits);
    crate::stmt::indexed_owner_loop::verify_number_input(ctx, &number, value, id);
}

/// At body entry, after the parameters are bound: each proven parameter's
/// converted argument is a plain Number. `written` are the parameters the
/// body also writes (`facts_number_written_params`): the same claim, checked
/// at the same place.
pub(crate) fn emit_param_witnesses(
    ctx: &mut crate::expr::FnCtx<'_>,
    params: &HashSet<u32>,
    written: &HashSet<u32>,
) {
    let mut ids: Vec<u32> = params.union(written).copied().collect();
    ids.sort_unstable();
    for id in ids {
        note_consumed(id);
        if !crate::verify_facts::enabled() {
            continue;
        }
        let Some(slot) = ctx.locals.get(&id).cloned() else {
            continue;
        };
        let value = ctx.block().load(DOUBLE, &slot);
        emit_witness(ctx, &value, id);
    }
}

/// The value a write stores into a proven `let`, unchanged: a Number has one
/// encoding, as for the field proof. A verification build checks it here.
pub(crate) fn accept_let_value(
    ctx: &mut crate::expr::FnCtx<'_>,
    id: u32,
    source: &perry_hir::Expr,
    value: String,
) -> String {
    let number = ctx.facts_number_locals.contains(&id) || global_is_number(ctx, id);
    if !number
        && !ctx.facts_int32_locals.contains(&id)
        && !super::facts_int32_locals::checked(ctx, id)
    {
        return value;
    }
    // The HIR's release of an initialized const (`IteratorRecordPlan::release`
    // clears a destructuring temp with `x = undefined` after its last read)
    // is not a value of the binding: wpfacts skips exactly this write
    // (`gen_expr/bindings.rs`, `LocalSet` of `Undefined` into an initialized const).
    // The other is a `var`'s hoisted placeholder (`Let { init: Some(Undefined) }`)
    // that no read observes: wpfacts leaves it out (R-VAR-INIT,
    // `webs::var_init_dead`), and the slot is written again before any read.
    // Any other `undefined` write would have put UNDEF in the binding's node,
    // so a proven binding meets a literal `undefined` only in these two.
    if matches!(source, perry_hir::Expr::Undefined) {
        return value;
    }
    super::facts_int32_locals::witness(ctx, &value, id);
    if !number {
        return value;
    }
    note_consumed(id);
    emit_witness(ctx, &value, id);
    value
}

/// R-NUM-CELL: `PERRY_FACTS_NUMBER_CELLS=0` turns the cell proof off for A/B
/// comparison (it is also off with `PERRY_FACTS_NUMBER_LOCALS=0`).
pub(crate) fn cells_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    enabled()
        && *ON.get_or_init(|| {
            !matches!(
                std::env::var("PERRY_FACTS_NUMBER_CELLS").as_deref(),
                Ok("0") | Ok("off") | Ok("false")
            )
        })
}

/// R-NUM-CELL: the boxed or captured bindings of a body whose facts node
/// holds the Number primitive, alone or with `undefined` (`undef_number_inputs`;
/// a hoisted `var` holds `undefined` before its initializer runs, and wpfacts
/// keeps that placeholder in the node). wpfacts' node for a binding is shared by
/// the declaring function and every closure that captures it, and it takes
/// every write the program can make through any of them (and the `undefined`
/// of a declaration without an initializer), so the cell holds a Number at
/// every read, wherever it is read. The cell keeps its storage (box, scope
/// slot or capture); only the code around it changes: a read is the cell's
/// raw double, `++`/`--` is a load, an add and a store, and a store needs no
/// write barrier, since neither the value it drops nor the value it writes is
/// ever a heap pointer. A cell that may hold `undefined` steps through the
/// exact ToNumeric of its two kinds (`undefined` gives NaN) and is not a Number
/// at a read (`cell_is_number`). Module globals keep their own storage and path.
///
/// A defaulted parameter is left out of the body that applies its default: its
/// node holds the value after the default, and that body first tests the raw
/// argument. `own` holds the cells made in this body, a constructor inlined at
/// its `new` or `super()` included, so each defaulted parameter in it gets its
/// default here. A captured one gets it here only if `body` assigns it (an
/// async function's step closure); any other closure over it only sees the
/// defaulted value and keeps the proof.
pub(crate) fn facts_number_cells(
    facts: &super::ElisionFacts,
    own: impl IntoIterator<Item = u32>,
    captured: impl IntoIterator<Item = u32>,
    body: &[Stmt],
    defaulted_params: &HashSet<u32>,
    module_globals: &HashMap<u32, String>,
    scope_map: &crate::scope_env::ScopeMap,
) -> HashSet<u32> {
    if !cells_enabled() || facts.undef_number_inputs.is_empty() {
        return HashSet::new();
    }
    // An int cell (R-INT-CELL) holds its i32 word, not a raw double.
    let mut cells: HashSet<u32> = own
        .into_iter()
        .filter(|id| !defaulted_params.contains(id))
        .chain(captured)
        .filter(|id| {
            facts.undef_number_inputs.contains(id)
                && !module_globals.contains_key(id)
                && !scope_map.slot(*id).is_some_and(|s| s.int32)
        })
        .collect();
    if cells.iter().any(|id| defaulted_params.contains(id)) {
        perry_hir::tdz_check::for_each_stmts_expr_shallow(body, &mut |e| {
            if let perry_hir::Expr::LocalSet(id, _) = e {
                if defaulted_params.contains(id) {
                    cells.remove(id);
                }
            }
        });
    }
    cells
}

/// The cell holds a Number at every read (not `undefined` too).
pub(crate) fn cell_is_number(ctx: &crate::expr::FnCtx<'_>, id: u32) -> bool {
    ctx.facts_number_cells.contains(&id) && ctx.wpfacts.number_inputs.contains(&id)
}

/// A value read from or stored into a cell of `facts_number_cells`: records
/// the consumed proof; a verification build checks the value is a plain
/// Number, or `undefined` when the facts admit it.
pub(crate) fn accept_cell_value(ctx: &mut crate::expr::FnCtx<'_>, id: u32, value: &str) {
    note_consumed(id);
    if !crate::verify_facts::enabled() {
        return;
    }
    let bits = ctx.block().bitcast_double_to_i64(value);
    let mut ok = super::emit_plain_number_bits_test(ctx.block(), &bits);
    if !cell_is_number(ctx, id) {
        let undef = ctx
            .block()
            .icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
        ok = ctx.block().or(I1, &ok, &undef);
    }
    crate::stmt::indexed_owner_loop::verify_number_input(ctx, &ok, value, id);
}

/// ToNumeric of a cell value proven Number or `undefined`: the Number itself,
/// NaN for `undefined` (whose NaN-box is a NaN with a payload). Exact on the
/// proven set; no other kind reaches it.
pub(crate) fn cell_to_number(ctx: &mut crate::expr::FnCtx<'_>, id: u32, value: &str) -> String {
    if cell_is_number(ctx, id) {
        return value.to_string();
    }
    let blk = ctx.block();
    let nan = blk.fcmp("uno", value, value);
    blk.select(I1, &nan, DOUBLE, "0x7FF8000000000000", value)
}

/// The empty set, for bodies that take no facts-proven `let`s.
pub(crate) fn none() -> &'static HashSet<u32> {
    static NONE: std::sync::OnceLock<HashSet<u32>> = std::sync::OnceLock::new();
    NONE.get_or_init(HashSet::new)
}
