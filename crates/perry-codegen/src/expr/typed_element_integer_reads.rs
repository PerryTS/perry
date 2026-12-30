use super::*;
use crate::expr::record_value::ValueRecord;
use crate::expr::ta_element_read::AddressedKind;

/// R-TA-I32-LEAF: an element read that is an operand of a bitwise operator
/// (`| & ^ << >> >>>`, `~`), at a site whose receiver kind this lowering
/// selects (`selected_kind`: a facts-proven or binding kind) and is an integer
/// kind. The admitted read yields the element as int32 directly (Int8/Int16
/// sign-extended, Uint8/Uint16 zero-extended, Int32 and Uint32 as their
/// bits: ToInt32 of a Uint32 element is its bits). Every other case leaves
/// through the shared `[[Get]]` exit and the operator's own ToInt32
/// (`js_number_coerce`, then the wrap), exact for every value.
/// R-TA-I32-LEAF: `try_lower_read_i32` lowers this read (its own gate), so
/// the i32 chain may take the read as a 32-bit leaf. A non-index key (`1.5`,
/// `-1`, `NaN`) is admitted too: the lane's address test checks that the key
/// is an integer in range, and every other key takes the `[[Get]]` exit.
pub(crate) fn read_i32_is_lowerable(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> bool {
    selected_kind(ctx, object, element_offset)
        .is_some_and(|(kind, _)| is_int_kind(kind) && key_is_element_candidate(ctx, index))
}

pub(crate) fn try_lower_read_i32(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Result<Option<String>> {
    let Some((kind, proven)) = selected_kind(ctx, object, element_offset) else {
        return Ok(None);
    };
    if !is_int_kind(kind) || !key_is_element_candidate(ctx, index) {
        return Ok(None);
    }
    let integer_index =
        super::super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let (hoisted, in_range) = hoisted_for(ctx, object, index, kind);
    let held = held_for(ctx, object, kind, proven);
    let in_bounds = fixed_in_bounds(ctx, object, element_offset, proven);
    let fixed = fixed_for(ctx, object, kind, proven);
    with_receiver_and_key(ctx, object, index, |ctx, boxed, key| {
        let slow = ctx.new_cold_block("tael.i32.slow");
        let done = ctx.new_block("tael.i32.done");
        let slow_l = ctx.block_label(slow);
        let done_l = ctx.block_label(done);
        let admit = Admit {
            kind,
            integer_index,
            proven,
            hoisted: hoisted.as_ref(),
            in_range,
            drop_bounds: sabotaged("r1"),
            in_bounds,
            held: held.clone(),
            fixed,
        };
        let ptr = emit_admitted_address(ctx, boxed, key, &admit, &slow_l);
        let lane = emit_int_lane(ctx.block(), &ptr, kind, I32, LaneMem::Plain);
        let fast_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = slow;
        let wrapped = if quiet_miss(kind, proven, key, integer_index) {
            // R-TA-OOB-QUIET: ToInt32(ToNumber(undefined)) = 0.
            "0".to_string()
        } else {
            let _fallback_decision = crate::fallback_diag::decision(
                "typed element guard declined; complete dynamic indexed semantics required",
                "receiver brand/index/value admissibility",
            );
            let key = key.number(ctx);
            let fallback = ctx.block().call(
                DOUBLE,
                "js_dyn_index_get",
                &[(DOUBLE, boxed), (DOUBLE, &key)],
            );
            // Check mode: a read the facts prove a Number (never `undefined`)
            // may be an i32 chain leaf under `+ - *` (R-TA-KIND-READ); the
            // complete read must then give a plain Number.
            if let Some(fact) = super::super::facts_canonical::element(ctx, element_offset) {
                super::super::facts_canonical::witness(ctx, &fallback, fact, "typed i32 read")?;
            }
            let number = ctx
                .block()
                .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &fallback)]);
            ctx.block().toint32(&number)
        };
        let slow_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = done;
        let value = ctx
            .block()
            .phi(I32, &[(&lane, &fast_end), (&wrapped, &slow_end)]);
        ctx.record_lowered_value(
            "TypedArrayGet",
            None,
            "TypedArrayGet.int_kind_i32",
            &crate::native_value::LoweredValue::i32(value.clone()),
            ValueRecord {
                bounds_state: None,
                alias_state: None,
                materialization_reason: None,
                emitted_inbounds: false,
                emitted_noalias: false,
                notes: vec![format!("kind={kind}"), proof_note(proven).to_string()],
            },
        );
        Ok(Some(value))
    })
}

