use super::*;
use crate::expr::record_value::ValueRecord;

/// Negative control `PERRY_FACTS_SABOTAGE=regionstart`: a local some iteration
/// may leave unwritten enters its integer slot untested.
fn sabotaged_start() -> bool {
    std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("regionstart")
}

/// The region's scalar inputs, each a Number or the original loop.
/// `integers`: the inputs an index, a bound or a start is made of. Only such a
/// one is read from its pair: a region that needs no more than a Number also
/// runs for NaN.
pub(super) fn admit_inputs(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    integers: &BTreeSet<u32>,
    slow: &str,
) -> BTreeMap<u32, Number> {
    let mut values = BTreeMap::new();
    for id in &p.inputs {
        let held = integer_binding(ctx, *id).or_else(|| {
            let integer = integers.contains(id);
            integer.then(|| pair_binding(ctx, *id, slow)).flatten()
        });
        if let Some(held) = held {
            values.insert(*id, held);
            continue;
        }
        let v = boxed_binding(ctx, *id);
        let bits = ctx.block().bitcast_double_to_i64(&v);
        let number = crate::codegen::emit_plain_number_bits_test(ctx.block(), &bits);
        let native_number = matches!(
            ctx.local_slot_reps.get(id),
            Some(crate::expr::SlotRep::I32 | crate::expr::SlotRep::U32)
        ) || ctx.numeric_accumulator_f64_slots.contains_key(id);
        if !native_number && !number_fact(ctx, *id) {
            branch_guard(ctx, &number, slow);
        } else if !native_number {
            crate::verify_facts::consumed(
                crate::verify_facts::Fact::NumberInput,
                || serde_json::json!({"local":id}),
            );
            crate::facts_consumed::used();
            if crate::verify_facts::enabled() {
                verify_number_input(ctx, &number, &v, *id);
            }
        }
        values.insert(*id, Number::F(v));
    }
    values
}

/// `PERRY_REGION_IMUL=0` admits no `Math.imul` to a region.
pub(super) fn imul_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("PERRY_REGION_IMUL"))
}

/// R-REGION-ASSIGN: true when every entry check `lower` would emit folds at
/// compile time, so the region has no reachable original copy: the number
/// inputs, owner kinds, separation, metadata, start, extent and index windows
/// are all proven. `lower` re-checks the emitted entry block by block. The
/// live-length test of a proven owner (`admit_owner`) is the one entry check
/// that stays: no fact proves an owner never detached.
fn proof_only(
    ctx: &FnCtx<'_>,
    p: &Plan,
    length_receiver: Option<u32>,
    bound_expr: &Expr,
    inclusive: bool,
    start_expr: &Expr,
    indices: &[(u32, Expr, u32)],
) -> bool {
    use crate::expr::SlotRep;
    if ctx.wpfacts_off || !p.strings.is_empty() || !p.sarrays.is_empty() || !p.data_views.is_empty()
    {
        return false;
    }
    let inputs_proven = p.inputs.iter().all(|id| {
        matches!(
            ctx.local_slot_reps.get(id),
            Some(SlotRep::I32 | SlotRep::U32)
        ) || ctx.numeric_accumulator_f64_slots.contains_key(id)
            || number_fact(ctx, *id)
    });
    let fact = |id: u32| p.arrays.get(&id).and_then(|k| owner_fact(ctx, id, *k));
    if !inputs_proven || p.arrays.keys().any(|id| fact(*id).is_none()) {
        return false;
    }
    if !p.stores.is_empty() {
        let ids: Vec<u32> = p.arrays.keys().copied().collect();
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[..i] {
                let (x, y) = (fact(*a).unwrap(), fact(*b).unwrap());
                if x.allocations.is_empty()
                    || y.allocations.is_empty()
                    || x.allocations.iter().any(|s| y.allocations.contains(s))
                {
                    return false;
                }
            }
        }
    }
    if length_receiver.is_some() && !ctx.wpfacts.indexed_metadata_pristine.get() {
        return false;
    }
    let extent = match length_receiver {
        Some(id) => fact(id).and_then(|o| o.exact_len).map(i64::from),
        None => static_interval(ctx, p, bound_expr, 0)
            .filter(|(a, b)| a == b)
            .map(|r| r.0 + i64::from(inclusive))
            .filter(|n| *n >= 0 && *n <= i32::MAX as i64),
    };
    let Some(n) = extent else {
        return false;
    };
    let start_static = static_start(ctx, p, start_expr).is_some();
    let windows_static = indices.iter().all(|(id, index, _)| {
        static_interval(ctx, p, index, n)
            .is_some_and(|(lo, hi)| lo >= 0 && fact(*id).is_some_and(|o| hi < i64::from(o.min_len)))
    });
    start_static
        && windows_static
        && p.writes
            .iter()
            .all(|id| p.int_writes.get(id).is_none_or(|lane| lane.holds(ctx, *id)))
}

