{
    if module == "__perry_runtime" && class_name.is_none() && object.is_none() {
        if let Some(result) = crate::array_record_stack::lower(ctx, method, args)? {
            return Ok(result);
        }
        if let Some(result) = crate::expr::private_resume_frame::lower(ctx, method, args)? {
            return Ok(result);
        }
        // VR-4b: the record-array intrinsics.
        if let Some(result) = crate::codegen::record_array::try_lower_value(ctx, method, args)? {
            return Ok(result);
        }
        match method {
            "importMetaResolve" | "importMetaResolveValue" => {
                // #11789 sweep: `import.meta.resolve(specifier, parent)` holds
                // the specifier across the parent's evaluation.
                let (values, arg_group) = super::lower_call_args_rooted(ctx, args)?;
                let values = values
                    .iter()
                    .map(|value| (DOUBLE, value.as_str()))
                    .collect::<Vec<_>>();
                let name = if method == "importMetaResolve" {
                    "js_import_meta_resolve"
                } else {
                    "js_import_meta_resolve_value"
                };
                let result = ctx.block().call(DOUBLE, name, &values);
                arg_group.release(ctx);
                return Ok(result);
            }
            "arrayRecordLiteral" => {
                let (values, roots) = super::lower_call_args_rooted(ctx, args)?;
                let buffer = if values.is_empty() {
                    "null".to_owned()
                } else {
                    let buffer = ctx.func.alloca_entry_array(DOUBLE, values.len());
                    for (i, value) in values.iter().enumerate() {
                        let slot = ctx.block().gep(DOUBLE, &buffer, &[(I64, &i.to_string())]);
                        ctx.block().store(DOUBLE, value, &slot);
                    }
                    buffer
                };
                // The callee roots the whole argument pack before allocating.
                let array = ctx.block().call(
                    DOUBLE,
                    "js_array_record_literal",
                    &[
                        (crate::types::PTR, &buffer),
                        (I32, &values.len().to_string()),
                    ],
                );
                roots.release(ctx);
                return Ok(array);
            }
            "arrayRecordPayload" => {
                let (Expr::LocalGet(source), Expr::LocalSet(payload, _)) = (&args[0], &args[1])
                else {
                    anyhow::bail!("record payload requires its private source and destination");
                };
                let result = lower_expr(ctx, &args[1])?;
                let _ = lower_expr(ctx, &args[2])?;
                if let Some(admission) = ctx.record_packed_admissions.remove(source) {
                    ctx.record_packed_admissions.insert(*payload, admission);
                }
                return Ok(result);
            }
            "arrayRecordNeedsIterator" if matches!(args.first(), Some(Expr::LocalSet(..))) => {
                let Expr::LocalSet(source_id, source_expr) = &args[0] else {
                    return Err(anyhow::anyhow!(
                        "arrayRecordEnter requires its private source binding"
                    ));
                };
                let (values, roots) =
                    super::lower_call_args_rooted(ctx, std::slice::from_ref(source_expr.as_ref()))?;
                let slot = ctx.func.alloca_entry(DOUBLE);
                // A counted consumer also asks for the packed-f64 admission of
                // the live head the proof resolves (bit 1); its loop consumes
                // that bit instead of classifying the receiver again.
                let counted = matches!(args.get(1), Some(Expr::Bool(true)));
                crate::expr::array_iteration::check_walk(ctx, &values[0], Some(*source_id));
                let writable = crate::expr::array_iteration::walk_facts(&ctx.wpfacts, Some(*source_id)).to_string();
                let verdict = ctx.block().call(
                    I32,
                    if counted {
                        "js_array_record_enter_counted"
                    } else {
                        "js_array_record_enter"
                    },
                    &[
                        (DOUBLE, &values[0]),
                        (crate::types::PTR, &slot),
                        (I32, &writable),
                    ],
                );
                let needs = if counted {
                    let admission = ctx
                        .record_packed_admissions
                        .get(source_id)
                        .cloned()
                        .unwrap_or_else(|| ctx.func.alloca_entry(crate::types::I1));
                    let bit = ctx.block().and(I32, &verdict, "2");
                    let admitted = ctx.block().icmp_ne(I32, &bit, "0");
                    ctx.block().store(crate::types::I1, &admitted, &admission);
                    ctx.record_packed_admissions.insert(*source_id, admission);
                    ctx.block().and(I32, &verdict, "1")
                } else {
                    verdict
                };
                let source = crate::array_record_stack::take_from_home(ctx, &slot);
                roots.release(ctx);
                crate::expr::invalidate_local_write_facts(ctx, *source_id);
                crate::expr::bind_lowered_value_to_local(ctx, *source_id, &source, source_expr)?;
                return Ok(crate::expr::i32_bool_to_nanbox(ctx.block(), &needs));
            }
            "arrayRecordForUpdate" => {
                return lower_expr(
                    ctx,
                    &Expr::Conditional {
                        byte_offset: 0, /*HPOS*/
                        condition: Box::new(args[0].clone()),
                        then_expr: Box::new(Expr::Number(0.0)),
                        else_expr: Box::new(args[1].clone()),
                    },
                );
            }
            "arrayRecordForValue" => {
                return lower_expr(
                    ctx,
                    &Expr::Conditional {
                        byte_offset: 0, /*HPOS*/
                        condition: Box::new(args[0].clone()),
                        then_expr: Box::new(args[1].clone()),
                        else_expr: Box::new(args[2].clone()),
                    },
                );
            }
            "arrayRecordForBound" => {
                return lower_expr(
                    ctx,
                    &Expr::Sequence(vec![
                        args[4].clone(),
                        Expr::Conditional {
                            byte_offset: 0, /*HPOS*/
                            condition: Box::new(args[0].clone()),
                            then_expr: Box::new(Expr::Conditional {
                                byte_offset: 0, /*HPOS*/
                                condition: Box::new(args[3].clone()),
                                then_expr: Box::new(args[2].clone()),
                                else_expr: Box::new(Expr::Number(f64::INFINITY)),
                            }),
                            else_expr: Box::new(args[1].clone()),
                        },
                    ]),
                );
            }
            "arrayRecordFinish" | "arrayRecordAbrupt" => {
                let abrupt = method == "arrayRecordAbrupt";
                let count = if abrupt { 5 } else { 7 };
                let (values, roots) = super::lower_call_args_rooted(ctx, &args[..count])?;
                // Save the operands in native roots before releasing the
                // record's locals on the escaping exception path.
                for release in &args[count..] {
                    let _ = lower_expr(ctx, release)?;
                }
                let values = values
                    .iter()
                    .map(|v| (DOUBLE, v.as_str()))
                    .collect::<Vec<_>>();
                // Both completions use the same single payload. Older HIR
                // shapes remain legal; its strict mode predicate selects the
                // original receiver before crossing the runtime boundary.
                let mode_bits = ctx.block().bitcast_double_to_i64(values[0].1);
                let mode = ctx
                    .block()
                    .icmp_eq(I64, &mode_bits, crate::nanbox::TAG_TRUE_I64);
                let payload =
                    ctx.block()
                        .select(crate::types::I1, &mode, DOUBLE, values[3].1, values[1].1);
                let mode_flag = ctx.block().zext(crate::types::I1, &mode, I32);
                if abrupt {
                    ctx.block().call_void(
                        "js_array_record_abrupt",
                        &[
                            (DOUBLE, &payload),
                            (DOUBLE, values[2].1),
                            (DOUBLE, values[4].1),
                            (I32, &mode_flag),
                        ],
                    );
                    ctx.block().unreachable();
                    return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
                }
                let done = if crate::type_analysis::is_bool_expr(ctx, &args[4]) {
                    let done_bits = ctx.block().bitcast_double_to_i64(values[4].1);
                    ctx.block()
                        .icmp_eq(I64, &done_bits, crate::nanbox::TAG_TRUE_I64)
                } else {
                    // IteratorClose consumes ToBoolean(done). Only an actual
                    // constructed Boolean permits the strict tag shortcut.
                    let truth = ctx
                        .block()
                        .call(I32, "js_is_truthy", &[(DOUBLE, values[4].1)]);
                    ctx.block().icmp_ne(I32, &truth, "0")
                };
                let done_flag = ctx.block().zext(crate::types::I1, &done, I32);
                let done_flag = ctx.block().shl(I32, &done_flag, "1");
                let flags = ctx.block().or(I32, &mode_flag, &done_flag);
                let throwing = matches!(args[6], Expr::Bool(true));
                let flags = if throwing {
                    ctx.block().or(I32, &flags, "4")
                } else {
                    flags
                };
                // #13645: with no `return` on the array iterator chain the
                // array arm's IteratorClose is unobservable: only the
                // protocol arm reaches the runtime.
                let result = if ctx.wpfacts.array_iterator_close_unwritten.get() {
                    crate::verify_facts::consumed(crate::verify_facts::Fact::IteratorClose, || {
                        serde_json::json!({})
                    });
                    let skipped = if throwing {
                        values[5].1.to_owned()
                    } else {
                        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                    };
                    let close_idx = ctx.new_block("arec.close");
                    let join_idx = ctx.new_block("arec.closed");
                    let (close_label, join_label) =
                        (ctx.block_label(close_idx), ctx.block_label(join_idx));
                    let skip_pred = ctx.block().label.clone();
                    ctx.block().cond_br(&mode, &close_label, &join_label);
                    ctx.current_block = close_idx;
                    let closed = ctx.block().call(
                        DOUBLE,
                        "js_array_record_finish",
                        &[
                            (DOUBLE, &payload),
                            (DOUBLE, values[2].1),
                            (DOUBLE, values[5].1),
                            (I32, &flags),
                        ],
                    );
                    let close_pred = ctx.block().label.clone();
                    ctx.block().br(&join_label);
                    ctx.current_block = join_idx;
                    ctx.block()
                        .phi(DOUBLE, &[(&closed, &close_pred), (&skipped, &skip_pred)])
                } else {
                    ctx.block().call(
                        DOUBLE,
                        "js_array_record_finish",
                        &[
                            (DOUBLE, &payload),
                            (DOUBLE, values[2].1),
                            (DOUBLE, values[5].1),
                            (I32, &flags),
                        ],
                    )
                };

                roots.release(ctx);
                return Ok(result);
            }
            "arrayRecordCloseAbsent" if ctx.wpfacts.array_iterator_close_unwritten.get() => {
                crate::verify_facts::consumed(crate::verify_facts::Fact::IteratorClose, || {
                    serde_json::json!({})
                });
                return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_TRUE)));
            }
            // The array arm of IteratorClose: nothing to observe (#13645).
            "arrayRecordClose" if ctx.wpfacts.array_iterator_close_unwritten.get() => {
                crate::verify_facts::consumed(crate::verify_facts::Fact::IteratorClose, || {
                    serde_json::json!({})
                });
                if matches!(args.get(4), Some(Expr::Bool(true))) {
                    return lower_expr(ctx, &args[3]);
                }
                return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
            }
            "arrayRecordCloseAbsent" => {
                let needs = ctx.block().call(I32, "js_array_record_close_absent", &[]);
                return Ok(crate::expr::i32_bool_to_nanbox(ctx.block(), &needs));
            }
            "arrayRecordClose" => {
                let (values, roots) = super::lower_call_args_rooted(ctx, args)?;
                let values = values
                    .iter()
                    .map(|v| (DOUBLE, v.as_str()))
                    .collect::<Vec<_>>();
                let result = ctx.block().call(DOUBLE, "js_array_record_close", &values);
                roots.release(ctx);
                return Ok(result);
            }
            "arrayRecordLength" => {
                // The entry proof owns the ordinary-array length fact.
                // Use the existing guarded property lowering and its shared cold body.
                return crate::lower_array_record_length::lower(ctx, &args[0]);
            }
            "arrayRecordIndex" => return lower_expr(ctx, &args[0]),
            "iteratorRestAppend" => {
                let (values, roots) = super::lower_call_args_rooted(ctx, args)?;
                let bits = ctx.block().bitcast_double_to_i64(&values[0]);
                let array = ctx.block().and(I64, &bits, POINTER_MASK_I64);
                let next = ctx.block().call(
                    I64,
                    "js_array_push_f64",
                    &[(I64, &array), (DOUBLE, &values[1])],
                );
                let tagged = ctx.block().or(I64, &next, crate::nanbox::POINTER_TAG_I64);
                let boxed = ctx.block().bitcast_i64_to_double(&tagged);
                roots.release(ctx);
                return Ok(boxed);
            }
            "iteratorNextMethod" => {
                let iter = lower_expr(ctx, &args[0])?;
                return Ok(ctx
                    .block()
                    .call(DOUBLE, "js_iterator_next_method", &[(DOUBLE, &iter)]));
            }
            // A step of a for-of whose payload local holds only proven
            // sync generators (`ElisionFacts::generator_sources`; a for-of
            // inside a transformed generator body, its record words being
            // captures): `next` is `%GeneratorPrototype%.next`, so the step
            // resumes the body directly. The payload stays in its local, as
            // the runtime step leaves it; the generator is rooted in its own
            // home word across the body call.
            "iteratorStep"
                if matches!(args.first(), Some(Expr::LocalGet(p))
                    if crate::array_record_stack::direct_generator(ctx, *p)) =>
            {
                let Expr::LocalGet(payload) = &args[0] else {
                    unreachable!("matched above");
                };
                let Expr::LocalSet(value_id, output_expr) = &args[2] else {
                    return Err(anyhow::anyhow!(
                        "iteratorStep requires a compiler-owned output binding"
                    ));
                };
                let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let g = lower_expr(ctx, &args[0])?;
                let (_, homes) = ctx.func.alloca_entry_root_record(1);
                let home = homes[0].clone();
                ctx.block().store_volatile(DOUBLE, &g, &home);
                let out = ctx.func.alloca_entry(DOUBLE);
                let (done, value) =
                    crate::array_record_stack::generator_resume(ctx, *payload, &home, &out);
                ctx.block().store_volatile(DOUBLE, &undefined, &home);
                // A step whose value is not read binds `undefined`, as the
                // runtime step with a null output does.
                let value = if matches!(args.get(3), Some(Expr::Bool(false))) {
                    undefined
                } else {
                    value
                };
                crate::expr::invalidate_local_write_facts(ctx, *value_id);
                crate::expr::bind_lowered_value_to_local(ctx, *value_id, &value, output_expr)?;
                return Ok(done);
            }
            "iteratorStep" => {
                let (values, roots) = super::lower_call_args_rooted(ctx, &args[..2])?;
                let iter = &values[0];
                let next = &values[1];
                let Expr::LocalSet(value_id, output_expr) = &args[2] else {
                    return Err(anyhow::anyhow!(
                        "iteratorStep requires a compiler-owned output binding"
                    ));
                };
                let slot = ctx.func.alloca_entry(DOUBLE);
                let out = if matches!(args.get(3), Some(Expr::Bool(false))) {
                    "null"
                } else {
                    &slot
                };
                let done = ctx.block().call(
                    I32,
                    "js_iterator_step",
                    &[(DOUBLE, iter), (DOUBLE, next), (crate::types::PTR, out)],
                );
                let value = if out == "null" {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                } else {
                    ctx.block().load(DOUBLE, &slot)
                };
                roots.release(ctx);
                crate::expr::invalidate_local_write_facts(ctx, *value_id);
                // Value can carry a heap edge. The regular local writer owns
                // its root/barrier and also handles module and captured slots.
                crate::expr::bind_lowered_value_to_local(ctx, *value_id, &value, output_expr)?;
                return Ok(crate::expr::i32_bool_to_nanbox(ctx.block(), &done));
            }
            "iteratorNextResult" => {
                let iter = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                return Ok(ctx
                    .block()
                    .call(DOUBLE, "js_iterator_next_result", &[(DOUBLE, &iter)]));
            }
            // The counted entry of a for-of source walk (`for_of_guard`):
            // `arrayRecordNeedsIterator(t, true)` over the walk's own source
            // temp. One call answers the IteratorRecord's array-mode proof
            // (bit 0) and the packed-f64 loop admission of the live head it
            // resolved (bit 1); the walk's counted loop over `t` consumes bit
            // 1 (`record_packed_admissions`) in place of its own guard call.
            // `t` is rebound to the resolved head, as the record entry does.
            "arrayRecordNeedsIterator" if matches!(args, [Expr::LocalGet(_), Expr::Bool(true)]) => {
                let Expr::LocalGet(source_id) = &args[0] else {
                    unreachable!("matched above");
                };
                let (values, roots) = super::lower_call_args_rooted(ctx, &args[..1])?;
                let (verdict, source) = walk_entry::lower(ctx, &values[0], *source_id);
                let admission = ctx
                    .record_packed_admissions
                    .get(source_id)
                    .cloned()
                    .unwrap_or_else(|| ctx.func.alloca_entry(crate::types::I1));
                let bit = ctx.block().and(I32, &verdict, "2");
                let admitted = ctx.block().icmp_ne(I32, &bit, "0");
                ctx.block().store(crate::types::I1, &admitted, &admission);
                ctx.record_packed_admissions.insert(*source_id, admission);
                let needs = ctx.block().and(I32, &verdict, "1");
                roots.release(ctx);
                crate::expr::invalidate_local_write_facts(ctx, *source_id);
                crate::expr::bind_lowered_value_to_local(ctx, *source_id, &source, &args[0])?;
                return Ok(crate::expr::i32_bool_to_nanbox(ctx.block(), &needs));
            }
            // #10524: the runtime guard of array destructuring over a source
            // with no static array proof — a NaN-boxed boolean, the same shape
            // `Expr::ArrayIterationPatched` produces for the proven arm.
            "arrayDestructureNeedsIterator" | "arrayRecordNeedsIterator" => {
                if method == "arrayRecordNeedsIterator" && args.is_empty() {
                    let writable = crate::expr::array_iteration_facts(&ctx.wpfacts).to_string();
                    let needs = ctx.block().call(
                        I32,
                        "js_array_record_literal_needs_iterator",
                        &[(I32, &writable)],
                    );
                    return Ok(crate::expr::i32_bool_to_nanbox(ctx.block(), &needs));
                }
                let source = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                // A walk reads its source again after this call. Left to the
                // register allocator the source would cross the call in a
                // spill slot nothing clears, so it crosses in a home that is
                // emptied on the way out.
                let walked = match args.first() {
                    Some(Expr::LocalGet(id))
                        if method == "arrayRecordNeedsIterator"
                            && !ctx.boxed_vars.contains(id)
                            && !ctx.closure_captures.contains_key(id) =>
                    {
                        let slot = ctx.locals.get(id).cloned();
                        slot.map(|slot| (slot, ctx.func.alloca_entry(DOUBLE)))
                    }
                    _ => None,
                };
                if let Some((_, home)) = &walked {
                    ctx.block().store_volatile(DOUBLE, &source, home);
                }
                let needs = if method == "arrayRecordNeedsIterator" {
                    let local = match args.first() {
                        Some(Expr::LocalGet(id)) => Some(*id),
                        _ => None,
                    };
                    crate::expr::array_iteration::check_walk(ctx, &source, local);
                    let writable = crate::expr::array_iteration::walk_facts(&ctx.wpfacts, local).to_string();
                    ctx.block().call(
                        I32,
                        "js_array_record_needs_iterator",
                        &[(DOUBLE, &source), (I32, &writable)],
                    )
                } else {
                    ctx.block().call(
                        I32,
                        "js_array_destructure_needs_iterator",
                        &[(DOUBLE, &source)],
                    )
                };
                if let Some((slot, home)) = &walked {
                    let source = crate::array_record_stack::take_from_home(ctx, home);
                    ctx.block().store(DOUBLE, &source, slot);
                }
                return Ok(crate::expr::i32_bool_to_nanbox(ctx.block(), &needs));
            }
            "iteratorCloseIfNotDone" | "iteratorCloseOnThrow" => {
                let count = if method == "iteratorCloseOnThrow" {
                    3
                } else {
                    2
                };
                let (values, roots) =
                    super::lower_call_args_rooted(ctx, &args[..args.len().min(count)])?;
                let values = values
                    .iter()
                    .map(|v| (DOUBLE, v.as_str()))
                    .collect::<Vec<_>>();
                let name = if count == 3 {
                    "js_iterator_close_on_throw"
                } else {
                    "js_iterator_close_if_not_done"
                };
                let result = ctx.block().call(DOUBLE, name, &values);
                roots.release(ctx);
                return Ok(result);
            }
            "requireObjectCoercible" => {
                let val = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                // #5247 (coverage gap): under `--debug-symbols`, the
                // destructuring lowering passes the object-pattern's source byte
                // offset as a second literal arg. Emit a `js_set_call_location`
                // immediately before the coercibility check so its throw renders
                // `at <file>:<line>` for THIS destructure rather than the stale
                // last-tracked call (which can be in an unrelated module). No-op
                // in the default build (offset arg absent / locations disabled).
                if ctx.strings.debug_locations_enabled()
                    && let Some(Expr::Number(off)) = args.get(1)
                {
                    let byte_offset = *off as u32;
                    crate::expr::calls::emit_call_location_at(ctx, byte_offset);
                }
                // The third arg words the TypeError; only the throw reads it.
                if let Some(Expr::String(text)) = args.get(2) {
                    let idx = ctx.strings.intern(text);
                    let text = format!("@{}", ctx.strings.entry(idx).bytes_global);
                    return Ok(ctx.block().call(
                        DOUBLE,
                        "js_require_object_coercible_at",
                        &[(DOUBLE, &val), (crate::types::PTR, &text)],
                    ));
                }
                return Ok(ctx.block().call(
                    DOUBLE,
                    "js_require_object_coercible",
                    &[(DOUBLE, &val)],
                ));
            }
            "iteratorRestToArray" => {
                let (arg_values, arg_group) =
                    super::lower_call_args_rooted(ctx, &args[..args.len().min(3)])?;
                let iter = arg_values.first().cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                let next = arg_values.get(1).cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                let done = arg_values.get(2).cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                let result = ctx.block().call(
                    DOUBLE,
                    "js_iterator_step_rest_to_array",
                    &[(DOUBLE, &iter), (DOUBLE, &next), (DOUBLE, &done)],
                );
                arg_group.release(ctx);
                return Ok(result);
            }
            // Next.js wall 53: runtime `require(absolutePath.json)` fallback.
            "requireJsonDisk" => {
                let specifier = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                return Ok(ctx.block().call(
                    DOUBLE,
                    "js_require_json_disk",
                    &[(DOUBLE, &specifier)],
                ));
            }
            // require.resolve node_modules subpath fallback.
            "requireResolveNodeModules" => {
                let (arg_values, arg_group) =
                    super::lower_call_args_rooted(ctx, &args[..args.len().min(2)])?;
                let from = arg_values.first().cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                let specifier = arg_values.get(1).cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                let result = ctx.block().call(
                    DOUBLE,
                    "js_require_resolve_node_modules",
                    &[(DOUBLE, &from), (DOUBLE, &specifier)],
                );
                arg_group.release(ctx);
                return Ok(result);
            }
            // Publish the CJS record before its body so same-thread recursive
            // requires see its current exports, including replacements. The
            // factory goes to the runtime's path entry for a reload.
            "registerPathModulePartial" => {
                let (arg_values, arg_group) =
                    super::lower_call_args_rooted(ctx, &args[..args.len().min(3)])?;
                let undefined = || double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let path = arg_values.first().cloned().unwrap_or_else(undefined);
                let record = arg_values.get(1).cloned().unwrap_or_else(undefined);
                let factory = arg_values.get(2).cloned().unwrap_or_else(undefined);
                ctx.block().call_void(
                    "js_register_path_module_partial",
                    &[(DOUBLE, &path), (DOUBLE, &record), (DOUBLE, &factory)],
                );
                arg_group.release(ctx);
                return Ok(undefined());
            }
            // The CommonJS support module's one runtime handoff.
            "cjsInstall" => {
                let (arg_values, arg_group) =
                    super::lower_call_args_rooted(ctx, &args[..args.len().min(2)])?;
                let undefined = || double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let cache = arg_values.first().cloned().unwrap_or_else(undefined);
                let main = arg_values.get(1).cloned().unwrap_or_else(undefined);
                let extensions = ctx.block().call(
                    DOUBLE,
                    "js_cjs_install",
                    &[(DOUBLE, &cache), (DOUBLE, &main)],
                );
                arg_group.release(ctx);
                return Ok(extensions);
            }
            // A literal CommonJS require (design CJS_LINK §2.2): the target's
            // idempotent init guard, then its record binding. No string, no
            // table: the edge was resolved at compile time.
            "cjsRequireEdge" => {
                let Some(Expr::ExternFuncRef { name, .. }) = args.first() else {
                    anyhow::bail!("cjsRequireEdge takes the target's imported record binding");
                };
                let Some(prefix) = ctx.import_function_prefixes.get(name).cloned() else {
                    anyhow::bail!("cjsRequireEdge: `{name}` is not a compiled module's binding");
                };
                let init_fn = format!("{prefix}__init");
                ctx.pending_declares
                    .push((init_fn.clone(), crate::types::VOID, vec![]));
                // SNAP census: the evaluation this guard starts was reached
                // by `require`, not by `import()` (instrumented compiles only).
                let census = crate::expr::snap_env_site::census_compile();
                if census {
                    ctx.block()
                        .call_void("js_snap_require_edge", &[(crate::types::I32, "1")]);
                }
                ctx.block().call_void(&init_fn, &[]);
                if census {
                    ctx.block()
                        .call_void("js_snap_require_edge", &[(crate::types::I32, "0")]);
                }
                return lower_expr(ctx, &args[0]);
            }
            // The callee of a proven call of a built-in namespace member, in a
            // facts-verification build (perry-hir `namespace_pairs`).
            "builtinMemberProven" => {
                let [value, Expr::String(ns), Expr::String(member)] = args else {
                    anyhow::bail!("{method} takes a value and two names");
                };
                let value = lower_expr(ctx, value)?;
                crate::verify_facts::builtin_member(ctx, &value, ns, member);
                return Ok(value);
            }
            // The admission of a for-of over a source annotated as a numeric
            // typed array (`for_of_guard::source_for_of`).
            "typedArrayForOfAdmits" => {
                let value = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                return Ok(ctx.block().call(
                    DOUBLE,
                    "js_typed_array_for_of_admits",
                    &[(DOUBLE, &value)],
                ));
            }
            "isBuiltin" => {
                let specifier = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                return Ok(ctx.block().call(
                    DOUBLE,
                    "js_module_is_builtin",
                    &[(DOUBLE, &specifier)],
                ));
            }
            // Resolved by the program's closed-world pass before codegen.
            "cjsOpen" => {
                anyhow::bail!(
                    "internal compiler error: `__perry_cjs_open()` reached codegen unresolved"
                );
            }
            // #6769: link `module.parent` before the wrapper body runs.
            "linkPathModuleParent" => {
                let record = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                ctx.block()
                    .call_void("js_link_path_module_parent", &[(DOUBLE, &record)]);
                return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
            }
            // Next.js wall 54: publish the final exports by absolute path.
            "registerPathModule" => {
                let (arg_values, arg_group) =
                    super::lower_call_args_rooted(ctx, &args[..args.len().min(2)])?;
                let path = arg_values.first().cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                let exports = arg_values.get(1).cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                ctx.block().call_void(
                    "js_register_path_module",
                    &[(DOUBLE, &path), (DOUBLE, &exports)],
                );
                let result = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                arg_group.release(ctx);
                return Ok(result);
            }
            // Next.js wall 54: resolve runtime `require(absolutePath.js)`.
            "requirePathModule" => {
                let path = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                return Ok(ctx
                    .block()
                    .call(DOUBLE, "js_require_path_module", &[(DOUBLE, &path)]));
            }
            // Presence bit for a real path module whose export value is
            // JavaScript `undefined` (which cannot itself signal a hit).
            "hasPathModule" => {
                let path = args.first().map_or_else(
                    || Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
                    |arg| lower_expr(ctx, arg),
                )?;
                return Ok(ctx
                    .block()
                    .call(DOUBLE, "js_has_path_module", &[(DOUBLE, &path)]));
            }
            // #10360: seeded into every module init under `--platform bun`
            // so the runtime can follow Bun where its Web APIs differ from
            // Node's (e.g. the Response null-body-status check).
            "setBunPlatform" => {
                ctx.block().call_void("js_set_bun_platform", &[]);
                return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
            }
            _ => {}
        }
    }

    // Web Fetch API dispatch — Response / Headers / Request / static
    // factories. Handled before the receiver-less early-out so that
    // `Response.json(v)` (object.is_none()) finds its runtime function.
    if let Some(val) = lower_fetch_native_method(ctx, module, method, object, args)? {
        return Ok(val);
    }

    // `perry/i18n.t(key, params?)` is the i18n entry point. The
    // perry-transform i18n pass already replaced the first arg with
    // an `Expr::I18nString { key, string_idx, params, ... }` containing
    // all the metadata the codegen needs to resolve the translation
    // at compile time. The wrapping `t()` call is therefore identity:
    // we just lower `args[0]` (the I18nString) and return its value.
    // Without this case, the receiver-less early-out below would
    // discard the I18nString and return `double 0.0`, which prints
    // as `0` instead of the translated text.
    if module == "perry/i18n"
        && method == "t"
        && object.is_none()
        && let Some(first) = args.first()
    {
        return lower_expr(ctx, first);
    }

    // Node util.types predicate calls lower to a receiver-less
    // NativeMethodCall with either the direct `util/types` key or the
    // object-valued `util.types` namespace key.
    if matches!(module, "util/types" | "util.types") && class_name.is_none() && object.is_none() {
        if method == "isAsyncFunction" {
            if let Some(is_async) = args
                .first()
                .and_then(|arg| util_types_arg_is_async_function_static(ctx, arg))
            {
                return Ok(nanbox_bool_literal(is_async));
            }
            let value = if let Some(first) = args.first() {
                lower_expr(ctx, first)?
            } else {
                double_literal(0.0)
            };
            return Ok(ctx.block().call(
                DOUBLE,
                "js_util_types_is_async_function",
                &[(DOUBLE, &value)],
            ));
        }
        let runtime = match method {
            "isArgumentsObject" => Some("js_util_types_is_arguments_object"),
            "isPromise" => Some("js_util_types_is_promise"),
            "isBigIntObject" => Some("js_util_types_is_big_int_object"),
            "isArrayBuffer" => Some("js_util_types_is_array_buffer"),
            "isSharedArrayBuffer" => Some("js_util_types_is_shared_array_buffer"),
            "isAnyArrayBuffer" => Some("js_util_types_is_any_array_buffer"),
            "isArrayBufferView" => Some("js_util_types_is_array_buffer_view"),
            "isDataView" => Some("js_util_types_is_data_view"),
            "isTypedArray" => Some("js_util_types_is_typed_array"),
            "isUint8Array" => Some("js_util_types_is_uint8_array"),
            "isInt8Array" => Some("js_util_types_is_int8_array"),
            "isInt16Array" => Some("js_util_types_is_int16_array"),
            "isUint16Array" => Some("js_util_types_is_uint16_array"),
            "isInt32Array" => Some("js_util_types_is_int32_array"),
            "isUint32Array" => Some("js_util_types_is_uint32_array"),
            "isFloat16Array" => Some("js_util_types_is_float16_array"),
            "isFloat32Array" => Some("js_util_types_is_float32_array"),
            "isFloat64Array" => Some("js_util_types_is_float64_array"),
            "isUint8ClampedArray" => Some("js_util_types_is_uint8_clamped_array"),
            "isBigInt64Array" => Some("js_util_types_is_big_int64_array"),
            "isBigUint64Array" => Some("js_util_types_is_big_uint64_array"),
            "isMap" => Some("js_util_types_is_map"),
            "isMapIterator" => Some("js_util_types_is_map_iterator"),
            "isProxy" => Some("js_util_types_is_proxy"),
            "isExternal" => Some("js_util_types_is_external"),
            "isModuleNamespaceObject" => Some("js_util_types_is_module_namespace_object"),
            "isSet" => Some("js_util_types_is_set"),
            "isSetIterator" => Some("js_util_types_is_set_iterator"),
            "isWeakMap" => Some("js_util_types_is_weak_map"),
            "isWeakSet" => Some("js_util_types_is_weak_set"),
            "isDate" => Some("js_util_types_is_date"),
            "isRegExp" => Some("js_util_types_is_reg_exp"),
            "isAsyncFunction" => Some("js_util_types_is_async_function"),
            "isGeneratorFunction" => Some("js_util_types_is_generator_function"),
            "isGeneratorObject" => Some("js_util_types_is_generator_object"),
            "isNativeError" => Some("js_util_types_is_native_error"),
            "isKeyObject" => Some("js_util_types_is_key_object"),
            "isCryptoKey" => Some("js_util_types_is_crypto_key"),
            "isNumberObject" => Some("js_util_types_is_number_object"),
            "isStringObject" => Some("js_util_types_is_string_object"),
            "isBooleanObject" => Some("js_util_types_is_boolean_object"),
            "isSymbolObject" => Some("js_util_types_is_symbol_object"),
            "isBoxedPrimitive" => Some("js_util_types_is_boxed_primitive"),
            _ => None,
        };
        if let Some(runtime) = runtime {
            let value = if let Some(first) = args.first() {
                lower_expr(ctx, first)?
            } else {
                crate::nanbox::double_literal(0.0)
            };
            return Ok(ctx.block().call(DOUBLE, runtime, &[(DOUBLE, &value)]));
        }
    }

    // `BigInt.asIntN(bits, x)` / `BigInt.asUintN(bits, x)` (#bigint statics).
    // Lowered to a receiver-less NativeMethodCall on the "bigint" module; emit
    // a direct call to the runtime entry (ToIndex + BigInt brand check +
    // two's-complement wrap).
    if module == "bigint" && object.is_none() {
        let runtime = match method {
            "asIntN" => Some("js_bigint_as_int_n_call"),
            "asUintN" => Some("js_bigint_as_uint_n_call"),
            _ => None,
        };
        if let Some(runtime) = runtime {
            // #11789 sweep: `bits` is held across the value's evaluation.
            let (arg_values, arg_group) = super::lower_call_args_rooted(ctx, args)?;
            let bits = arg_values
                .first()
                .cloned()
                .unwrap_or_else(|| crate::nanbox::double_literal(0.0));
            let value = arg_values
                .get(1)
                .cloned()
                .unwrap_or_else(|| crate::nanbox::double_literal(0.0));
            let result = ctx
                .block()
                .call(DOUBLE, runtime, &[(DOUBLE, &bits), (DOUBLE, &value)]);
            arg_group.release(ctx);
            return Ok(result);
        }
    }

    // node:perf_hooks → native/perf_hooks.rs (performance.* + PerformanceObserver).
    if let Some(v) = perf_hooks::lower_perf_hooks_method(ctx, module, method, object, args)? {
        return Ok(v);
    }

    // node:v8 (#3137/#3138/#3140). serialize/deserialize + heap-stat/snapshot
    // helpers route to the `js_v8_*` runtime entry points. All are receiver-less
    // statics.
    if module == "v8" && object.is_none() {
        let runtime = match method {
            "serialize" => Some(("js_v8_serialize", 1usize)),
            "deserialize" => Some(("js_v8_deserialize", 1)),
            "getHeapStatistics" => Some(("js_v8_get_heap_statistics", 0)),
            "getHeapCodeStatistics" => Some(("js_v8_get_heap_code_statistics", 0)),
            "getHeapSpaceStatistics" => Some(("js_v8_get_heap_space_statistics", 0)),
            "cachedDataVersionTag" => Some(("js_v8_cached_data_version_tag", 0)),
            "getHeapSnapshot" => Some(("js_v8_get_heap_snapshot", 1)),
            "writeHeapSnapshot" => Some(("js_v8_write_heap_snapshot", 2)),
            // #3679: diagnostic-control / coverage helpers — Node-shaped no-op
            // callables returning `undefined` (Perry has no V8 engine to drive
            // real flag mutation or coverage capture). Args are evaluated for
            // side effects then ignored.
            "setFlagsFromString"
            | "takeCoverage"
            | "stopCoverage"
            | "setHeapSnapshotNearHeapLimit" => Some(("js_v8_noop_undefined", 0)),
            _ => None,
        };
        if let Some((fname, arity)) = runtime {
            // #11789 sweep: every argument (the surplus ones, which Node
            // ignores, included) is evaluated in order and each is held across
            // the ones after it.
            let (arg_values, arg_group) = super::lower_call_args_rooted(ctx, args)?;
            let lowered: Vec<String> = (0..arity)
                .map(|i| {
                    arg_values.get(i).cloned().unwrap_or_else(|| {
                        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                    })
                })
                .collect();
            let call_args: Vec<(crate::types::LlvmType, &str)> =
                lowered.iter().map(|arg| (DOUBLE, arg.as_str())).collect();
            let result = ctx.block().call(DOUBLE, fname, &call_args);
            arg_group.release(ctx);
            return Ok(result);
        }
    }

    // #3679: chained sub-namespace calls fold to a NativeMethodCall with a
    // `class_name` (`v8.startupSnapshot.isBuildingSnapshot()`,
    // `v8.promiseHooks.onInit(fn)`). Dispatch them statically.
    if module == "v8" {
        // startupSnapshot helpers ignore their arguments (Perry never builds a
        // snapshot); evaluate args for side effects then call the no-arg helper.
        let v8_sub = match (class_name, method) {
            (Some("startupSnapshot"), "isBuildingSnapshot") => Some("js_v8_is_building_snapshot"),
            (
                Some("startupSnapshot"),
                "addSerializeCallback" | "addDeserializeCallback" | "setDeserializeMainFunction",
            ) => Some("js_v8_throw_not_building_snapshot"),
            _ => None,
        };
        if let Some(fname) = v8_sub {
            for a in args {
                let _ = lower_expr(ctx, a)?;
            }
            return Ok(ctx.block().call(DOUBLE, fname, &[]));
        }

        // #3139: promiseHooks registrars install real lifecycle hooks. Pass the
        // callback (onInit/&c.) or options object (createHook) as the first arg.
        let v8_hook = match (class_name, method) {
            (Some("promiseHooks"), "onInit") => Some("js_v8_promise_hooks_on_init"),
            (Some("promiseHooks"), "onBefore") => Some("js_v8_promise_hooks_on_before"),
            (Some("promiseHooks"), "onAfter") => Some("js_v8_promise_hooks_on_after"),
            (Some("promiseHooks"), "onSettled") => Some("js_v8_promise_hooks_on_settled"),
            (Some("promiseHooks"), "createHook") => Some("js_v8_promise_hooks_create_hook"),
            _ => None,
        };
        if let Some(fname) = v8_hook {
            // #11789 sweep: the callback is held across the surplus arguments.
            let (arg_values, arg_group) = super::lower_call_args_rooted(ctx, args)?;
            let arg = arg_values
                .first()
                .cloned()
                .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
            let result = ctx.block().call(DOUBLE, fname, &[(DOUBLE, &arg)]);
            arg_group.release(ctx);
            return Ok(result);
        }

        // #3142: named-import GCProfiler instances lower their method calls to
        // NativeMethodCall with `class_name == "GCProfiler"`. Route those to
        // the same small runtime state machine as namespace-member calls.
        if class_name == Some("GCProfiler")
            && matches!(method, "start" | "stop")
            && let Some(object) = object
        {
            // #11789 sweep: the profiler is held across the (ignored)
            // arguments' evaluation.
            let (recv, _extras, arg_group) = super::lower_operands_rooted(ctx, object, args)?;
            let fname = if method == "start" {
                "js_v8_gc_profiler_start"
            } else {
                "js_v8_gc_profiler_stop"
            };
            let result = ctx.block().call(DOUBLE, fname, &[(DOUBLE, &recv)]);
            arg_group.release(ctx);
            return Ok(result);
        }
    }

    if module == "crypto"
        && class_name == Some("ECDH")
        && method == "convertKey"
        && object.is_none()
    {
        // #11789 sweep: key, encodings and format are each held across the
        // ones after them.
        let (arg_values, arg_group) = super::lower_call_args_rooted(ctx, args)?;
        let lowered: Vec<String> = (0..5)
            .map(|i| {
                arg_values
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
            })
            .collect();
        let blk = ctx.block();
        let result = blk.call(
            DOUBLE,
            "js_crypto_ecdh_convert_key",
            &[
                (DOUBLE, &lowered[0]),
                (DOUBLE, &lowered[1]),
                (DOUBLE, &lowered[2]),
                (DOUBLE, &lowered[3]),
                (DOUBLE, &lowered[4]),
            ],
        );
        arg_group.release(ctx);
        return Ok(result);
    }

    if module == "crypto"
        && class_name == Some("Certificate")
        && matches!(
            method,
            "verifySpkac" | "exportPublicKey" | "exportChallenge"
        )
        && object.is_none()
    {
        let input = if let Some(arg) = args.first() {
            lower_expr(ctx, arg)?
        } else {
            double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
        };
        let runtime = match method {
            "verifySpkac" => "js_crypto_certificate_verify_spkac",
            "exportPublicKey" => "js_crypto_certificate_export_public_key",
            "exportChallenge" => "js_crypto_certificate_export_challenge",
            _ => unreachable!(),
        };
        return Ok(ctx.block().call(DOUBLE, runtime, &[(DOUBLE, &input)]));
    }
}