/// One side of an R-TA-INT-CMP compare.
enum IntOperand<'e> {
    /// `object[index]` of an integer kind; `object` and `index` are each a
    /// binding read or a numeric literal.
    Element {
        object: &'e Expr,
        index: &'e Expr,
        kind: u8,
        proven: Proof,
    },
    /// An integer Number: a literal, or a module `const` the facts prove one
    /// integer (`facts_const_number`), whose read is still lowered in order
    /// (its dead-zone check).
    Constant(i64, Option<&'e Expr>),
    /// R-INT-CMP-U8: `object[index]` of an integer kind where `object` is a
    /// binding the declaration-selected tier reads (`ta_element_read`: a
    /// declared `Uint8Array`, `Buffer`, `Int8Array`, ... local, parameter or
    /// module binding). The read keeps that tier's admission.
    Declared {
        object: &'e Expr,
        index: &'e Expr,
        kind: u8,
    },
    /// A binding read whose every value is an integer of a proven range
    /// (`range_facts::int_range_expr`), such as `const k = x & 4095`. Its
    /// Number is that integer, so its i64 is exact.
    Ranged(&'e Expr),
}

/// Re-evaluating it is unobservable and yields the same value: a binding
/// read (no user code, no write) or a literal.
fn reevaluable(e: &Expr) -> bool {
    matches!(e, Expr::LocalGet(_) | Expr::Integer(_) | Expr::Number(_))
}

/// A sum or difference of binding reads and literals, nested to any depth.
fn sum_of_reevaluable(e: &Expr) -> bool {
    match e {
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub,
            left,
            right,
            ..
        } => {
            (reevaluable(left) || sum_of_reevaluable(left))
                && (reevaluable(right) || sum_of_reevaluable(right))
        }
        _ => false,
    }
}

/// A key whose second evaluation is unobservable: [`reevaluable`], or a sum
/// or difference of such parts that is Number arithmetic on every evaluation
/// (`key_is_number`: no operand can be a string or an object, so neither
/// evaluation runs user code or allocates).
fn reevaluable_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    reevaluable(index)
        || (sum_of_reevaluable(index) && super::super::ta_element_read::key_is_number(ctx, index))
}

/// Negative control for the R-INT-CMP-U8 fixtures
/// (`tests/parity/language/typed-array/int-cmp-*.ts`):
/// `PERRY_INT_CMP_SABOTAGE=unsigned` compares every kind unsigned (the
/// Int8Array case must differ from node), `=bounds` drops the declared
/// read's bounds test (the out-of-bounds case must differ).
fn int_cmp_sabotage(rule: &str) -> bool {
    std::env::var("PERRY_INT_CMP_SABOTAGE").as_deref() == Ok(rule)
}

const SAFE_INTEGER: f64 = 9_007_199_254_740_992.0;

fn int_operand<'e>(ctx: &FnCtx<'_>, e: &'e Expr) -> Option<IntOperand<'e>> {
    let read = match e {
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        }
        | Expr::Uint8ArrayGet {
            array: object,
            index,
            element_offset,
        }
        | Expr::BufferIndexGet {
            buffer: object,
            index,
            element_offset,
        } => Some((object.as_ref(), index.as_ref(), *element_offset)),
        _ => None,
    };
    if let Some((object, index, element_offset)) = read {
        if !reevaluable(object) || !reevaluable_key(ctx, index) {
            return None;
        }
        if let Some((kind, proven)) = selected_kind(ctx, object, element_offset) {
            if !is_int_kind(kind) || !key_is_element_candidate(ctx, index) {
                return None;
            }
            return Some(IntOperand::Element {
                object,
                index,
                kind,
                proven,
            });
        }
        // The declaration-selected tier (`ta_element_read::applies`).
        let kind = super::super::ta_element_read::receiver_kind(ctx, object)?;
        if !is_int_kind(kind) || super::super::compare::is_proven_symbol_expr(ctx, index) {
            return None;
        }
        return Some(IntOperand::Declared {
            object,
            index,
            kind,
        });
    }
    match e {
        Expr::Integer(n) if (*n as f64).abs() <= SAFE_INTEGER => {
            Some(IntOperand::Constant(*n, None))
        }
        Expr::Number(n) if n.is_finite() && n.fract() == 0.0 && n.abs() <= SAFE_INTEGER => {
            Some(IntOperand::Constant(*n as i64, None))
        }
        Expr::LocalGet(id) => super::super::literals_vars::facts_const_number::value(ctx, *id)
            .filter(|n| (*n as f64).abs() <= SAFE_INTEGER)
            .map(|n| IntOperand::Constant(n, Some(e)))
            .or_else(|| {
                super::super::range_facts::int_range_expr(ctx, e)
                    .filter(|r| {
                        int_cmp_ranged()
                            && (r.min as f64).abs() <= SAFE_INTEGER
                            && (r.max as f64).abs() <= SAFE_INTEGER
                    })
                    .map(|_| IntOperand::Ranged(e))
            }),
        _ => None,
    }
}

/// `PERRY_INT_CMP_RANGED=0` keeps a ranged binding read off the integer
/// compare (the element is then compared as a double).
fn int_cmp_ranged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_INT_CMP_RANGED"))
}