/// Numeric bodies and fixed-bound nested loops, numeric typed-array widths,
/// unit-stride counters, affine or mask-bounded indices. Unsupported effects
/// and index expressions keep the original lowering.
pub(in super::super) fn lower(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
) -> Result<bool> {
    if ctx.is_async_fn || ctx.disable_buffer_fast_path || !ctx.pending_labels.is_empty() {
        return Ok(false);
    }
    // R-REGION-ASSIGN: `for (x = a; ...)` runs `x = a` once, then the test,
    // body and update (ECMA-262 14.7.4.2), as `for (let x = a; ...)` does.
    // The init was lowered before this call, so `x` already holds `a` and the
    // region re-reads the invariant `a` (never `x` itself) as its start. The
    // exit writes the extent into `x`; an empty loop leaves `a`. A sloppy
    // mapped parameter (`arguments[k]` aliases it, ECMA-262 10.4.4.7) and any
    // binding a direct eval can reach live in cells or closure captures, which
    // `plain_binding` refuses; a module binding is refused here.
    let (counter, start_expr, assigned) = match (init, update) {
        (
            Some(Stmt::Let {
                id, init: Some(e), ..
            }),
            _,
        ) => (*id, Some(e), false),
        (Some(Stmt::Expr(Expr::LocalSet(id, e))), _) => (*id, Some(e.as_ref()), true),
        // R-REGION-VAR: the head's `var j = a` ran before the loop.
        (None, Some(Expr::Update { id, .. })) if nested_vars() && ctx.var_heads.contains(id) => {
            (*id, None, false)
        }
        _ => return Ok(false),
    };
    // R-REGION-DOWN: `for (let j = a; j > b; j--)` counts down from the value
    // its init left in `j`.
    let down = matches!(
        update,
        Some(Expr::Update {
            op: UpdateOp::Decrement,
            ..
        })
    );
    if !plain_binding(ctx, counter)
        || (!ctx.locals.contains_key(&counter) && !ctx.local_slot_reps.contains_key(&counter))
        || !matches!(update, Some(Expr::Update { id, .. }) if *id == counter)
        || (down && (assigned || !switch_on("PERRY_REGION_DOWN")))
        || (assigned && (ctx.module_globals.contains_key(&counter) || ctx.block().is_terminated()))
    {
        return Ok(false);
    }
    // R-REGION-SHAPE: `counter <= b` runs the extent `b + 1`, admitted only
    // when that is an exact integer in 0..=INT32_MAX (guarded at entry).
    let (bound_expr, inclusive) = match condition {
        Some(Expr::Compare {
            op: op @ (CompareOp::Gt | CompareOp::Ge),
            left,
            right,
            ..
        }) if down && matches!(left.as_ref(), Expr::LocalGet(id) if *id == counter) => {
            (right.as_ref(), matches!(op, CompareOp::Ge))
        }
        Some(Expr::Compare {
            op: op @ (CompareOp::Lt | CompareOp::Le),
            left,
            right,
            ..
        }) if !down && matches!(left.as_ref(), Expr::LocalGet(id) if *id == counter) => {
            (right.as_ref(), matches!(op, CompareOp::Le))
        }
        _ => return Ok(false),
    };
    let (ordinary, folded) = (body, nested_vars().then(|| with_var_heads(body)).flatten());
    let body = folded.as_deref().unwrap_or(body);
    let mut p = Plan {
        counter,
        body_bindings: declared(body),
        fixed: if nested_vars() {
            fixed(body)
        } else {
            BTreeSet::new()
        },
        vars: super::super::loops::nopoll_clone::per_iteration_bindings(condition, body)
            .into_iter()
            .filter(|id| {
                body.iter()
                    .any(|s| matches!(s, Stmt::Let { id: l, .. } if l == id))
            })
            .collect(),
        ..Default::default()
    };
    if !p.body(ctx, body) || p.indices.is_empty() {
        return Ok(false);
    }
    // A loop counting down, without an init, or resumed mid-loop, starts at
    // the value the counter holds. (An assign-init loop that writes anything
    // is not split: `nopoll_clone::admit`.)
    let from_counter = Expr::LocalGet(counter);
    let headless = start_expr.is_none();
    // Counting down from a local held as an integer, that local spares the
    // counter's double.
    let start_expr = start_expr
        .filter(|e| {
            let held = matches!(e, Expr::LocalGet(id) if integer_source(ctx, *id));
            !down || (!assigned && held && p.numeric(ctx, e) && p.invariant(e))
        })
        .unwrap_or(&from_counter);
    if !(down || headless) && (!p.numeric(ctx, start_expr) || !p.invariant(start_expr)) {
        return Ok(false);
    }
    let resumed = !assigned && super::super::loops::resumes_mid_loop(ctx, init);
    let start_expr = if resumed { &from_counter } else { start_expr };
    let from_slot = down || headless || resumed;
    let length_receiver = match bound_expr {
        // `i <= a.length` reaches one past the last element: no region.
        _ if inclusive || down => None,
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => {
            if let Expr::LocalGet(id) = object.as_ref() {
                if p.strings.contains(id) || p.sarrays.contains(id) {
                    Some(*id)
                } else if p.sarray_binding(ctx, *id) {
                    p.sarrays.insert(*id);
                    Some(*id)
                } else {
                    p.receiver(ctx, object, 0)
                }
            } else {
                None
            }
        }
        Expr::Uint8ArrayLength(array) => p.receiver(ctx, array, 0),
        _ => None,
    };
    if length_receiver.is_none() && (!p.numeric(ctx, bound_expr) || !p.invariant(bound_expr)) {
        return Ok(false);
    }
    let indices: Vec<_> = p
        .indices
        .iter()
        .map(|(root, e, reach)| (*root, p.expand(ctx, e), *reach))
        .collect();
    if indices.iter().any(|(_, e, _)| p.window(e).is_none()) {
        return Ok(false);
    }
    // R-REGION-SHAPE: any invariant numeric start. The preheader admits it
    // only as an exact integer in 0..=INT32_MAX (`integer_extent` below);
    // a negative, fractional or NaN start runs the original loop.
    // A mutable local cannot be used as a let-expansion proof.
    for stmt in body {
        if let Stmt::Expr(Expr::LocalSet(id, _)) = stmt {
            p.defs.remove(id);
        }
    }
    // Writes to scalar inputs are kept in private slots, never to globals or
    // captured cells. The raw binding and any i32 shadow are flushed on exit.
    if p.strings
        .iter()
        .chain(p.sarrays.iter())
        .chain(p.data_views.iter())
        .any(|id| p.inputs.contains(id) || p.writes.contains(id))
    {
        return Ok(false);
    }
    // R-REGION-INT-REP: a scalar the function holds in an integer slot is
    // carried as that integer, where its writes name no lane it enters
    // without a test.
    for id in p.writes.iter().filter(|id| !p.vars.contains(id)) {
        let named = p.int_writes.get(id).copied().unwrap_or(Lane::F64);
        if named != Lane::F64 && named.holds(ctx, *id) {
            continue;
        }
        if let Some(lane) = Lane::of_slot(ctx, *id) {
            p.int_writes.insert(*id, lane);
        }
    }
    // A uint32 lane whose entry value needs a test is not worth losing the
    // proof-only region of an assign-init loop: it stays a double there.
    if assigned {
        for (id, lane) in &mut p.int_writes {
            if *lane == Lane::U32 && !lane.holds(ctx, *id) {
                *lane = Lane::F64;
            }
        }
    }
    // Owner rule (proof only, no guarded copies): an assign-init loop is
    // admitted only when its region needs no entry check at all.
    let Some(undeclared) = undeclared_in_loop(ctx, body, [bound_expr, start_expr])
        .filter(|ids| !assigned || ids.is_empty())
    else {
        return Ok(false);
    };
    if assigned
        && !proof_only(
            ctx,
            &p,
            length_receiver,
            bound_expr,
            inclusive,
            start_expr,
            &indices,
        )
    {
        return Ok(false);
    }
    if !p.strings.is_empty() || !p.sarrays.is_empty() {
        // The original condition/body can drain work deferred by a preceding
        // allocation even though this admitted region cannot allocate. Keep
        // that entry safepoint before loading any owner or raw string bytes;
        // removing it can retain the previous allocation cohort through the
        // next allocating operation. The ordinary effect/arming checks still
        // decide whether the poll exists and whether it calls the collector.
        let controls: Vec<_> = condition.into_iter().chain(update).collect();
        super::super::loops::emit_gc_loop_safepoint(ctx, body, &controls);
    }
    p.sums = sum::sums(&p, body);
    p.byte_sums = sum::byte_sums(ctx, &p, body, assigned);
    let slow_idx = ctx.new_cold_block("indexed.owner.slow");
    let slow_l = ctx.block_label(slow_idx);
    let done_idx = ctx.new_block("indexed.owner.done");
    let done_l = ctx.block_label(done_idx);
    let entry_blocks_start = ctx.func.num_blocks();
    let entry_block = ctx.current_block;
    // An assign-init loop's entry has no test (`proof_only`).
    let mut integers = BTreeSet::new();
    if !assigned {
        let own = indices.iter().map(|(_, e, _)| e);
        for e in own.chain([bound_expr, start_expr]) {
            index_locals(e, &mut integers);
        }
    }
    for id in undeclared {
        let declared = emit_is_declared(ctx, id);
        branch_guard(ctx, &declared, &slow_l);
    }
    let mut values = admit_inputs(ctx, &p, &integers, &slow_l);
    sum::admit_byte_sums(ctx, &p, &values, &slow_l);
    if !p.strings.is_empty() {
        string::prove_pristine(ctx, &slow_l);
    }
    let mut storage = BTreeMap::new();
    for (id, kind) in &p.arrays {
        storage.insert(*id, admit_owner(ctx, *id, *kind, &slow_l));
    }
    for id in &p.strings {
        storage.insert(*id, string::admit(ctx, *id, &slow_l));
    }
    for id in &p.sarrays {
        storage.insert(*id, sarray::admit(ctx, *id, &slow_l));
    }
    for id in &p.data_views {
        storage.insert(*id, data_view::admit(ctx, *id, &slow_l));
    }
    // Read-only regions require no alias separation. For writes, allocation
    // identities can prove separation before falling back to live spans.
    if !p.stores.is_empty() {
        disjoint_storage(ctx, &mut storage, &slow_l);
    }
    if ctx.wpfacts.indexed_metadata_pristine.get() {
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::IndexedMetadata,
            || serde_json::json!({"local":length_receiver}),
        );
    }
    let claimed = |ctx: &FnCtx<'_>, id: u32| {
        ctx.wpfacts.indexed_metadata_pristine.get()
            && owner_proof(ctx, id, storage[&id].kind).is_some()
    };
    if let Some(id) = length_receiver.filter(|id| {
        storage[id].kind != STRING_KIND
            && storage[id].kind != SARRAY_KIND
            && (!claimed(ctx, *id) || crate::verify_facts::enabled())
    }) {
        let claimed = claimed(ctx, id);
        // Reuse the ordinary typed metadata-accessor contract. An owner
        // brand alone does not prove an observable `.length` property read:
        // its bag may shadow it or install a custom prototype, and a builtin
        // prototype mutation withdraws the existing intrinsic contract.
        let (raw, owner) = (&storage[&id].raw, &storage[&id].owner);
        if claimed {
            // The claim is about `length`, not about the bag: a bag that holds
            // the array's materialized ArrayBuffer or a property of another
            // name leaves it true. The runtime answers from the bag's keys and
            // its own word, never from a constant another claim folds that to.
            let answer = ctx
                .block()
                .call(I32, "js_typed_length_witness", &[(I64, raw)]);
            let metadata_ok = ctx.block().icmp_ne(I32, &answer, "0");
            verify_claim(
                ctx,
                &metadata_ok,
                crate::verify_facts::Fact::IndexedMetadata,
                &format!("indexed owner local {id}: `length` is not the intrinsic"),
                "0.0",
                serde_json::json!({"local":length_receiver}),
            );
        } else {
            let link_addr = ctx
                .block()
                .add(I64, raw, &crate::runtime_abi::BYTES_LINK.to_string());
            let link_ptr = ctx.block().inttoptr(I64, &link_addr);
            let link = ctx.block().load(I64, &link_ptr);
            // An owner without a bag links nothing; a view without one links
            // its owner (an owner never links itself).
            let unlinked = ctx.block().icmp_eq(I64, &link, "0");
            let owner_link = ctx.block().icmp_eq(I64, &link, owner);
            let no_bag = ctx.block().or(I1, &unlinked, &owner_link);
            let builtin = crate::expr::property_get::typed_named::emit_named_props_pristine(ctx);
            let metadata_ok = ctx.block().and(I1, &no_bag, &builtin);
            branch_guard(ctx, &metadata_ok, &slow_l);
        }
    }
    if from_slot {
        let start = match integer_binding(ctx, counter) {
            Some(held) => held,
            None => Number::F(boxed_binding(ctx, counter)),
        };
        values.insert(counter, start);
    }
    let static_bound = length_receiver
        .and_then(|id| {
            owner_proof(ctx, id, storage[&id].kind)?
                .exact_len
                .map(i64::from)
        })
        .or_else(|| {
            static_interval(ctx, &p, bound_expr, 0)
                .filter(|(a, b)| a == b)
                .map(|r| r.0 + i64::from(inclusive && !down))
                .filter(|n| *n >= 0 && *n <= i32::MAX as i64)
        });
    // R-REGION-INT-REP: a bound held as an integer is compared as one.
    let held_bound = if static_bound.is_some() || length_receiver.is_some() {
        None
    } else {
        integer_invariant(ctx, bound_expr, &values).and_then(|b| {
            if !inclusive || down {
                return Some(b);
            }
            let (min, max) = b.integer_range()?;
            let one = Number::I("1".into());
            Number::exact(ctx, BinaryOp::Add, &b, &one, Some((min + 1.0, max + 1.0)))
        })
    };
    let bound_int = if let Some(n) = static_bound {
        n.to_string()
    } else if let Some(held) = &held_bound {
        // `j > -1`, `j >= 0`: the counter ends at -2 at the least.
        held_extent(ctx, held, if down { -1 } else { 0 }, &slow_l)
    } else {
        let bound = if let Some(id) = length_receiver {
            ctx.block().uitofp(I32, &storage[&id].len, DOUBLE)
        } else {
            let b = invariant_value(ctx, bound_expr, &values);
            if inclusive && !down {
                ctx.block().fadd(&b, "1.0")
            } else {
                b
            }
        };
        if down {
            // `j > -1`, `j >= 0`: the counter ends at -2 at the least.
            let int = exact_i32(ctx, &bound, &slow_l);
            let ok = ctx.block().icmp_sge(I32, &int, "-1");
            branch_guard(ctx, &ok, &slow_l);
            int
        } else {
            match bound_expr {
                Expr::LocalGet(id) if !inclusive => extent_of(ctx, *id, &bound, &slow_l),
                _ => integer_extent(ctx, &bound, &slow_l),
            }
        }
    };
    let start_int = if let Some(n) = static_start(ctx, &p, start_expr) {
        n.to_string()
    } else if let Some(held) = integer_invariant(ctx, start_expr, &values) {
        // An integer slot holds no -0.
        held_extent(ctx, &held, 0, &slow_l)
    } else {
        let start = invariant_value(ctx, start_expr, &values);
        // The region counts in integers, which have no -0.
        let bits = ctx.block().bitcast_double_to_i64(&start);
        let whole = ctx.block().icmp_ne(I64, &bits, &i64::MIN.to_string());
        branch_guard(ctx, &whole, &slow_l);
        match start_expr {
            Expr::LocalGet(id) => extent_of(ctx, *id, &start, &slow_l),
            _ => integer_extent(ctx, &start, &slow_l),
        }
    };
    // Empty loops still evaluate the original condition once. The admitted
    // length/numeric condition is effect-free, so they may exit immediately.
    let nonempty_idx = ctx.new_block("indexed.owner.nonempty");
    let nonempty_l = ctx.block_label(nonempty_idx);
    let nonempty = match (down, inclusive) {
        (false, _) => ctx.block().icmp_slt(I32, &start_int, &bound_int),
        (true, false) => ctx.block().icmp_sgt(I32, &start_int, &bound_int),
        (true, true) => ctx.block().icmp_sge(I32, &start_int, &bound_int),
    };
    ctx.block().cond_br(&nonempty, &nonempty_l, &done_l);
    ctx.current_block = nonempty_idx;
    // The least and the greatest counter value of an iteration.
    let first = ctx.block().sext(I32, &start_int, I64);
    let last = ctx.block().sext(I32, &bound_int, I64);
    let counter_window = match (down, inclusive) {
        (false, _) => (first, ctx.block().sub(I64, &last, "1")),
        (true, false) => (ctx.block().add(I64, &last, "1"), first),
        (true, true) => (last, first),
    };
    let mut windows = Windows {
        values: &values,
        counter: counter_window,
        leaves: BTreeMap::new(),
        slow: &slow_l,
    };
    let mut static_windows = 0;
    for (id, index, reach) in &indices {
        let proved = static_bound
            .filter(|_| !down)
            .and_then(|n| static_interval(ctx, &p, index, n))
            .is_some_and(|(lo, hi)| {
                lo >= 0
                    && owner_proof(ctx, *id, storage[id].kind)
                        .is_some_and(|o| hi < i64::from(o.min_len))
            });
        if proved {
            static_windows += 1;
            continue;
        }
        windows.guard(ctx, &p, index, *reach, &storage[id].len);
    }
    let fast_idx = ctx.new_block("indexed.owner.fast");
    let fast_l = ctx.block_label(fast_idx);
    let exit_idx = ctx.new_block("indexed.owner.exit");
    let exit_l = ctx.block_label(exit_idx);
    // Give each loop-carried scalar one native slot; SSA promotion removes
    // it. Preserve integer bitwise results as i32 across iterations.
    let mut slots = BTreeMap::new();
    for id in &p.writes {
        let lane = if p.vars.contains(id) {
            Lane::of_sum(&p, *id)
        } else {
            p.int_writes.get(id).copied().unwrap_or(Lane::F64)
        };
        if lane == Lane::U32 {
            // The bits an integer slot holds, not a round trip through the
            // double the entry read of it made.
            if let Some(bits) =
                crate::expr::int64_local::load_low32(ctx, *id).filter(|_| lane.holds(ctx, *id))
            {
                values.insert(*id, Number::U(bits));
            }
        }
        let slot = ctx.func.alloca_entry(lane.ty());
        // A `var` the body declares has no entry value that is ever read.
        if let Some(value) = values.get(id) {
            lane.store(ctx, value, &slot);
        }
        slots.insert(*id, (slot, lane));
    }
    for id in &p.carried {
        if !slots.contains_key(id) {
            let lane = match Lane::of_sum(&p, *id) {
                Lane::F64 => Lane::of_let(&p, *id, &slots),
                sum => sum,
            };
            slots.insert(*id, (ctx.func.alloca_entry(lane.ty()), lane));
        }
    }
    // Integer slots require that the INITIAL value is in the lane too:
    // ToInt32 on entry alone would change an addition/read before first write.
    for (id, (_, lane)) in &slots {
        // A local the body declares has no value here (`Lane::of_let`). Any
        // other one does, also one some iteration may leave unwritten.
        if !values.contains_key(id) || (sabotaged_start() && p.carried.contains(id)) {
            continue;
        }
        if !lane.holds(ctx, *id) {
            let f = values[id].f64(ctx);
            let i = values[id].i32(ctx);
            let back = if *lane == Lane::U32 {
                ctx.block().uitofp(I32, &i, DOUBLE)
            } else {
                ctx.block().sitofp(I32, &i, DOUBLE)
            };
            let f_bits = ctx.block().bitcast_double_to_i64(&f);
            let back_bits = ctx.block().bitcast_double_to_i64(&back);
            let exact = ctx.block().icmp_eq(I64, &f_bits, &back_bits);
            branch_guard(ctx, &exact, &slow_l);
        }
    }
    // A loop counting down holds its counter as i64: the element addresses it
    // steps through are then plain recurrences, which LLVM vectorizes.
    let ctr_ty = if down { I64 } else { I32 };
    let ctr_slot = ctx.func.alloca_entry(ctr_ty);
    if down {
        let wide = ctx.block().sext(I32, &start_int, I64);
        ctx.block().store(I64, &wide, &ctr_slot);
    } else {
        ctx.block().store(I32, &start_int, &ctr_slot);
    }
    let down_bound = ctx.block().sext(I32, &bound_int, I64);
    let admission_idx = ctx.current_block;
    let dynamic_entry_guards = ctx.func.blocks()[entry_blocks_start..]
        .iter()
        .filter(|b| {
            b.label.starts_with("indexed.owner.admitted")
                || b.label.starts_with("indexed.owner.attached")
        })
        .count();
    let scan_start = ctx.func.num_blocks();
    // R-REGION-ASSIGN: the emitted entry must have no branch to the original
    // copy (`proof_only` predicted that); otherwise only the original runs.
    // The one exception is the live-length test of a proven owner
    // (`admit_owner`, #17162: the facts do not see every detach route); no
    // fact proves an owner never detached, so a proof-only region keeps it.
    let entry_checked = std::iter::once(entry_block)
        .chain(entry_blocks_start..scan_start)
        .filter(|i| {
            !ctx.func.blocks()[*i]
                .label
                .starts_with("indexed.owner.detached")
        })
        .any(|i| ctx.func.blocks()[i].branches_to(&slow_l));
    debug_assert!(!(assigned && entry_checked), "proof_only mispredicted");
    let mut native_indices = BTreeSet::new();
    for (_, e, _) in &p.indices {
        index_locals(e, &mut native_indices);
    }
    // R-SAB-VIEW: when a receiver with a non-`Atomics` access may turn out to
    // be a SharedArrayBuffer view, the loop is emitted twice: with plain
    // lanes for storage only this agent writes, which LLVM may vectorize, and
    // with `unordered` lanes for shared storage. Everything loop-carried
    // lives in slots, so the copies share the preheader and the exit.
    // `Atomics.load` lanes are `seq_cst` in either copy.
    let shared: Vec<String> = p
        .plain_lanes
        .iter()
        .filter_map(|id| storage.get(id)?.shared.clone())
        .collect();
    let mut copies = vec![(fast_idx, fast_l.clone(), LaneMem::Plain)];
    if !shared.is_empty() {
        let idx = ctx.new_block("indexed.owner.shared");
        copies.push((idx, ctx.block_label(idx), LaneMem::Unordered));
    }
    // A named loop is named on the copies the region runs, and not on the
    // original loop behind its entry tests (below).
    let region_name = crate::stmt::take_loop_labels(ctx, ordinary)
        .last()
        .map(|label| ctx.region_id_for_label(label));
    for (copy_idx, copy_l, mem) in &copies {
        for s in storage.values_mut() {
            s.mem = if s.shared.is_some() {
                *mem
            } else {
                LaneMem::Plain
            };
        }
        let mut values = values.clone();
        ctx.current_block = *copy_idx;
        let ctr = ctx.block().load(ctr_ty, &ctr_slot);
        let ctr_value = if down {
            let low = ctx.block().trunc(I64, &ctr, I32);
            Number::Index {
                wide: ctr.clone(),
                boxed: Box::new(Number::I(low)),
            }
        } else {
            Number::I(ctr.clone())
        };
        values.insert(counter, ctr_value);
        for (id, (slot, lane)) in &slots {
            if p.writes.contains(id) && !p.vars.contains(id) {
                values.insert(*id, lane.load(ctx, slot));
            }
        }
        emit_body(
            ctx,
            &p,
            body,
            &mut values,
            &storage,
            &slots,
            &native_indices,
        );
        for (id, (slot, lane)) in &slots {
            if let Some(value) = values.get(id) {
                lane.store(ctx, value, slot);
            }
        }
        let next = if down {
            // At least -2: no wrap.
            let next = ctx.block().fresh_reg();
            ctx.block()
                .emit_raw(format!("{next} = add nsw i64 {ctr}, -1"));
            next
        } else {
            ctx.block().add(I32, &ctr, "1")
        };
        ctx.block().store(ctr_ty, &next, &ctr_slot);
        let more = match (down, inclusive) {
            (false, _) => ctx.block().icmp_slt(I32, &next, &bound_int),
            (true, false) => ctx.block().icmp_sgt(I64, &next, &down_bound),
            (true, true) => ctx.block().icmp_sge(I64, &next, &down_bound),
        };
        let tag = crate::inst::LoopTag::for_loop(region_name.clone(), false);
        ctx.block().cond_br_latch(&more, copy_l, &exit_l, tag);
    }
    ctx.current_block = exit_idx;
    for id in p.writes.iter().chain(std::iter::once(&counter)) {
        let v = if *id == counter {
            let end = if down && inclusive {
                ctx.block().sub(I32, &bound_int, "1")
            } else {
                bound_int.clone()
            };
            ctx.block().sitofp(I32, &end, DOUBLE)
        } else {
            let (slot, lane) = &slots[id];
            let value = lane.load(ctx, slot);
            // A local with an integer pair has no integer slot of its own;
            // `write_back` stores the pair (R-INT-OR-MISS).
            if crate::expr::int_or_miss::has_pair(ctx, *id) {
                let v = value.f64(ctx);
                write_back(ctx, *id, &v);
                continue;
            }
            if let Number::U(bits) = &value
                && crate::expr::int64_local::store_u32(ctx, *id, bits)
            {
                continue;
            }
            if write_back_integer(ctx, *id, *lane, &value) {
                continue;
            }
            value.f64(ctx)
        };
        write_back(ctx, *id, &v);
    }
    for (id, bound) in &p.var_counters {
        let v = crate::nanbox::double_literal(*bound as f64);
        write_back(ctx, *id, &v);
    }
    ctx.block().br(&done_l);
    let scan_end = ctx.func.num_blocks();
    // Verify the emitted revocation proof as well as the source grammar.
    // A future emitter that adds a call cannot silently retain raw pointers.
    let safe = !(assigned && entry_checked)
        && copies
            .iter()
            .all(|(i, ..)| !ctx.func.blocks()[*i].contains_gc_unsafe_call())
        && !ctx.func.blocks()[exit_idx].contains_gc_unsafe_call()
        && (scan_start..scan_end).all(|i| !ctx.func.blocks()[i].contains_gc_unsafe_call());
    ctx.current_block = admission_idx;
    match (&shared[..], copies.get(1)) {
        _ if !safe => ctx.block().br(&slow_l),
        ([first, rest @ ..], Some((_, shared_l, _))) => {
            let any = rest
                .iter()
                .fold(first.clone(), |any, s| ctx.block().or(I1, &any, s));
            ctx.block().cond_br(&any, shared_l, &fast_l);
        }
        _ => ctx.block().br(&fast_l),
    }
    if safe {
        ctx.func.has_indexed_owner_region = true;
        let marker = crate::native_value::LoweredValue::js_value("0.0");
        ctx.record_lowered_value(
            "IndexedOwnerLoop",
            Some(counter),
            "IndexedOwnerLoop.hoisted_numeric_region",
            &marker,
            ValueRecord {
                bounds_state: None,
                alias_state: None,
                materialization_reason: None,
                emitted_inbounds: false,
                emitted_noalias: false,
                notes: vec![
                    format!(
                        "owners={:?};ascii_strings={:?};string_arrays={:?};data_views={:?}",
                        p.arrays, p.strings, p.sarrays, p.data_views
                    ),
                    format!("index_windows={}", indices.len()),
                    format!(
                        "dynamic_entry_guards={dynamic_entry_guards};nested_loops={}",
                        p.nested.len()
                    ),
                    format!(
                        "static_index_windows={static_windows};static_owners={}",
                        p.arrays
                            .iter()
                            .filter(|(id, k)| owner_proof(ctx, **id, **k).is_some())
                            .count()
                    ),
                    "proof=live_owner_header+exact_integer_intervals+number_inputs".into(),
                    "effects=emitted_call_free;aliases=disjoint_live_byte_spans;exit=original_loop"
                        .into(),
                ],
            },
        );
    }

    ctx.current_block = slow_idx;
    crate::expr::ta_hold::sink_entry(ctx);
    let made = ctx.func.num_blocks();
    let label = safe.then(|| ctx.region_only_label.take()).flatten();
    super::super::loops::lower_for_after_init(
        ctx,
        init,
        condition,
        update,
        ordinary,
        // The compiler-output harness takes no loop of this name for a hot one.
        if safe {
            "for.indexed_owner_slow"
        } else {
            "for"
        },
    )?;
    if label.is_some() {
        ctx.region_only_label = label;
    }
    let made = made..ctx.func.num_blocks();
    ctx.func.region_miss_paths.push((slow_idx, made));
    if !ctx.block().is_terminated() {
        ctx.block().br(&done_l);
    }
    ctx.current_block = done_idx;
    Ok(true)
}