/// R-TA-INT-CMP: a compare whose operands are integer-kind element reads, or
/// one such read and an integer constant. Both operands are Numbers whenever
/// every read is admitted inline, and integers, so every operator (`===`,
/// `==`, `!==`, `!=`, `<`, `<=`, `>`, `>=`) is one signed `icmp` of the
/// elements widened to i64 (no NaN, no -0 can occur). The operands' parts
/// are evaluated in order, each read admitted (owner, integral key, bounds)
/// and loaded before the next operand is evaluated. Any guard failing sends
/// the whole compare to its existing lowering (`slow_boxed`, the boxed
/// compare without this rule), which evaluates the
/// operands again in order: every part is a binding read or a literal, and
/// what ran before the failing guard (reads, pure tests, loads) has no
/// effect, so the second evaluation is the only observable one. Returns the
/// result as `i1`.
pub(crate) fn try_lower_int_compare<'f>(
    ctx: &mut FnCtx<'f>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
    slow_boxed: impl FnOnce(&mut FnCtx<'f>) -> Result<String>,
) -> Result<Option<String>> {
    let Some(arms) = int_compare_arms(ctx, op, left, right, slow_boxed)? else {
        return Ok(None);
    };
    let done = ctx.new_block("tael.icmp.done");
    let done_l = ctx.block_label(done);
    ctx.func.blocks_mut()[arms.fast_block].br(&done_l);
    ctx.block().br(&done_l);
    ctx.current_block = done;
    let result = ctx.block().phi(
        I1,
        &[
            (&arms.fast_bit, &arms.fast_end),
            (&arms.slow_bit, &arms.slow_end),
        ],
    );
    let mut notes = arms.notes;
    notes.push(format!("op={op:?}"));
    ctx.record_lowered_value(
        "Compare",
        None,
        "ordinary_expr_value.typed_element_int_compare_i1",
        &crate::native_value::LoweredValue::i1(result.clone()),
        ValueRecord {
            bounds_state: None,
            alias_state: None,
            materialization_reason: None,
            emitted_inbounds: false,
            emitted_noalias: false,
            notes,
        },
    );
    Ok(Some(result))
}

/// R-TA-INT-CMP-BRANCH: [`try_lower_int_compare`] as the test of a branch.
/// Each arm branches on its own bit to `then_l` / `else_l`, so the inline
/// arm's `icmp` is the branch condition itself: no `i1` join for the slow
/// arm (out-of-bounds, a miss of the receiver test) to materialize on the
/// inline path. The same operands are evaluated in the same order with the
/// same results; only where the two bits meet changes. False (nothing
/// emitted) when the rule does not apply. `PERRY_INT_CMP_BRANCH=0` keeps the
/// joined bit.
pub(crate) fn try_branch_int_compare<'f>(
    ctx: &mut FnCtx<'f>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
    slow_boxed: impl FnOnce(&mut FnCtx<'f>) -> Result<String>,
    then_l: &str,
    else_l: &str,
) -> Result<bool> {
    if !int_cmp_branch() {
        return Ok(false);
    }
    let Some(arms) = int_compare_arms(ctx, op, left, right, slow_boxed)? else {
        return Ok(false);
    };
    ctx.func.blocks_mut()[arms.fast_block].cond_br(&arms.fast_bit, then_l, else_l);
    ctx.block().cond_br(&arms.slow_bit, then_l, else_l);
    Ok(true)
}

/// `PERRY_NOPOLL_DECLARED=0`: a declared receiver's element compare inside a
/// call-free loop copy keeps its per-access admission instead of the
/// receiver the copy admitted at its entry.
fn hoisted_declared() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_NOPOLL_DECLARED"))
}

/// `PERRY_INT_CMP_BRANCH=0`: an `if` over an integer element compare tests
/// the joined bit (the lowering before R-TA-INT-CMP-BRANCH).
fn int_cmp_branch() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_INT_CMP_BRANCH"))
}

/// The two arms of an integer element compare, both left open: the inline
/// arm ends in `fast_block` (its label `fast_end`) with `fast_bit`; the slow
/// arm is the current block (label `slow_end`) with `slow_bit`.
struct IntCompareArms {
    fast_block: usize,
    fast_bit: String,
    fast_end: String,
    slow_bit: String,
    slow_end: String,
    notes: Vec<String>,
}

/// R-TA-OOB-QUIET of a compare: every operand's guard fails only for
/// `undefined` (the caller tests each read), and one `undefined` decides the
/// result. A relational operator is false (NaN). Equality is decided when
/// the other operand is an integer; two reads may both miss, and
/// `undefined === undefined`. The operands behind the failing guard are not
/// evaluated, so none may throw (a binding in its dead zone).
fn quiet_compare(ctx: &FnCtx<'_>, op: CompareOp, l: &IntOperand<'_>, r: &IntOperand<'_>) -> bool {
    let settled = |e: &Expr| {
        matches!(e, Expr::LocalGet(id)
        if !ctx.strings.tdz_seeded.contains(id) && !ctx.module_globals.contains_key(id))
    };
    let constant = match (l, r) {
        (IntOperand::Element { .. }, IntOperand::Element { object, index, .. }) => {
            return matches!(
                op,
                CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge
            ) && settled(object)
                && local_reads_settled(index, &settled);
        }
        (IntOperand::Element { .. }, other) => other,
        // The constant is evaluated ahead of the read.
        (IntOperand::Constant(..) | IntOperand::Ranged(_), IntOperand::Element { .. }) => {
            return true;
        }
        _ => return false,
    };
    match constant {
        IntOperand::Constant(_, read) => read.is_none_or(settled),
        IntOperand::Ranged(read) => settled(read),
        IntOperand::Element { .. } | IntOperand::Declared { .. } => false,
    }
}

/// Every binding a [`reevaluable_key`] reads passes `settled`.
fn local_reads_settled(e: &Expr, settled: &dyn Fn(&Expr) -> bool) -> bool {
    match e {
        Expr::Binary { left, right, .. } => {
            local_reads_settled(left, settled) && local_reads_settled(right, settled)
        }
        Expr::Integer(_) | Expr::Number(_) => true,
        _ => settled(e),
    }
}

fn int_compare_arms<'f>(
    ctx: &mut FnCtx<'f>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
    slow_boxed: impl FnOnce(&mut FnCtx<'f>) -> Result<String>,
) -> Result<Option<IntCompareArms>> {
    if ctx.disable_buffer_fast_path || ctx.ta_int_cmp_off {
        return Ok(None);
    }
    let Some(l) = int_operand(ctx, left) else {
        return Ok(None);
    };
    let Some(r) = int_operand(ctx, right) else {
        return Ok(None);
    };
    if matches!(
        (&l, &r),
        (
            IntOperand::Constant(..) | IntOperand::Ranged(_),
            IntOperand::Constant(..) | IntOperand::Ranged(_)
        )
    ) {
        return Ok(None);
    }
    let pred = match op {
        CompareOp::Eq | CompareOp::LooseEq => "eq",
        CompareOp::Ne | CompareOp::LooseNe => "ne",
        CompareOp::Lt => "slt",
        CompareOp::Le => "sle",
        CompareOp::Gt => "sgt",
        CompareOp::Ge => "sge",
    };
    let slow = ctx.new_cold_block("tael.icmp.slow");
    let slow_l = ctx.block_label(slow);
    let mut lanes = Vec::with_capacity(2);
    let mut notes = Vec::new();
    let mut quiet = quiet_compare(ctx, op, &l, &r);
    for operand in [&l, &r] {
        match operand {
            IntOperand::Element {
                object,
                index,
                kind,
                proven,
            } => {
                let integer_index =
                    super::super::index_get::numeric_index_has_integer_array_index_proof(
                        ctx, index,
                    );
                let (hoisted, in_range) = hoisted_for(ctx, object, index, *kind);
                let held = held_for(ctx, object, *kind, *proven);
                let boxed = super::super::lower_expr(ctx, object)?;
                let key = lower_key(ctx, index, integer_key(ctx, index))?;
                let admit = Admit {
                    kind: *kind,
                    integer_index,
                    proven: *proven,
                    hoisted: hoisted.as_ref(),
                    in_range,
                    drop_bounds: sabotaged("r2"),
                    in_bounds: false,
                    held,
                    fixed: fixed_for(ctx, object, *kind, *proven),
                };
                quiet &= quiet_miss(*kind, *proven, &key, integer_index);
                let ptr = emit_admitted_address(ctx, &boxed, &key, &admit, &slow_l);
                lanes.push(emit_int_lane(ctx.block(), &ptr, *kind, I64, LaneMem::Plain));
                notes.push(format!("kind={kind}"));
                notes.push(proof_note(*proven).to_string());
            }
            IntOperand::Declared {
                object,
                index,
                kind,
            } if hoisted_declared() && hoisted_for(ctx, object, index, *kind).0.is_some() => {
                // R-NOPOLL-DECLARED: the enclosing call-free copy admitted
                // the receiver once at its entry (owner or plain view of the
                // kind, else the whole loop runs generic) and holds its length
                // and element base: the read is the bounds test and the load,
                // with no per-access receiver test or proof state.
                let integer_index =
                    super::super::index_get::numeric_index_has_integer_array_index_proof(
                        ctx, index,
                    );
                let (hoisted, in_range) = hoisted_for(ctx, object, index, *kind);
                let boxed = super::super::lower_expr(ctx, object)?;
                let key = lower_key(ctx, index, integer_key(ctx, index))?;
                let admit = Admit {
                    kind: *kind,
                    integer_index,
                    proven: Proof::Brand,
                    hoisted: hoisted.as_ref(),
                    in_range,
                    drop_bounds: sabotaged("r2"),
                    in_bounds: false,
                    held: None,
                    fixed: None,
                };
                let ptr = emit_admitted_address(ctx, &boxed, &key, &admit, &slow_l);
                lanes.push(emit_int_lane(ctx.block(), &ptr, *kind, I64, LaneMem::Plain));
                notes.push(format!("kind={kind}"));
                notes.push("declared;hoisted".to_string());
            }
            IntOperand::Declared {
                object,
                index,
                kind,
            } => {
                let integer_index =
                    super::super::index_get::numeric_index_has_integer_array_index_proof(
                        ctx, index,
                    );
                let boxed = super::super::lower_expr(ctx, object)?;
                let key = super::super::lower_expr(ctx, index)?;
                let ptr = super::super::ta_element_read::emit_address_or_miss(
                    ctx,
                    object,
                    &boxed,
                    &key,
                    AddressedKind {
                        kind: *kind,
                        integer_index,
                    },
                    &slow_l,
                    sabotaged("r2") || int_cmp_sabotage("bounds"),
                );
                lanes.push(emit_int_lane(
                    ctx.block(),
                    &ptr,
                    *kind,
                    I64,
                    LaneMem::shared(),
                ));
                notes.push(format!("kind={kind}"));
                notes.push("declared".to_string());
            }
            IntOperand::Constant(value, read) => {
                if let Some(read) = read {
                    super::super::lower_expr(ctx, read)?;
                }
                lanes.push(value.to_string());
            }
            IntOperand::Ranged(read) => {
                let d = super::super::lower_expr(ctx, read)?;
                let blk = ctx.block();
                let k = match blk.exact_double_source(&d) {
                    Some(k) => k,
                    None => blk.fptosi(DOUBLE, &d, I64),
                };
                lanes.push(k);
                notes.push("ranged".to_string());
            }
        }
    }
    let pred = if int_cmp_sabotage("unsigned") {
        pred.replace('s', "u")
    } else {
        pred.to_string()
    };
    let blk = ctx.block();
    let bit = blk.fresh_reg();
    blk.emit_raw(format!(
        "{bit} = icmp {pred} i64 {}, {}",
        lanes[0], lanes[1]
    ));
    let fast_end = blk.label.clone();
    let fast_block = ctx.current_block;
    ctx.current_block = slow;
    if quiet {
        let missed = matches!(op, CompareOp::Ne | CompareOp::LooseNe);
        return Ok(Some(IntCompareArms {
            fast_block,
            fast_bit: bit,
            fast_end,
            slow_bit: missed.to_string(),
            slow_end: slow_l,
            notes,
        }));
    }
    // The slow path is the compare's lowering without this rule: it must not
    // take the rule again (it would re-enter here for the same compare and never end).
    let was_off = std::mem::replace(&mut ctx.ta_int_cmp_off, true);
    let boxed = slow_boxed(ctx);
    ctx.ta_int_cmp_off = was_off;
    let boxed = boxed?;
    let bits = ctx.block().bitcast_double_to_i64(&boxed);
    let slow_bit = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
    let slow_end = ctx.block().label.clone();
    Ok(Some(IntCompareArms {
        fast_block,
        fast_bit: bit,
        fast_end,
        slow_bit,
        slow_end,
        notes,
    }))
}

/// An element read of a declared typed array, or an immutable binding of one.
/// A selection hint only: the relational lowering below is exact for every
/// value, so a wrong hint costs speed, never an answer.
pub(crate) fn yields_element(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. } => {
            declared_kind(ctx, object).is_some_and(|kind| !is_bigint(kind))
        }
        Expr::LocalGet(id) => ctx.typed_element_locals.contains(id),
        _ => false,
    }
}

/// `x < n` (and `<=`, `>`, `>=`) where `x` is an element read and `n` a raw
/// double: the ordered case is one `fcmp`; the unordered case (NaN, undefined
/// or any NaN-boxed value) takes the runtime relational helper.
pub(crate) fn try_lower_relational(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<String>> {
    let (pred, helper) = match op {
        CompareOp::Lt => ("olt", "js_rel_lt"),
        CompareOp::Le => ("ole", "js_rel_le"),
        CompareOp::Gt => ("ogt", "js_rel_gt"),
        CompareOp::Ge => ("oge", "js_rel_ge"),
        _ => return Ok(None),
    };
    if let Some(bit) = super::super::int_or_miss::try_lower_relational(ctx, op, left, right)? {
        return Ok(Some(bit));
    }
    if let Some(bit) = super::super::oob_nan::try_lower_relational(ctx, pred, helper, left, right)?
    {
        return Ok(Some(bit));
    }
    let number = |ctx: &FnCtx<'_>, e: &Expr| {
        crate::type_analysis::is_numeric_expr(ctx, e)
            && !crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(ctx, e)
            && crate::type_analysis::expr_produces_canonical_raw_f64(ctx, e)
    };
    let element_left = if yields_element(ctx, left) && number(ctx, right) {
        true
    } else if yields_element(ctx, right) && number(ctx, left) {
        false
    } else {
        return Ok(None);
    };
    crate::rooting::with_operands_rooted(ctx, &[left, right], |ctx, values| {
        let (l, r) = (values[0].clone(), values[1].clone());
        let element = if element_left { &l } else { &r };
        // Ordered and true decides at once; otherwise an unordered element
        // (NaN or any NaN-boxed value) takes the runtime helper.
        let unordered = ctx.new_block("tael.rel.unordered");
        let slow = ctx.new_cold_block("tael.rel.slow");
        let done = ctx.new_block("tael.rel.done");
        let unordered_l = ctx.block_label(unordered);
        let slow_l = ctx.block_label(slow);
        let done_l = ctx.block_label(done);
        let fast_bit = ctx.block().fcmp(pred, &l, &r);
        let entry_end = ctx.block().label.clone();
        ctx.block().cond_br(&fast_bit, &done_l, &unordered_l);
        ctx.current_block = unordered;
        let nan = ctx.block().fcmp("uno", element, element);
        ctx.block().cond_br(&nan, &slow_l, &done_l);
        ctx.current_block = slow;
        let result = ctx
            .block()
            .call(DOUBLE, helper, &[(DOUBLE, &l), (DOUBLE, &r)]);
        let bits = ctx.block().bitcast_double_to_i64(&result);
        let slow_bit = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
        let slow_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = done;
        Ok(Some(ctx.block().phi(
            I1,
            &[
                ("true", &entry_end),
                ("false", &unordered_l),
                (&slow_bit, &slow_end),
            ],
        )))
    })
}

/// R-U8-ARITH (`u8_arith`): the integer kind of a read whose value is the
/// element or `undefined` and nothing else: a PROVEN owner site (R-TA-VIEW:
/// or owner-or-view site; a view's integer-index `[[Get]]` is the same
/// TypedArrayGetElement) of a kind whose elements fit int32 (Uint32 does
/// not), read with a Number key.
pub(crate) fn proven_int_read_kind(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Option<u8> {
    proven_int_read(ctx, object, index, element_offset).map(|(kind, _)| kind)
}

/// `proven_int_read_kind` with the site's proof (`Proof::Owner`,
/// `Proof::OwnerOrView` or `Proof::OwnerOrViewOrNullish`), which selects the
/// receiver test and the element base. A `null` / `undefined` receiver of
/// the last takes the lane's cold arm, the complete `[[Get]]`, which throws.
fn proven_int_read(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Option<(u8, Proof)> {
    let (kind, proven) = selected_kind(ctx, object, element_offset)?;
    (matches!(
        proven,
        Proof::Owner | Proof::OwnerOrView | Proof::OwnerOrViewOrNullish
    ) && matches!(kind, 0..=4 | KIND_UINT8_CLAMPED)
        && key_is_element_candidate(ctx, index)
        && super::super::ta_element_read::key_is_number(ctx, index))
    .then_some((kind, proven))
}

/// The value range of an element of integer kind `kind` (not Uint32).
pub(crate) fn int_kind_range(kind: u8) -> (i64, i64) {
    match kind {
        0 => (-128, 127),
        2 => (-32768, 32767),
        3 => (0, 65535),
        4 => (i32::MIN as i64, i32::MAX as i64),
        _ => (0, 255),
    }
}

/// The integer kinds whose store is ToIntN / ToUintN: the low bits of
/// ToInt32 (every integer kind but Uint8Clamped, which rounds and clamps).
pub(crate) fn wrapping_int_kind(kind: u8) -> bool {
    matches!(kind, 0..=5)
}

/// R-U8-ARITH: a [`proven_int_read_kind`] read as a lane pair `(v, nan)`:
/// the admitted arm is the element widened to `i32` (`nan` false); the cold
/// `[[Get]]` arm can only give `undefined` (`nan` true) or, for a key the
/// inline test did not admit that still names an element, the element.
pub(crate) fn try_lower_read_lane(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Result<Option<(String, String)>> {
    let Some((kind, proven)) = proven_int_read(ctx, object, index, element_offset) else {
        return Ok(None);
    };
    let integer_index =
        super::super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let (hoisted, in_range) = hoisted_for(ctx, object, index, kind);
    let held = held_for(ctx, object, kind, proven);
    let in_bounds = fixed_in_bounds(ctx, object, element_offset, proven);
    let fixed = fixed_for(ctx, object, kind, proven);
    with_receiver_and_key(ctx, object, index, |ctx, boxed, key| {
        let slow = ctx.new_cold_block("tael.lane.slow");
        let done = ctx.new_block("tael.lane.done");
        let slow_l = ctx.block_label(slow);
        let done_l = ctx.block_label(done);
        let admit = Admit {
            kind,
            integer_index,
            proven,
            hoisted: hoisted.as_ref(),
            in_range,
            drop_bounds: false,
            in_bounds,
            held: held.clone(),
            fixed,
        };
        let ptr = emit_admitted_address(ctx, boxed, key, &admit, &slow_l);
        let lane = emit_int_lane(ctx.block(), &ptr, kind, I32, LaneMem::Plain);
        let fast_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = slow;
        if ctx.u8_miss_arm.is_none() && quiet_miss(kind, proven, key, integer_index) {
            // R-TA-OOB-QUIET: the key names no element.
            ctx.block().br(&done_l);
            ctx.current_block = done;
            let blk = ctx.block();
            let value = blk.phi(I32, &[(&lane, &fast_end), ("0", &slow_l)]);
            let nan = blk.phi(I1, &[("false", &fast_end), ("true", &slow_l)]);
            return Ok(Some((value, nan)));
        }
        let _fallback_decision = crate::fallback_diag::decision(
            "typed element guard declined; complete dynamic indexed semantics required",
            "receiver brand/index/value admissibility",
        );
        let key = key.number(ctx);
        let fallback = ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, boxed), (DOUBLE, &key)],
        );
        // The miss arm of a one-statement lane (`u8_arith::MissArm`): this
        // exit finishes the statement; the read's value is the hot one and
        // carries no flag.
        if ctx.u8_miss_arm.is_some() {
            super::super::u8_arith::miss_arm_finish(ctx, boxed, &fallback)?;
            ctx.current_block = done;
            super::super::u8_arith::miss_arm_hit(ctx, &lane);
            return Ok(Some((lane, "false".to_owned())));
        }
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&fallback);
        let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
        // Not `undefined`: an element of the kind, an exact int32.
        let number = blk.select(I1, &undef, DOUBLE, "0.0", &fallback);
        let wrapped = blk.toint32(&number);
        let slow_end = blk.label.clone();
        blk.br(&done_l);
        ctx.current_block = done;
        let blk = ctx.block();
        let value = blk.phi(I32, &[(&lane, &fast_end), (&wrapped, &slow_end)]);
        let nan = blk.phi(I1, &[("false", &fast_end), (&undef, &slow_end)]);
        ctx.record_lowered_value(
            "TypedArrayGet",
            None,
            "TypedArrayGet.int_kind_lane",
            &crate::native_value::LoweredValue::i32(value.clone()),
            ValueRecord {
                bounds_state: None,
                alias_state: None,
                materialization_reason: None,
                emitted_inbounds: false,
                emitted_noalias: false,
                notes: vec![format!("kind={kind}"), proof_note(proven).to_string()],
            },
        );
        Ok(Some((value, nan)))
    })
}

/// R-INT-OR-MISS: the integer kind the facts prove for every receiver value
/// of site `element_offset` (an owner or a view; `null` / `undefined`
/// throw). Never a BigInt kind. Facts only: the answer is the same at every
/// program point.
pub(crate) fn iom_site_kind(ctx: &FnCtx<'_>, element_offset: u32) -> Option<u8> {
    let (kind, proven) = site_proof(ctx, element_offset)?;
    (matches!(
        proven,
        Proof::Owner | Proof::OwnerOrView | Proof::OwnerOrViewOrNullish
    ) && is_int_kind(kind))
    .then_some(kind)
}

/// R-TA-KEY-MISS (wpfacts `ta_key_miss`): the key of the read at
/// `element_offset` is a Number, a BigInt or `undefined`, and under
/// `undefined` the read finds no property on any receiver or its chain. The
/// fact says nothing of a BigInt: the caller's key is an integer element or
/// a miss by its own site's kind, which is never a BigInt kind. Facts only,
/// under the gates of [`site_proof`].
pub(crate) fn iom_key_miss(ctx: &FnCtx<'_>, element_offset: u32) -> bool {
    element_offset != 0
        && !ctx.disable_buffer_fast_path
        && !ctx.wpfacts_off
        && !super::super::typed_feedback_emission_enabled()
        && ctx.wpfacts.ta_key_miss.contains(&element_offset)
}

/// Verify build: a missed pair key is the key `undefined`; the generic
/// `[[Get]]` under it must give `undefined` (R-TA-KEY-MISS), else exit 86.
fn verify_key_miss(ctx: &mut FnCtx<'_>, boxed: &str, miss: &str, element_offset: u32) {
    if !crate::verify_facts::enabled() {
        return;
    }
    crate::verify_facts::covered(
        crate::verify_facts::Fact::QuietSites,
        || serde_json::json!({ "ta_key_miss": element_offset }),
    );
    crate::verify_facts::tick(ctx);
    let ask = ctx.new_cold_block("tael.keymiss.ask");
    let bad = ctx.new_cold_block("tael.keymiss.bad");
    let next = ctx.new_block("tael.keymiss.ok");
    let (ask_l, bad_l, next_l) = (
        ctx.block_label(ask),
        ctx.block_label(bad),
        ctx.block_label(next),
    );
    ctx.block().cond_br(miss, &ask_l, &next_l);
    ctx.current_block = ask;
    let blk = ctx.block();
    let key = blk.bitcast_i64_to_double(crate::nanbox::TAG_UNDEFINED_I64);
    let got = blk.call(
        DOUBLE,
        "js_dyn_index_get",
        &[(DOUBLE, boxed), (DOUBLE, &key)],
    );
    let bits = blk.bitcast_double_to_i64(&got);
    let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    blk.cond_br(&undef, &next_l, &bad_l);
    ctx.current_block = bad;
    let site = crate::verify_facts::site_arg(
        ctx,
        "typed-array read under the key undefined finds a property",
        crate::verify_facts::Fact::QuietSites,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, boxed)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// R-INT-OR-MISS: `index` may name an element (no string, no symbol).
pub(crate) fn iom_key_candidate(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    key_is_element_candidate(ctx, index)
}

/// R-INT-OR-MISS: an [`iom_site_kind`] read with a Number key as a pair
/// `(v: i64, miss: i1)`. The admitted arm is the element, sign-extended for
/// Int8 / Int16 / Int32 and zero-extended for Uint8 / Uint8Clamped / Uint16
/// / Uint32 (`miss` false). The cold `[[Get]]` arm can only give
/// `undefined` (`miss` true) or, for a key the inline test did not admit
/// that still names an element, the element. `zero_extend` is a negative
/// control only.
///
/// `pair_key` (R-TA-KEY-MISS, `int_or_miss::pair_key`): the key is a pair
/// of that module, lowered after the object (13.3.3) as one `i64`, -1 where
/// it missed. The bounds test compares that full-width value unsigned, so
/// -1 takes the cold arm, whose `[[Get]]` under the Number -1 is
/// `undefined`. Every proof about the key's Numbers is off: none of them
/// covers the missed key, and with the test gone -1 would load ahead of the
/// elements.
pub(crate) fn try_lower_read_iom(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
    zero_extend: bool,
    pair_key: bool,
) -> Result<Option<(String, String)>> {
    let Some((kind, proven)) = site_proof(ctx, element_offset) else {
        return Ok(None);
    };
    if iom_site_kind(ctx, element_offset).is_none() {
        return Ok(None);
    }
    let integer_index = !pair_key
        && super::super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let (hoisted, in_range) = if pair_key {
        (None, false)
    } else {
        hoisted_for(ctx, object, index, kind)
    };
    let held = held_for(ctx, object, kind, proven);
    let in_bounds = if pair_key {
        super::super::int_or_miss::pair_key_bounds_sabotaged()
    } else {
        fixed_in_bounds(ctx, object, element_offset, proven)
    };
    let fixed = fixed_for(ctx, object, kind, proven);
    let body = |ctx: &mut FnCtx<'_>, boxed: &str, key: &Lane, key_miss: Option<&str>| {
        if let Some(miss) = key_miss {
            verify_key_miss(ctx, boxed, miss, element_offset);
        }
        let slow = ctx.new_cold_block("tael.iom.slow");
        let done = ctx.new_block("tael.iom.done");
        let slow_l = ctx.block_label(slow);
        let done_l = ctx.block_label(done);
        let admit = Admit {
            kind,
            integer_index,
            proven,
            hoisted: hoisted.as_ref(),
            in_range,
            drop_bounds: false,
            in_bounds,
            held: held.clone(),
            fixed,
        };
        let ptr = emit_admitted_address(ctx, boxed, key, &admit, &slow_l);
        let lane_kind = if zero_extend && matches!(kind, 0 | 2 | 4) {
            kind + 1
        } else {
            kind
        };
        let lane = emit_int_lane(ctx.block(), &ptr, lane_kind, I64, LaneMem::Plain);
        let fast_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = slow;
        if quiet_miss(kind, proven, key, integer_index) {
            // R-TA-OOB-QUIET: the key names no element.
            ctx.block().br(&done_l);
            ctx.current_block = done;
            let blk = ctx.block();
            let value = blk.phi(I64, &[(&lane, &fast_end), ("0", &slow_l)]);
            let miss = blk.phi(I1, &[("false", &fast_end), ("true", &slow_l)]);
            return Ok(Some((value, miss)));
        }
        let _fallback_decision = crate::fallback_diag::decision(
            "typed element guard declined; complete dynamic indexed semantics required",
            "receiver brand/index/value admissibility",
        );
        let key = key.number(ctx);
        let fallback = ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, boxed), (DOUBLE, &key)],
        );
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&fallback);
        let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
        // Not `undefined`: an element of the kind, an exact integer.
        let number = blk.select(I1, &undef, DOUBLE, "0.0", &fallback);
        let wide = blk.fptosi(DOUBLE, &number, I64);
        let slow_end = blk.label.clone();
        blk.br(&done_l);
        ctx.current_block = done;
        let blk = ctx.block();
        let value = blk.phi(I64, &[(&lane, &fast_end), (&wide, &slow_end)]);
        let miss = blk.phi(I1, &[("false", &fast_end), (&undef, &slow_end)]);
        Ok(Some((value, miss)))
    };
    if pair_key {
        // The key holds no reference: only the object is rooted across it.
        crate::rooting::with_operands_rooted_across(
            ctx,
            &[object],
            &[index],
            |ctx| super::super::int_or_miss::lower_pair_key(ctx, index),
            |ctx, values, (key, miss)| body(ctx, &values[0], &Lane::Wide(key), Some(&miss)),
        )
    } else {
        with_receiver_and_key(ctx, object, index, |ctx, boxed, key| {
            body(ctx, boxed, key, None)
        })
    }
}
