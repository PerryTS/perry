//! InstanceOf..JsonParseWithReviver.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.
//!
//! # Layer 1 migrated module (#7615, slice 2)
//!
//! Nothing here names `expr::temp_root`. Multi-operand arms go through
//! [`crate::rooting::with_operands_rooted`]; the two `RegExp` arms, whose
//! receiver is live across a collection point this module *emits* rather than
//! lowers, go through [`crate::rooting::with_operands_rooted_across_call`].
//! `crate::rooting::migration_ledger` fails the build if this module reaches
//! back into the raw API. Single-operand arms keep their plain `lower_expr` —
//! with nothing lowered after the operand there is no window and
//! `operand_protection` would answer `Reuse` (the template's rule, #7617).
//!
//! ## What the migration found
//!
//! **`with (o) { x = f() }` (`Expr::WithSet`).** The receiver AND the interned
//! property key were materialised above the RHS, then used below it. The key is
//! a load from a `__perry_init_strings_*` handle global — a registered root that
//! evacuation **rewrites** — so the register named from-space while the global
//! did not. That is #7114 exactly, in a second arm: the write landed under a
//! garbage key, on a stale receiver. Both now materialise below the group's
//! re-read.
//!
//! **Operand-to-operand windows** in `delete o[k]` (both the string-key and the
//! dynamic form), `x instanceof <dynamic>`, `path.join`, `path.win32.*`,
//! `path.relative`, `path.basename(p, ext)`, `arr.includes(v, from)`,
//! `arr.splice(...)`, `Array.from(it, fn)`, `Object.groupBy` / `Map.groupBy`,
//! `s.match(re)` / `s.matchAll(re)`, `JSON.parse(t, reviver)` and `a[i]++`.
//!
//! ## `a[i]++` / `o.f++`: what #7628 asked for, and what it turned out to be
//!
//! The read-modify-write arms consume their operands at four calls with
//! collection points between them, and #7628 filed the single group-wide
//! re-read as a live #7154. It asked for a per-use-re-read combinator; slice 6
//! had already built one (`RootedGroup`), so both arms use it and no new
//! primitive arrived with this caller.
//!
//! **But the operand half was not a live bug, and the sabotage arm is how that
//! was established rather than argued.** Collapsing the per-use re-reads back
//! to one — and, for `PropertyUpdate`, removing the receiver's root outright —
//! leaves the emitted IR unchanged in the relevant respect: `root_reload`
//! (#7280) rematerialises the slot load at every use a collection point can
//! reach, *including* through the `ptrtoint` + `and POINTER_MASK` handle
//! derivation that #7280's own taxonomy files as case (a). The per-use re-reads
//! are kept because they are free (the pass emits them anyway) and they stop
//! these arms depending on a pass with a documented side condition, but they
//! are not the repair. `expr/issue7628_rooting_tests.rs` records the measurement
//! and names those two tests as pipeline assertions, not lowering assertions.
//!
//! The repair is the **result**: for a BigInt element, `js_to_numeric` /
//! `js_numeric_step` hand back a heap `BigIntHeader`, and the one the
//! expression yields is live across `js_dyn_index_set` — a user setter — as a
//! bare call result with no slot for `root_reload` to reload from. That is the
//! taxonomy's case (d), and `RootedGroup::adopt_emitted` closes it, gated on
//! `is_provably_not_bigint` so a typed-array element pays nothing.

#[cfg(test)]
#[path = "claimed_string_key_tests.rs"]
mod claimed_string_key_tests;

use anyhow::Result;
use perry_hir::{Expr, WithSetFallback};

use crate::nanbox::{POINTER_MASK_I64, double_literal};
use crate::rooting;
use crate::type_analysis::{is_claimed_string_key, reads_as_string};
use crate::types::{DOUBLE, I1, I32, I64, PTR};

use super::{
    FnCtx, emit_root_nanbox_store_on_block, emit_shadow_slot_bind_for_local,
    emit_string_literal_global, extract_array_of_object_shape, i32_bool_to_nanbox,
    lower_array_literal, lower_expr, lower_js_args_array, nanbox_pointer_inline,
    nanbox_string_inline, unbox_cell_or_zero, unbox_str_handle, unbox_to_i64,
};

/// Reserved runtime class id for a built-in constructor usable as a class
/// heritage (`class S extends Array {}`). Used to register the subclass →
/// built-in parent edge so `new S() instanceof Array` walks the class chain
/// and matches. The ids MUST stay in sync with the `instanceof <Builtin>`
/// match in `lower_instanceof` (this file) and the per-id branches in
/// perry-runtime/src/object/instanceof.rs. Returns `None` for names without a
/// reserved id (those can't be subclassed with working `instanceof` yet).
pub(crate) fn builtin_parent_reserved_class_id(name: &str) -> Option<u32> {
    Some(match name {
        "Error" => 0xFFFF0001,
        "TypeError" => 0xFFFF0010,
        "RangeError" => 0xFFFF0011,
        "ReferenceError" => 0xFFFF0012,
        "SyntaxError" => 0xFFFF0013,
        "AggregateError" => 0xFFFF0014,
        "EvalError" => 0xFFFF0015,
        "URIError" => 0xFFFF0016,
        // #6364 — keep in sync with the `lower_instanceof` match above and
        // `CLASS_ID_SUPPRESSED_ERROR` so `class X extends SuppressedError {}`
        // walks the parent edge and `new X() instanceof SuppressedError` holds.
        "SuppressedError" => 0xFFFF003E,
        "Date" => 0xFFFF0020,
        "RegExp" => 0xFFFF0021,
        "Map" => 0xFFFF0022,
        "Set" => 0xFFFF0023,
        "Array" => 0xFFFF0024,
        "ArrayBuffer" => 0xFFFF0025,
        "SharedArrayBuffer" => 0xFFFF002E,
        "DataView" => 0xFFFF002B,
        "WeakMap" => 0xFFFF002C,
        "WeakSet" => 0xFFFF002D,
        "WeakRef" => 0xFFFF0064,
        "FinalizationRegistry" => 0xFFFF0065,
        "Promise" => 0xFFFF0027,
        "Number" => 0xFFFF00D0,
        "String" => 0xFFFF00D1,
        "Boolean" => 0xFFFF00D2,
        "BigInt" => 0xFFFF00D3,
        "Symbol" => 0xFFFF00D4,
        "Int8Array" => 0xFFFF0030,
        "Uint8Array" => 0xFFFF0004,
        "Int16Array" => 0xFFFF0032,
        "Uint16Array" => 0xFFFF0033,
        "Int32Array" => 0xFFFF0034,
        "Uint32Array" => 0xFFFF0035,
        "Float32Array" => 0xFFFF0036,
        "Float64Array" => 0xFFFF0037,
        "Uint8ClampedArray" => 0xFFFF0038,
        "BigInt64Array" => 0xFFFF0039,
        "BigUint64Array" => 0xFFFF003A,
        "Function" => 0xFFFF00F0,
        "ReadableStream" => 0xFFFF0060,
        "WritableStream" => 0xFFFF0061,
        "TransformStream" => 0xFFFF0062,
        "URL" => 0xFFFF0063,
        "EventTarget" => 0xFFFF2406,
        "Event" => 0xFFFF2403,
        "CustomEvent" => 0xFFFF2404,
        "AbortController" => 0xFFFF2401,
        "AbortSignal" => 0xFFFF2402,
        "DOMException" => 0xFFFF2405,
        // #10556: `class Sub extends EventEmitter {}` — same shape as the
        // Array/Map/Set/Error builtins above. Without this edge,
        // `new Sub() instanceof EventEmitter` never reaches the class-chain
        // walk in `js_instanceof` and falls back to the dynamic-dispatch
        // handle/prototype probes in perry-runtime/src/object/instanceof.rs,
        // which don't recognize a genuine subclass ObjectHeader. Keep in
        // sync with `CLASS_ID_EVENT_EMITTER` there.
        "EventEmitter" => 0xFFFF0076,
        // #10599: `class Sub extends EventEmitterAsyncResource {}` needs the
        // same parent edge as plain EventEmitter above -- without it,
        // `get_parent_class_id` never resolves for this id, and the
        // getPrototypeOf-identity fallback in
        // perry-runtime/src/object/class_registry/state.rs
        // (`reserved_native_parent_prototype_bits`) never runs. Keep in sync
        // with `CLASS_ID_EVENT_EMITTER_ASYNC_RESOURCE` there.
        "EventEmitterAsyncResource" => 0xFFFF0077,
        "AsyncLocalStorage" => 0xFFFF0078,
        "AsyncResource" => 0xFFFF0079,
        // G1 (STREAM-PAYLOAD-DESIGN): `class X extends Readable` must link
        // `X.prototype` to node's `Readable.prototype`, which carries the
        // stream methods; the instances own only their state. Keep in sync
        // with the classic-stream ids of `lower_instanceof` above and
        // `reserved_native_parent_prototype_bits` in perry-runtime.
        "Readable" => 0xFFFF0071,
        "Writable" => 0xFFFF0072,
        "Duplex" => 0xFFFF0073,
        "Transform" => 0xFFFF0074,
        "PassThrough" => 0xFFFF0075,
        "Gzip" => perry_abi::native_class_ids::GZIP,
        "Gunzip" => perry_abi::native_class_ids::GUNZIP,
        "Deflate" => perry_abi::native_class_ids::DEFLATE,
        "Inflate" => perry_abi::native_class_ids::INFLATE,
        "DeflateRaw" => perry_abi::native_class_ids::DEFLATE_RAW,
        "InflateRaw" => perry_abi::native_class_ids::INFLATE_RAW,
        "Unzip" => perry_abi::native_class_ids::UNZIP,
        "BrotliCompress" => perry_abi::native_class_ids::BROTLI_COMPRESS,
        "BrotliDecompress" => perry_abi::native_class_ids::BROTLI_DECOMPRESS,
        "ZstdCompress" => perry_abi::native_class_ids::ZSTD_COMPRESS,
        "ZstdDecompress" => perry_abi::native_class_ids::ZSTD_DECOMPRESS,
        _ => return None,
    })
}

/// #10477: HIR hands `x instanceof F` with an IMPORTED `F` to codegen as a
/// dynamic RHS (the binding's `ExternFuncRef` value), because only codegen
/// knows what the import resolved to. Returns `true` when the static
/// `js_instanceof(v, <class id>)` path below still answers the question, so the
/// value is never materialized:
///
/// - an imported CLASS: its value is the INT32 class-ref immediate that
///   `js_instanceof_dynamic` would only unpack back to the same id. The filter
///   mirrors `ExternFuncRef`'s value lowering (`dyn_extern_i18n.rs`), so class
///   metadata that is not this lexical binding never claims it;
/// - a binding that is not a compiled source-module import (a V8-fallback or
///   node-submodule import, an FFI `declare function`, an unresolved name): its
///   value form is a placeholder, and these keep their reserved-id mapping.
///
/// Every other import (a function constructor, an exported `const` holding
/// one, a CJS `module.exports = F`) has no class id, so the static path folded
/// it to id 0 and the check was always `false`. `name == ty` confines this to
/// the bare-identifier RHS; a parenthesized or cast RHS was dynamic before.
fn imported_instanceof_rhs_is_static(ctx: &FnCtx<'_>, ty: &str, ty_expr: &Expr) -> bool {
    let Expr::ExternFuncRef { name, .. } = ty_expr else {
        return false;
    };
    if name != ty {
        return false;
    }
    // A renamed node-submodule import (`import { ReadableStream as RN }`):
    // the reserved-id table below is keyed by the built-in name, and `ty` is
    // only the local one. The binding's value is the constructor itself, so
    // the runtime answers by its constructor identity, as `new RN(...)` does.
    if ctx
        .import_function_node_submodule
        .get(name)
        .is_some_and(|(_, exported)| exported != name)
    {
        return false;
    }
    let imported_class = ctx.class_ids.contains_key(name)
        && !ctx.imported_vars.contains(name)
        && !ctx.namespace_imports.contains(name);
    imported_class
        || !ctx.import_function_prefixes.contains_key(name)
        || ctx.import_function_v8_specifiers.contains_key(name)
}

fn emit_with_key(ctx: &mut FnCtx<'_>, property: &str) -> (String, String) {
    let key_idx = ctx.strings.intern(property);
    let key_entry = ctx.strings.entry(key_idx);
    let key_global = format!("@{}", key_entry.handle_global);
    let key_box = ctx.block().load(DOUBLE, &key_global);
    let key_bits = ctx.block().bitcast_double_to_i64(&key_box);
    let key_raw = ctx.block().and(I64, &key_bits, POINTER_MASK_I64);
    (key_box, key_raw)
}

/// `value`, re-read after a dead-zone check of `id` when `id` is the seeded
/// cell of a `let` or `const` that code before its declaration can reach: a
/// read of such a cell throws while the declaration has not run.
fn after_dead_zone_check(ctx: &mut FnCtx<'_>, id: u32, value: &str) -> Result<String> {
    if !ctx.strings.tdz_seeded.contains(&id)
        || !(ctx.closure_captures.contains_key(&id) || ctx.boxed_vars.contains(&id))
    {
        return Ok(value.to_string());
    }
    rooting::with_rooted_group(ctx, 1, |ctx, group| {
        // The read can collect, on its throwing path.
        let value = group.adopt_emitted(ctx, rooting::Repr::Boxed, value, true);
        lower_expr(ctx, &Expr::LocalGet(id))?;
        Ok(group.reread_emitted(ctx, value))
    })
}

fn store_prelowered_local(ctx: &mut FnCtx<'_>, id: u32, value: &str) -> Result<String> {
    super::invalidate_local_write_facts(ctx, id);
    if crate::scope_env::access::write_back_boxed_local(ctx, id, value)? {
        // The shared writer decodes the container and shades its new edge.
    } else if let Some(&capture_idx) = ctx.closure_captures.get(&id) {
        let closure_ptr = super::current_closure_ptr_value(ctx, "captured with-fallback set")?;
        let value_bits = ctx.block().bitcast_double_to_i64(value);
        ctx.block().call_void(
            "js_closure_set_capture_bits",
            &[
                (I64, &closure_ptr),
                (I32, &capture_idx.to_string()),
                (I64, &value_bits),
            ],
        );
        // The runtime capture setter owns the precise slot barrier.
    } else if crate::expr::store_canonical_local_from_double(ctx, id, value, None) {
        // Repsel Phase 1: canonical-i32 local — the prelowered value entered
        // the (only) i32 slot through the NaN-safe ToInt32 conversion. This
        // matches the pre-phase observable behavior: the parallel-shadow
        // mirror below wrote the same slot, and every read preferred it.
    } else if let Some(slot) = ctx.locals.get(&id).cloned() {
        ctx.block().store(DOUBLE, value, &slot);
        if let Some(slot_idx) = ctx.shadow_slot_map.get(&id).copied() {
            emit_shadow_slot_bind_for_local(ctx, id);
            let value_bits = ctx.block().bitcast_double_to_i64(value);
            ctx.block().call_void(
                "js_shadow_slot_set",
                &[(I32, &slot_idx.to_string()), (I64, &value_bits)],
            );
        }
        if let Some(i32_slot) = ctx.i32_counter_slots.get(&id).cloned() {
            let value_i64 = ctx.block().fptosi(DOUBLE, value, I64);
            let value_i32 = ctx.block().trunc(I64, &value_i64, I32);
            ctx.block().store(I32, &value_i32, &i32_slot);
        }
    } else if let Some(global_name) = ctx.module_globals.get(&id).cloned() {
        let g_ref = format!("@{}", global_name);
        emit_root_nanbox_store_on_block(ctx.block(), value, &g_ref);
    }
    Ok(value.to_string())
}

/// One runtime call over every argument of a `path` method: the NaN-boxed
/// operands go into one stack buffer and the runtime reads their bytes (heap
/// or inline) without unboxing or materialising any of them, validates them,
/// and allocates only the result. No allocation happens between the operand
/// reads, so no operand needs a root across the call (#7621).
fn lower_path_values_call(
    ctx: &mut FnCtx<'_>,
    entry: &'static str,
    operands: &[&Expr],
) -> Result<String> {
    let n = operands.len();
    rooting::with_operands_rooted(ctx, operands, |ctx, vals| {
        let buf = ctx.func.alloca_entry_array(DOUBLE, n);
        for (i, v) in vals.iter().enumerate() {
            let blk = ctx.block();
            let slot = blk.gep(DOUBLE, &buf, &[(I64, &format!("{}", i))]);
            blk.store(DOUBLE, v, &slot);
        }
        let ptr_reg = ctx.block().next_reg();
        ctx.block().emit_raw(format!(
            "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
            ptr_reg, n, buf
        ));
        let blk = ctx.block();
        let result = blk.call(I64, entry, &[(PTR, &ptr_reg), (I32, &n.to_string())]);
        Ok(nanbox_string_inline(blk, &result))
    })
}

/// The arguments, in order, of a `path.resolve` / `path.win32.resolve` call:
/// HIR spells it as a resolve over a left-leaning chain of resolve-joins.
fn path_resolve_operands<'e>(expr: &'e Expr, operands: &mut Vec<&'e Expr>) {
    use perry_hir::PathWin32Method as M;
    let (head, last) = match expr {
        Expr::PathResolve(head) => (&**head, None),
        Expr::PathResolveJoin(head, last) => (&**head, Some(&**last)),
        Expr::PathWin32 {
            method: M::Resolve | M::ResolveJoin,
            args,
        } => (&args[0], args.get(1)),
        _ => unreachable!("not a path.resolve node"),
    };
    match head {
        Expr::PathResolveJoin(..)
        | Expr::PathWin32 {
            method: M::ResolveJoin,
            ..
        } => path_resolve_operands(head, operands),
        _ => operands.push(head),
    }
    operands.extend(last);
}

/// `delete obj[key]` of a string key, as an `i32`.
fn delete_string_key(ctx: &mut FnCtx<'_>, obj_box: &str, key_box: &str) -> String {
    let blk = ctx.block();
    // SSO-safe key unbox — `js_object_delete_field`
    // dereferences the key as `*StringHeader`. #214 class.
    let key_handle = unbox_str_handle(blk, key_box);
    // Raw receiver: primitive `delete prim[k]` no-ops to `true`.
    blk.call(
        I32,
        "js_object_delete_field_value",
        &[(DOUBLE, obj_box), (I64, &key_handle)],
    )
}

/// [`delete_string_key`] of a key that is only declared a string: a value of
/// another kind takes the delete for any key.
fn delete_claimed_string_key(ctx: &mut FnCtx<'_>, obj_box: &str, key_box: &str) -> String {
    let is_string = crate::lower_call::property_get::emit_is_string_tag(ctx, key_box);
    let string_idx = ctx.new_block("delkey.string");
    let other_idx = ctx.new_cold_block("delkey.other");
    let merge_idx = ctx.new_block("delkey.merge");
    let string_l = ctx.block_label(string_idx);
    let other_l = ctx.block_label(other_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_string, &string_l, &other_l);
    ctx.current_block = string_idx;
    let deleted = delete_string_key(ctx, obj_box, key_box);
    let string_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = other_idx;
    let other = ctx.block().call(
        I32,
        "js_object_delete_dynamic_value",
        &[(DOUBLE, obj_box), (DOUBLE, key_box)],
    );
    let other_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = merge_idx;
    ctx.block()
        .phi(I32, &[(&deleted, &string_end), (&other, &other_end)])
}

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr, value_discarded: bool) -> Result<String> {
    match expr {
        Expr::WithGet {
            object,
            property,
            fallback,
        } => {
            let obj = lower_expr(ctx, object)?;
            let (_key_box, key_raw) = emit_with_key(ctx, property);
            let has = ctx.block().call(
                I32,
                "js_with_has_binding",
                &[(DOUBLE, &obj), (I64, &key_raw)],
            );
            let has_bool = ctx.block().icmp_ne(I32, &has, "0");

            let hit_idx = ctx.new_block("with.get.hit");
            let miss_idx = ctx.new_cold_block("with.get.miss");
            let merge_idx = ctx.new_block("with.get.merge");
            let hit_label = ctx.block_label(hit_idx);
            let miss_label = ctx.block_label(miss_idx);
            let merge_label = ctx.block_label(merge_idx);
            ctx.block().cond_br(&has_bool, &hit_label, &miss_label);

            ctx.current_block = hit_idx;
            let hit = ctx.block().call(
                DOUBLE,
                "js_with_get_binding",
                &[(DOUBLE, &obj), (I64, &key_raw)],
            );
            let hit_after = ctx.block().label.clone();
            if !ctx.block().is_terminated() {
                ctx.block().br(&merge_label);
            }

            ctx.current_block = miss_idx;
            let miss = lower_expr(ctx, fallback)?;
            let miss_after = ctx.block().label.clone();
            if !ctx.block().is_terminated() {
                ctx.block().br(&merge_label);
            }

            ctx.current_block = merge_idx;
            Ok(ctx
                .block()
                .phi(DOUBLE, &[(&hit, &hit_after), (&miss, &miss_after)]))
        }
        Expr::WithSet {
            object,
            property,
            value,
            fallback,
            strict,
        } => {
            // #7615 slice 2: `obj` was live across the RHS's lowering, and so
            // was the interned key — whose register is a load from a
            // `__perry_init_strings_*` handle global that evacuation rewrites
            // (#7114). Root the receiver across the RHS and materialise the key
            // BELOW the re-read; the HasBinding probe still runs after the RHS.
            rooting::with_operands_rooted(ctx, &[object, value], |ctx, vals| {
                let (obj, value_reg) = (vals[0].clone(), vals[1].clone());
                // HasBinding can run a proxy trap or a Symbol.unscopables getter.
                let mut roots = rooting::open_rooted_group(2);
                let owner = roots.adopt_emitted(ctx, rooting::Repr::Boxed, &obj, true);
                let rhs = roots.adopt_emitted(
                    ctx,
                    rooting::Repr::Boxed,
                    &value_reg,
                    !super::expr_produces_non_pointer_bits_by_construction(ctx, value),
                );
                let (_, key_raw) = emit_with_key(ctx, property);
                // HasBinding probe AFTER the RHS evaluates — matches V8/node
                // (`with (o) { var x = delete o.x; }` writes the hoisted var,
                // not o.x — test262 variable/binding-resolution.js judges
                // against node's order, not the spec's resolve-reference-first).
                let had = ctx.block().call(
                    I32,
                    "js_with_has_binding",
                    &[(DOUBLE, &obj), (I64, &key_raw)],
                );
                let obj = roots.reread_emitted(ctx, owner);
                let value_reg = roots.reread_emitted(ctx, rhs);
                roots.release(ctx);
                let (key_box, key_raw) = emit_with_key(ctx, property);
                let had_bool = ctx.block().icmp_ne(I32, &had, "0");

                let hit_idx = ctx.new_block("with.set.hit");
                let miss_idx = ctx.new_cold_block("with.set.miss");
                let merge_idx = ctx.new_block("with.set.merge");
                let hit_label = ctx.block_label(hit_idx);
                let miss_label = ctx.block_label(miss_idx);
                let merge_label = ctx.block_label(merge_idx);
                ctx.block().cond_br(&had_bool, &hit_label, &miss_label);

                ctx.current_block = hit_idx;
                let strict_i32 = if *strict { "1" } else { "0" };
                let hit = ctx.block().call(
                    DOUBLE,
                    "js_with_set_binding",
                    &[
                        (DOUBLE, &obj),
                        (I64, &key_raw),
                        (DOUBLE, &value_reg),
                        (I32, strict_i32),
                    ],
                );
                let hit_after = ctx.block().label.clone();
                if !ctx.block().is_terminated() {
                    ctx.block().br(&merge_label);
                }

                ctx.current_block = miss_idx;
                let miss = match fallback {
                    WithSetFallback::Local(id) => {
                        let value = after_dead_zone_check(ctx, *id, &value_reg)?;
                        store_prelowered_local(ctx, *id, &value)?
                    }
                    WithSetFallback::ThrowReferenceError => ctx.block().call(
                        DOUBLE,
                        "js_throw_reference_error_unresolvable_assignment",
                        &[(DOUBLE, &key_box)],
                    ),
                    WithSetFallback::ThrowConstAssignment(id) => {
                        after_dead_zone_check(ctx, *id, &value_reg)?;
                        let (key_box, _) = emit_with_key(ctx, property);
                        ctx.block().call(
                            DOUBLE,
                            "js_throw_type_error_const_assignment",
                            &[(DOUBLE, &key_box)],
                        )
                    }
                    WithSetFallback::Ignore => value_reg.clone(),
                };
                let miss_after = ctx.block().label.clone();
                if !ctx.block().is_terminated() {
                    ctx.block().br(&merge_label);
                }

                ctx.current_block = merge_idx;
                Ok(ctx
                    .block()
                    .phi(DOUBLE, &[(&hit, &hit_after), (&miss, &miss_after)]))
            })
        }
        Expr::InstanceOf {
            expr: e,
            ty,
            ty_expr,
        } => {
            // v0.5.749: dynamic dispatch when the type is a runtime
            // expression (function arg, local holding a class ref).
            // The runtime helper `js_instanceof_dynamic` extracts the
            // class_id from the INT32 NaN-tag and walks the chain.
            // Refs #420 / #618 followup.
            //
            // #7615 slice 2: `v` is live across the RHS's lowering, so the pair
            // is rooted as a group. The static-RHS path below lowers nothing
            // after `v` and keeps its plain `lower_expr`.
            if let Some(ty_e) = ty_expr
                .as_deref()
                .filter(|ty_e| !imported_instanceof_rhs_is_static(ctx, ty, ty_e))
            {
                return rooting::with_operands_rooted(ctx, &[e, ty_e], |ctx, vals| {
                    Ok(ctx.block().call(
                        DOUBLE,
                        "js_instanceof_dynamic",
                        &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1])],
                    ))
                });
            }
            let v = lower_expr(ctx, e)?;
            if let Some((submod_key, exported_name)) = ctx.import_function_node_submodule.get(ty)
                && submod_key == "diagnostics_channel"
                && matches!(exported_name.as_str(), "Channel" | "BoundedChannel")
            {
                let install_sym = crate::nm_install::nm_submod_install_symbol(submod_key);
                let submod_label = emit_string_literal_global(ctx, submod_key);
                let name_label = emit_string_literal_global(ctx, exported_name);
                let submod_len = submod_key.len();
                let name_len = exported_name.len();
                let blk = ctx.block();
                if let Some(s) = install_sym {
                    blk.call_void(s, &[]);
                }
                let ty_v = blk.call(
                    DOUBLE,
                    "js_node_submodule_export_as_function",
                    &[
                        (PTR, &submod_label),
                        (I32, &submod_len.to_string()),
                        (PTR, &name_label),
                        (I32, &name_len.to_string()),
                    ],
                );
                return Ok(blk.call(
                    DOUBLE,
                    "js_instanceof_dynamic",
                    &[(DOUBLE, &v), (DOUBLE, &ty_v)],
                ));
            }
            // A known non-constructor built-in namespace RHS (`Math`, `JSON`,
            // `Reflect`, `Atomics`) has no [[Call]]/[[Construct]], so
            // `x instanceof Math` throws a TypeError rather than folding to
            // `false`. These never map to a real class id, so without this they
            // would take the `cid == 0` → `js_instanceof(_, 0)` → `false` path.
            // The LHS `v` was already lowered above (its side effects run), so
            // just emit the throwing helper. Only fires for a bare identifier
            // RHS (no member/dynamic `ty_expr`) that isn't shadowed by a user
            // binding — a user `const Math = class {}` lands in `class_ids`.
            if matches!(ty.as_str(), "Math" | "JSON" | "Reflect" | "Atomics")
                && !ctx.class_ids.contains_key(ty)
            {
                return Ok(ctx
                    .block()
                    .call(DOUBLE, "js_instanceof_noncallable_rhs", &[]));
            }
            // Built-in Error subclasses have reserved CLASS_ID_* constants
            // in the runtime (see crates/perry-runtime/src/error.rs). Map
            // them by name here so `e instanceof TypeError` works even
            // though there's no user class definition.
            let imported_from_fs = ctx
                .imported_class_sources
                .get(ty)
                .map(|source| source.strip_prefix("node:").unwrap_or(source) == "fs")
                .unwrap_or(false);
            let imported_from_net = ctx
                .imported_class_sources
                .get(ty)
                .map(|source| source.strip_prefix("node:").unwrap_or(source) == "net")
                .unwrap_or(false);
            // #6003: a user-defined class lexically shadows a same-named
            // built-in (`class Headers {}` vs the fetch global), so the
            // bare-identifier RHS must resolve to the USER class id before
            // the reserved built-in mapping below. `class_ids` holds only
            // user classes (local `hir.classes` + cross-module imported
            // user classes); plain built-in names never appear in it, so
            // unshadowed built-ins keep their reserved ids.
            if let Some(cid) = ctx.class_ids.get(ty).copied() {
                // The declaration's function object owns computed static
                // members, including @@hasInstance. A class id alone loses that
                // observable GetMethod (even for a primitive LHS).
                // `js_class_value` is non-collecting and returns a pinned value.
                let rhs = super::emit_class_value(ctx.block(), cid);
                return Ok(ctx.block().call(
                    DOUBLE,
                    "js_instanceof_dynamic",
                    &[(DOUBLE, &v), (DOUBLE, &rhs)],
                ));
            }
            let cid = match ty.as_str() {
                "Error" => 0xFFFF0001u32,
                "TypeError" => 0xFFFF0010u32,
                "RangeError" => 0xFFFF0011u32,
                "ReferenceError" => 0xFFFF0012u32,
                "SyntaxError" => 0xFFFF0013u32,
                "AggregateError" => 0xFFFF0014u32,
                "EvalError" | "globalThis.EvalError" => 0xFFFF0015u32,
                "URIError" | "globalThis.URIError" => 0xFFFF0016u32,
                // #6364 — SuppressedError (TC39 explicit-resource-management).
                // Must match `CLASS_ID_SUPPRESSED_ERROR` in
                // perry-runtime/src/disposable.rs. The instance is a
                // GC_TYPE_OBJECT carrying this class id, so the runtime
                // class-id chain fast-path matches it (see instanceof.rs).
                "SuppressedError" => 0xFFFF003Eu32,
                // Uint8Array / Buffer — runtime answers both from the shared
                // view classifier (perry-runtime object/view_brand.rs). They
                // are distinct ids because a plain Uint8Array is NOT a
                // Buffer (#11239); keep in sync with `BUFFER_TYPE_ID` and
                // `NODE_BUFFER_CLASS_ID` in perry-runtime/src/buffer/header.rs.
                "Uint8Array" => 0xFFFF0004u32,
                "Buffer" => 0xFFFF000Cu32,
                // Other %TypedArray% kinds (#3148). The runtime resolves the
                // actual kind from the typed array's header + class_id_for_kind in
                // instanceof.rs; these reserved ids must match the
                // CLASS_ID_* constants in perry-runtime/src/typedarray.rs.
                "Int8Array" => 0xFFFF0030u32,
                "Int16Array" => 0xFFFF0032u32,
                "Uint16Array" => 0xFFFF0033u32,
                "Int32Array" => 0xFFFF0034u32,
                "Uint32Array" => 0xFFFF0035u32,
                "Float32Array" => 0xFFFF0036u32,
                "Float64Array" => 0xFFFF0037u32,
                "Uint8ClampedArray" => 0xFFFF0038u32,
                "BigInt64Array" => 0xFFFF0039u32,
                "BigUint64Array" => 0xFFFF003Au32,
                "Float16Array" => 0xFFFF003Bu32,
                // Built-in JS types: Date, RegExp, Map, Set. The runtime
                // detects these via per-type registries (or, for Date,
                // by checking that the value is a finite f64 timestamp).
                "Date" => 0xFFFF0020u32,
                "RegExp" => 0xFFFF0021u32,
                "Map" => 0xFFFF0022u32,
                "Set" => 0xFFFF0023u32,
                // `Array` — runtime detects via GC_TYPE_ARRAY at obj-8.
                "Array" => 0xFFFF0024u32,
                "Number" => 0xFFFF00D0u32,
                "String" => 0xFFFF00D1u32,
                "Boolean" => 0xFFFF00D2u32,
                "BigInt" => 0xFFFF00D3u32,
                "Symbol" => 0xFFFF00D4u32,
                // `ArrayBuffer` — runtime detects BufferHeader storage marked
                // with Perry's ArrayBuffer side registry.
                "ArrayBuffer" => 0xFFFF0025u32,
                "SharedArrayBuffer" => 0xFFFF002Eu32,
                // WeakMap / WeakSet: real instances match via a runtime probe
                // (CLASS_ID_WEAKMAP/CLASS_ID_WEAKSET in weakref.rs, #5834) —
                // see the matching arm in perry-runtime/src/object/instanceof.rs.
                // DataView has no such probe yet (returns false independently),
                // but this reserved id still lets a `class S extends DataView {}`
                // subclass instance match via the class-chain walk. Refs
                // class/subclass-builtins/subclass-{WeakMap,WeakSet,DataView}.
                "DataView" => 0xFFFF002Bu32,
                "WeakMap" => 0xFFFF002Cu32,
                "WeakSet" => 0xFFFF002Du32,
                // WeakRef / FinalizationRegistry instances carry these ids on
                // their header (CLASS_ID_WEAKREF / CLASS_ID_FINALIZATION_REGISTRY
                // in perry-runtime/src/weakref.rs), so the class-id match needs
                // no probe. They must stay distinct from every probe id above:
                // they once shared 0x29/0x2A with `Request`/`Headers`.
                "WeakRef" => 0xFFFF0064u32,
                "FinalizationRegistry" => 0xFFFF0065u32,
                // `Blob` — stream consumers allocate a scoped Blob-shaped
                // ObjectHeader tagged with this reserved class id.
                "Blob" => 0xFFFF0026u32,
                // `File` — Blob registry handles with file metadata. Keep the
                // distinct id in sync with the fetch kind-probe in runtime.
                "File" => 0xFFFF002Fu32,
                // `Promise` — runtime detects via GC_TYPE_PROMISE because
                // Promise values are raw promise allocations, not ObjectHeader
                // instances with a class_id field.
                "Promise" => 0xFFFF0027u32,
                "AsyncLocalStorage" => 0xFFFF0078u32,
                "AsyncResource" => 0xFFFF0079u32,
                // WHATWG fetch types. Like Blob/streams these are pointer-tagged
                // small-int handles; the runtime resolves them via the stdlib
                // fetch kind-probe (`res instanceof Response`, etc.).
                "Response" => 0xFFFF0028u32,
                "Request" => 0xFFFF0029u32,
                "Headers" => 0xFFFF002Au32,
                // #1545: Web Streams. Handles are numeric ids; the runtime
                // resolves these via the stdlib stream-kind probe rather than
                // the class chain (`ts.readable instanceof ReadableStream`,
                // `rs.pipeThrough(ts) instanceof ReadableStream`, …).
                "ReadableStream" => 0xFFFF0060u32,
                "WritableStream" => 0xFFFF0061u32,
                "TransformStream" => 0xFFFF0062u32,
                "URL" => 0xFFFF0063u32,
                // node:stream/web codec stream constructors are heap
                // ObjectHeader instances with runtime-owned class IDs.
                "TextEncoderStream" => 0x7FFFFF30u32,
                "TextDecoderStream" => 0x7FFFFF31u32,
                "CompressionStream" => 0x7FFFFF32u32,
                "DecompressionStream" => 0x7FFFFF33u32,
                // node:perf_hooks entry classes. Runtime classifies the
                // shaped entry objects returned by performance.mark/measure.
                // #3871: Performance / PerformanceObserverEntryList /
                // PerformanceResourceTiming moved off 0x87/0x88/0x86 (which
                // collided with fs Dirent/ReadStream/Dir) to 0x8E/0x8F/0x8D.
                // Keep in sync with perry-runtime/src/perf_hooks.rs.
                "Performance" => 0xFFFF008Eu32,
                "PerformanceEntry" => 0xFFFF0080u32,
                "PerformanceMark" => 0xFFFF0081u32,
                "PerformanceMeasure" => 0xFFFF0082u32,
                "PerformanceObserverEntryList" => 0xFFFF008Fu32,
                "PerformanceResourceTiming" => 0xFFFF008Du32,
                "Console" => 0xFFFF0083u32,
                // Temporal reference types. A Temporal value is a NaN-boxed
                // brand-tagged cell; the runtime resolves these reserved ids via
                // a brand-kind probe in object/instanceof.rs. Keep in sync with
                // perry-runtime/src/temporal/mod.rs (CLASS_ID_TEMPORAL_*).
                "Temporal.Duration" => 0xFFFF0200u32,
                "Temporal.Instant" => 0xFFFF0201u32,
                "Temporal.PlainDate" => 0xFFFF0202u32,
                "Temporal.PlainTime" => 0xFFFF0203u32,
                "Temporal.PlainDateTime" => 0xFFFF0204u32,
                "Temporal.PlainYearMonth" => 0xFFFF0205u32,
                "Temporal.PlainMonthDay" => 0xFFFF0206u32,
                "Temporal.ZonedDateTime" => 0xFFFF0207u32,
                "AbortController" | "globalThis.AbortController" => 0xFFFF2401u32,
                "AbortSignal" | "globalThis.AbortSignal" => 0xFFFF2402u32,
                "Event" | "globalThis.Event" => 0xFFFF2403u32,
                "CustomEvent" | "globalThis.CustomEvent" => 0xFFFF2404u32,
                "DOMException" | "globalThis.DOMException" => 0xFFFF2405u32,
                // #6301. Keep in sync with
                // perry-runtime/src/event_target.rs::CLASS_ID_EVENT_TARGET.
                // A plain `new EventTarget()` carries this id on its header; a
                // `class X extends EventTarget` instance reaches it through the
                // parent edge the class registry wires at definition time.
                "EventTarget" | "globalThis.EventTarget" => 0xFFFF2406u32,
                // #340/#341. Keep in sync with TEXT_{ENCODER,DECODER}_CLASS_ID
                // in perry-runtime/src/text.rs. These instances are ordinary
                // objects carrying the class id on their header, so the runtime
                // class-id chain matches them with no probe -- the same shape as
                // EventTarget above. Before they became ordinary objects there
                // was no id to name here, so `e instanceof TextEncoder` folded
                // to `js_instanceof(_, 0)` == false where node says true.
                "TextEncoder" | "globalThis.TextEncoder" => 0xFFFF2407u32,
                "TextDecoder" | "globalThis.TextDecoder" => 0xFFFF2408u32,
                // node:fs constructor exports. Keep these ids in sync with
                // perry-runtime/src/fs/mod.rs and instanceof.rs.
                "fs.Dir" => 0xFFFF0086u32,
                "Dir" if imported_from_fs => 0xFFFF0086u32,
                "fs.Dirent" => 0xFFFF0087u32,
                "Dirent" if imported_from_fs => 0xFFFF0087u32,
                "fs.ReadStream" | "fs.FileReadStream" => 0xFFFF0088u32,
                "ReadStream" | "FileReadStream" if imported_from_fs => 0xFFFF0088u32,
                "fs.WriteStream" | "fs.FileWriteStream" => 0xFFFF0089u32,
                "WriteStream" | "FileWriteStream" if imported_from_fs => 0xFFFF0089u32,
                "fs.Stats" => 0xFFFF008Au32,
                "Stats" if imported_from_fs => 0xFFFF008Au32,
                "fs.Utf8Stream" => 0xFFFF008Bu32,
                "Utf8Stream" if imported_from_fs => 0xFFFF008Bu32,
                // node:net `Stream` is an alias for `Socket`. Both are native
                // small-handle values, so runtime probes the net socket map.
                "net.Socket" | "net.Stream" => 0xFFFF00B4u32,
                "Socket" | "Stream" if imported_from_net => 0xFFFF00B4u32,
                "ReadStream" | "tty.ReadStream" => 0xFFFF0084u32,
                "WriteStream" | "tty.WriteStream" => 0xFFFF0085u32,
                "SecureContext" | "tls.SecureContext" => 0xFFFF00B5u32,
                "WASI" | "wasi.WASI" => 0xFFFF00B2u32,
                "Crypto" => 0xFFFF00C0u32,
                "SubtleCrypto" => 0xFFFF00C1u32,
                "CryptoKey" => 0xFFFF00C2u32,
                // `Object` — every non-primitive matches per ECMAScript;
                // reserved id mapped in the runtime. A `cid = 0` fallback would not match: the runtime
                // gates `class_id == 0` → false (#585), so `{} instanceof Object` needs a real id here.
                "Object" => 0xFFFF0050u32,
                // `Function` — every callable value (function declaration,
                // expression, arrow, method, bound function, native handle,
                // built-in constructor) is `instanceof Function`. The runtime
                // resolves this reserved id by testing callability rather than
                // walking a class chain. Keep in sync with
                // perry-runtime/src/object/instanceof.rs (CLASS_ID_FUNCTION).
                "Function" => 0xFFFF00F0u32,
                _ => ctx.class_ids.get(ty).copied().unwrap_or_else(|| {
                    // Keep in sync with perry-runtime/src/object/instanceof.rs.
                    let classic_stream_cid = match ty.as_str() {
                        "Stream" => Some(0xFFFF0070u32),
                        "Readable" => Some(0xFFFF0071u32),
                        "Writable" => Some(0xFFFF0072u32),
                        "Duplex" => Some(0xFFFF0073u32),
                        "Transform" => Some(0xFFFF0074u32),
                        "PassThrough" => Some(0xFFFF0075u32),
                        _ => None,
                    };
                    if let Some(cid) = classic_stream_cid {
                        return cid;
                    }
                    let native_event_cid = match ty.as_str() {
                        // Keep in sync with perry-runtime/src/object/instanceof.rs.
                        "EventEmitter" => Some(0xFFFF0076u32),
                        "EventEmitterAsyncResource" => Some(0xFFFF0077u32),
                        _ => None,
                    };
                    if let Some(cid) = native_event_cid {
                        return cid;
                    }
                    // Issue #574: `b instanceof Lib.A` where Lib is a
                    // namespace import. The HIR captures the receiver
                    // as a dotted `ty` ("Lib.A") which `class_ids`
                    // doesn't have. Strip the namespace prefix and
                    // re-lookup by the bare class name when the prefix
                    // matches a known namespace import.
                    if let Some((ns, cls)) = ty.split_once('.')
                        && ctx.namespace_imports.contains(ns)
                    {
                        return ctx.class_ids.get(cls).copied().unwrap_or(0);
                    }
                    0
                }),
            };
            let cid_str = cid.to_string();
            Ok(ctx
                .block()
                .call(DOUBLE, "js_instanceof", &[(DOUBLE, &v), (I32, &cid_str)]))
        }

        // -------- delete obj.prop / delete obj["prop"] --------
        // Recognize the two common shapes:
        //   - PropertyGet { object, property: <static name> }
        //   - IndexGet { object, index: <string literal or local> }
        // Both lower to js_object_delete_field with the static or
        // dynamic key. Anything else is a no-op stub returning true.
        Expr::Delete(operand) => {
            match operand.as_ref() {
                Expr::WithGet {
                    object,
                    property,
                    fallback,
                } => {
                    let obj = lower_expr(ctx, object)?;
                    let (_key_box, key_raw) = emit_with_key(ctx, property);
                    let has = ctx.block().call(
                        I32,
                        "js_with_has_binding",
                        &[(DOUBLE, &obj), (I64, &key_raw)],
                    );
                    let has_bool = ctx.block().icmp_ne(I32, &has, "0");

                    let hit_idx = ctx.new_block("with.delete.hit");
                    let miss_idx = ctx.new_cold_block("with.delete.miss");
                    let merge_idx = ctx.new_block("with.delete.merge");
                    let hit_label = ctx.block_label(hit_idx);
                    let miss_label = ctx.block_label(miss_idx);
                    let merge_label = ctx.block_label(merge_idx);
                    ctx.block().cond_br(&has_bool, &hit_label, &miss_label);

                    ctx.current_block = hit_idx;
                    let deleted = ctx.block().call(
                        I32,
                        "js_with_delete_binding",
                        &[(DOUBLE, &obj), (I64, &key_raw)],
                    );
                    let deleted_bit = ctx.block().icmp_ne(I32, &deleted, "0");
                    let hit_tagged = ctx.block().select(
                        crate::types::I1,
                        &deleted_bit,
                        I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    let hit = ctx.block().bitcast_i64_to_double(&hit_tagged);
                    let hit_after = ctx.block().label.clone();
                    if !ctx.block().is_terminated() {
                        ctx.block().br(&merge_label);
                    }

                    ctx.current_block = miss_idx;
                    let fallback_delete = Expr::Delete(fallback.clone());
                    let miss = lower_expr(ctx, &fallback_delete)?;
                    let miss_after = ctx.block().label.clone();
                    if !ctx.block().is_terminated() {
                        ctx.block().br(&merge_label);
                    }

                    ctx.current_block = merge_idx;
                    Ok(ctx
                        .block()
                        .phi(DOUBLE, &[(&hit, &hit_after), (&miss, &miss_after)]))
                }
                // #1344: `delete process.env.X` must unset the real OS
                // environment, not just the cached env dict — reads lower to
                // `EnvGet` → `js_getenv_value` → `std::env::var`, so a generic
                // object-field delete would leave the var still readable.
                // `process.env.X` / `process.env[expr]` lower to
                // `EnvGet` / `EnvGetDynamic`, so the delete operand is one of
                // those. Route to `js_removeenv(key)` and yield `true` (delete
                // of a configurable own property always succeeds in Node).
                Expr::EnvGet(name) => {
                    let key_idx = ctx.strings.intern(name);
                    let key_handle_global =
                        format!("@{}", ctx.strings.entry(key_idx).handle_global);
                    let blk = ctx.block();
                    let key_box = blk.load(DOUBLE, &key_handle_global);
                    let key_handle = unbox_to_i64(blk, &key_box);
                    blk.call_void("js_removeenv", &[(I64, &key_handle)]);
                    Ok(blk.bitcast_i64_to_double(crate::nanbox::TAG_TRUE_I64))
                }
                Expr::EnvGetDynamic(name_expr) => {
                    let key_handle = super::helpers::env_key_handle(ctx, name_expr)?;
                    let blk = ctx.block();
                    blk.call_void("js_removeenv", &[(I64, &key_handle)]);
                    Ok(blk.bitcast_i64_to_double(crate::nanbox::TAG_TRUE_I64))
                }
                // `delete x` of a global reference (sloppy only; strict code
                // rejects it at parse time; reached through a `with` fallback):
                // DeleteBinding on the global Environment Record = [[Delete]]
                // on the global object. An absent binding deletes nothing and
                // yields true; it never throws.
                #[cfg(feature = "native-frontend-host")]
                Expr::Call { callee, args, .. }
                    if matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. }
                        if name == "js_global_get_or_throw_unresolved")
                        && matches!(args.as_slice(), [Expr::String(_)]) =>
                {
                    let [Expr::String(key)] = args.as_slice() else {
                        unreachable!()
                    };
                    let binding = Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(
                            crate::expr::property_get::globalget::global_object_value(),
                        ),
                        property: key.clone(),
                    };
                    lower_expr(ctx, &Expr::Delete(Box::new(binding)))
                }
                Expr::PropertyGet {
                    object, property, ..
                } => {
                    let obj_box = lower_expr(ctx, object)?;
                    // `delete null.x` / `delete undefined.x` → TypeError. The
                    // `delete` algorithm calls `ToObject(GetBase)` on a property
                    // reference, which throws for a nullish base.
                    ctx.block()
                        .call(DOUBLE, "js_require_object_coercible", &[(DOUBLE, &obj_box)]);
                    let key_idx = ctx.strings.intern(property);
                    let key_handle_global =
                        format!("@{}", ctx.strings.entry(key_idx).handle_global);
                    let strict = if ctx.is_strict_fn { "1" } else { "0" };
                    let blk = ctx.block();
                    let key_box = blk.load(DOUBLE, &key_handle_global);
                    let key_handle = unbox_to_i64(blk, &key_box);
                    // Pass the RAW receiver: `delete (primitive).field` must no-op
                    // to `true`, not unbox a non-object as a garbage ObjectHeader*.
                    // A named key: the runtime's delete shape step.
                    let i32_v = blk.call(
                        I32,
                        "js_object_delete_named_value",
                        &[(DOUBLE, &obj_box), (I64, &key_handle)],
                    );
                    Ok(blk.call(DOUBLE, "js_delete_result", &[(I32, &i32_v), (I32, strict)]))
                }
                // `delete o["k"]`: a literal key is a named delete, as `delete o.k`.
                Expr::IndexGet { object, index, .. }
                    if matches!(index.as_ref(), Expr::String(_)) =>
                {
                    let Expr::String(property) = index.as_ref() else {
                        unreachable!()
                    };
                    let obj_box = lower_expr(ctx, object)?;
                    ctx.block()
                        .call(DOUBLE, "js_require_object_coercible", &[(DOUBLE, &obj_box)]);
                    let key_idx = ctx.strings.intern(property);
                    let key_handle_global =
                        format!("@{}", ctx.strings.entry(key_idx).handle_global);
                    let strict = if ctx.is_strict_fn { "1" } else { "0" };
                    let blk = ctx.block();
                    let key_box = blk.load(DOUBLE, &key_handle_global);
                    let key_handle = unbox_to_i64(blk, &key_box);
                    let i32_v = blk.call(
                        I32,
                        "js_object_delete_named_value",
                        &[(DOUBLE, &obj_box), (I64, &key_handle)],
                    );
                    Ok(blk.call(DOUBLE, "js_delete_result", &[(I32, &i32_v), (I32, strict)]))
                }
                Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }
                    if reads_as_string(ctx, index) =>
                {
                    let claimed_key = is_claimed_string_key(ctx, index);
                    // #7615 slice 2: the receiver is live across the key's
                    // lowering, and the key is unboxed to a raw `StringHeader*`
                    // below it — slice 1b's `BufferSlice` shape.
                    rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        let (obj_box, key_box) = (vals[0].clone(), vals[1].clone());
                        // `delete null[k]` / `delete undefined[k]` → TypeError, after
                        // the key expression is evaluated (spec
                        // EvaluatePropertyAccessWithExpressionKey: RequireObjectCoercible
                        // runs after ToPropertyKey's operand is evaluated).
                        ctx.block().call(
                            DOUBLE,
                            "js_require_object_coercible",
                            &[(DOUBLE, &obj_box)],
                        );
                        super::builtin_write_guard::check(ctx, index, &obj_box, &key_box, None);
                        let strict = if ctx.is_strict_fn { "1" } else { "0" };
                        let i32_v = if claimed_key {
                            delete_claimed_string_key(ctx, &obj_box, &key_box)
                        } else {
                            delete_string_key(ctx, &obj_box, &key_box)
                        };
                        let blk = ctx.block();
                        Ok(blk.call(DOUBLE, "js_delete_result", &[(I32, &i32_v), (I32, strict)]))
                    })
                }
                // delete obj[expr] — route dynamic keys through the runtime so
                // string-valued locals (for example `delete fn[name]`) still
                // use the ordinary property-delete path instead of being
                // misread as numeric array indexes.
                Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
                    rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        let (obj_box, idx_box) = (vals[0].clone(), vals[1].clone());
                        ctx.block().call(
                            DOUBLE,
                            "js_require_object_coercible",
                            &[(DOUBLE, &obj_box)],
                        );
                        super::builtin_write_guard::check(ctx, index, &obj_box, &idx_box, None);
                        let strict = if ctx.is_strict_fn { "1" } else { "0" };
                        let blk = ctx.block();
                        // Raw receiver: primitive `delete prim[expr]` no-ops to `true`.
                        let i32_v = blk.call(
                            I32,
                            "js_object_delete_dynamic_value",
                            &[(DOUBLE, &obj_box), (DOUBLE, &idx_box)],
                        );
                        Ok(blk.call(DOUBLE, "js_delete_result", &[(I32, &i32_v), (I32, strict)]))
                    })
                }
                _ => {
                    let _ = lower_expr(ctx, operand)?;
                    Ok(ctx
                        .block()
                        .bitcast_i64_to_double(crate::nanbox::TAG_TRUE_I64))
                }
            }
        }

        // -------- Sequence (comma operator) --------
        // Evaluate every sub-expression in order, return the last.
        Expr::Sequence(exprs) => {
            let mut last = double_literal(0.0);
            let mut this_runs = super::layout_read::this_run::List::default();
            for (i, e) in exprs.iter().enumerate() {
                this_runs.before(ctx, i);
                last = super::layout_read::this_run::step(ctx, Some(e), |ctx| {
                    // Every operand but the last is evaluated for its effect only
                    // (`FnCtx::discard_this_expr`); the last is the list's value.
                    ctx.discard_this_expr = value_discarded || i + 1 < exprs.len();
                    lower_expr(ctx, e)
                })?;
                this_runs.after(ctx, i);
            }
            Ok(last)
        }

        // -------- Array.from(iterable) — stub returns the iterable as-is --------
        // Array.from(iterable) — clone via js_array_clone which
        // handles arrays, Sets (→ js_set_to_array), Maps (→ entries).
        Expr::ArrayFrom(iter, _) => {
            // #2773: `js_array_from_value` throws TypeError for null/undefined
            // sources (and keeps number/boolean/symbol -> []) before delegating
            // to the existing `js_array_clone` materialization. Pass the raw
            // NaN-boxed value (NOT unboxed) so the tag bits survive.
            let iter_box = lower_expr(ctx, iter)?;
            let blk = ctx.block();
            let result = blk.call(I64, "js_array_from_value", &[(DOUBLE, &iter_box)]);
            Ok(nanbox_pointer_inline(blk, &result))
        }

        Expr::ArrayFromArrayLikeHoley(iter) => {
            let iter_box = lower_expr(ctx, iter)?;
            let blk = ctx.block();
            let result = blk.call(
                I64,
                "js_array_from_arraylike_holey_value",
                &[(DOUBLE, &iter_box)],
            );
            Ok(nanbox_pointer_inline(blk, &result))
        }

        // `Iterator.from(x)` (#2874): `js_iterator_from` is the same runtime
        // entry as the `Iterator.from` function object. It takes and returns a
        // NaN-boxed f64, so pass the boxed value straight through.
        Expr::IteratorFrom(iter) => {
            let iter_box = lower_expr(ctx, iter)?;
            let blk = ctx.block();
            Ok(blk.call(DOUBLE, "js_iterator_from", &[(DOUBLE, &iter_box)]))
        }

        // Tagged-template strings literal — build cooked array, build raw
        // array, then fetch/init the frozen per-call-site template object.
        // Same emit shape as the generic `Expr::Array` lowering but with
        // the template-object initialization sandwiched in.
        Expr::TaggedTemplateStrings {
            site_id,
            cooked,
            raw,
        } => {
            // Materialize cooked array — go through lower_array_literal so
            // SSO + GC + length-init logic stays in one place.
            let cooked_box = lower_array_literal(ctx, cooked)?;
            // #11789 sweep: the cooked array is held across the raw array's
            // allocation below.
            let mut template_group = crate::rooting::open_rooted_group(1);
            let cooked_root =
                template_group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &cooked_box, true);
            // Materialize raw array — same path, but all elements are
            // String literals (built at HIR lowering from each quasi's
            // `.raw` text), so build a Vec<Expr::String> on the fly.
            let raw_exprs: Vec<Expr> = raw.iter().map(|s| Expr::String(s.clone())).collect();
            let raw_box = lower_array_literal(ctx, &raw_exprs)?;
            let cooked_box = template_group.reread_emitted(ctx, cooked_root);
            let blk = ctx.block();
            let cooked_handle = unbox_to_i64(blk, &cooked_box);
            let raw_handle = unbox_to_i64(blk, &raw_box);
            let _ = site_id;
            // The site's template object lives in a zero-initialized word of
            // the image's own writable data (thread-local when the program
            // starts workers): an image restore resets it, and the runtime
            // keeps no map ([[TemplateMap]] is per realm).
            let site_word = super::emit_template_site_word(ctx);
            let blk = ctx.block();
            let registered = blk.call(
                I64,
                "js_tagged_template_get_or_init",
                &[(PTR, &site_word), (I64, &cooked_handle), (I64, &raw_handle)],
            );
            let boxed = nanbox_pointer_inline(blk, &registered);
            template_group.release(ctx);
            Ok(boxed)
        }

        // `strings.raw` — look up the registered raw-strings array for a
        // tagged-template receiver. Non-tagged receivers naturally miss
        // the side table and the helper returns 0 which we surface as
        // TAG_UNDEFINED (matches the JS semantics `[].raw === undefined`).
        Expr::TemplateRaw(obj) => {
            let obj_box = lower_expr(ctx, obj)?;
            let blk = ctx.block();
            let obj_handle = unbox_cell_or_zero(blk, &obj_box);
            let raw_handle = blk.call(I64, "js_template_raw", &[(I64, &obj_handle)]);
            // If the side-table missed (raw_handle == 0), return undefined;
            // otherwise NaN-box as a pointer.
            let is_zero = blk.icmp_eq(I64, &raw_handle, "0");
            let ptr_boxed = nanbox_pointer_inline(ctx.block(), &raw_handle);
            let ptr_bits = ctx.block().bitcast_double_to_i64(&ptr_boxed);
            let selected = ctx.block().select(
                I1,
                &is_zero,
                I64,
                crate::nanbox::TAG_UNDEFINED_I64,
                &ptr_bits,
            );
            Ok(ctx.block().bitcast_i64_to_double(&selected))
        }
        Expr::ArrayFromMapped {
            iterable,
            map_fn,
            this_arg,
        } => {
            // #2773: `js_array_from_mapped` throws for nullish sources, validates
            // mapFn callability, calls mapFn(value, index) and binds the optional
            // thisArg. All three args are passed raw NaN-boxed (DOUBLE).
            let mut operands: Vec<&Expr> = vec![iterable, map_fn];
            if let Some(t) = this_arg {
                operands.push(t);
            }
            rooting::with_operands_rooted(ctx, &operands, |ctx, vals| {
                let this_box = vals.get(2).cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                let blk = ctx.block();
                let mapped = blk.call(
                    I64,
                    "js_array_from_mapped",
                    &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1]), (DOUBLE, &this_box)],
                );
                Ok(nanbox_pointer_inline(blk, &mapped))
            })
        }
        Expr::Uint8ArrayFrom(iter) => {
            // #2774: materialize the source into a real Uint8Array (kind 1) so
            // `Uint8Array.from(...)` / `Uint8Array.of(...)` produce typed arrays
            // (with Uint8 truncation), not plain Arrays. Source nullish-throwing
            // + materialization is reused from `js_array_from_value`.
            let iter_box = lower_expr(ctx, iter)?;
            let blk = ctx.block();
            let arr = blk.call(I64, "js_array_from_value", &[(DOUBLE, &iter_box)]);
            // Perry represents `Uint8Array` as a buffer-backed object
            // (`BufferHeader`, see buffer/from.rs), NOT the generic
            // `TypedArrayHeader` kind-1 produced by
            // `js_typed_array_new_from_array`. `new Uint8Array([...])` already
            // builds the buffer form; routing `Uint8Array.of/from` through the
            // same `js_uint8array_from_array` keeps the representation
            // consistent so element reads (`u[i]`) go through the registered
            // buffer path instead of mis-reading a TypedArrayHeader as a plain
            // array (issue #871: of/from produced garbage bytes).
            let ta = blk.call(I64, "js_uint8array_from_array", &[(I64, &arr)]);
            Ok(nanbox_pointer_inline(blk, &ta))
        }

        // -------- Object.values / Object.entries --------
        Expr::ObjectValues(obj) => {
            let obj_box = lower_expr(ctx, obj)?;
            let blk = ctx.block();
            // Tagged value so a string/primitive receiver is handled safely.
            let arr_handle = blk.call(I64, "js_object_values_value", &[(DOUBLE, &obj_box)]);
            Ok(nanbox_pointer_inline(blk, &arr_handle))
        }
        Expr::ObjectEntries(obj) => {
            let obj_box = lower_expr(ctx, obj)?;
            let blk = ctx.block();
            let arr_handle = blk.call(I64, "js_object_entries_value", &[(DOUBLE, &obj_box)]);
            Ok(nanbox_pointer_inline(blk, &arr_handle))
        }

        // -------- path.join(a, b, ...) / path.win32.join(a, b, ...) -> string --------
        Expr::PathJoin(args) | Expr::PathWin32Join(args) => {
            let entry = if matches!(expr, Expr::PathJoin(_)) {
                "js_path_join_values"
            } else {
                "js_path_win32_join_values"
            };
            let operands: Vec<&Expr> = args.iter().collect();
            lower_path_values_call(ctx, entry, &operands)
        }

        // -------- path.resolve(a, b, ...) / path.win32.resolve(a, b, ...) -> string --------
        // `PathResolve` over a left-leaning `PathResolveJoin` chain is one
        // call over all the arguments: the runtime reads them last to first
        // and stops at the one that roots the path.
        Expr::PathResolve(_)
        | Expr::PathResolveJoin(..)
        | Expr::PathWin32 {
            method: perry_hir::PathWin32Method::Resolve | perry_hir::PathWin32Method::ResolveJoin,
            ..
        } => {
            let entry = if matches!(expr, Expr::PathWin32 { .. }) {
                "js_path_win32_resolve_values"
            } else {
                "js_path_resolve_values"
            };
            let mut operands = Vec::new();
            path_resolve_operands(expr, &mut operands);
            lower_path_values_call(ctx, entry, &operands)
        }

        // -------- path.win32.<method>(...) (issue #1162) --------
        // One arm covers every win32 sub-namespace method other than
        // `.join` (above), `.sep`, and `.delimiter` (string literals
        // folded at lowering time). Dispatch on `method` to the matching
        // js_path_win32_* runtime function.
        Expr::PathWin32 { method, args } => {
            use perry_hir::PathWin32Method;
            // Lower all args up front into NaN-boxed JSValue locals. #7615
            // slice 2: each was live across the ones after it, and the
            // two-operand methods unbox both to raw `StringHeader*` below.
            let operands: Vec<&Expr> = args.iter().collect();
            rooting::with_operands_rooted(ctx, &operands, |ctx, lowered| {
                match method {
                    PathWin32Method::ToNamespacedPath => {
                        let blk = ctx.block();
                        Ok(blk.call(
                            DOUBLE,
                            "js_path_win32_to_namespaced_path_value",
                            &[(DOUBLE, &lowered[0])],
                        ))
                    }
                    PathWin32Method::Dirname
                    | PathWin32Method::Basename
                    | PathWin32Method::Extname
                    | PathWin32Method::Normalize => {
                        let fn_name = match method {
                            PathWin32Method::Dirname => "js_path_win32_dirname",
                            PathWin32Method::Basename => "js_path_win32_basename",
                            PathWin32Method::Extname => "js_path_win32_extname",
                            PathWin32Method::Normalize => "js_path_win32_normalize",
                            _ => unreachable!(),
                        };
                        let blk = ctx.block();
                        // #7621: `js_path_arg_header`, not `unbox_to_i64` — the
                        // plain mask hands an SSO string's inline CHARACTERS to
                        // a `*StringHeader` consumer. It is emitted INSIDE the
                        // rooted region, and needs no window of its own: the
                        // materialising call is immediately followed by its
                        // consumer with nothing between them, and the helper
                        // only allocates — it cannot re-enter user code or
                        // enumerate an object, so per #7198 it cannot initiate a
                        // moving collection and `with_operands_rooted_across_call`
                        // would be pure cost here.
                        let h = blk.call(I64, "js_path_arg_header", &[(DOUBLE, &lowered[0])]);
                        let result = blk.call(I64, fn_name, &[(I64, &h)]);
                        Ok(nanbox_string_inline(blk, &result))
                    }
                    PathWin32Method::Relative => {
                        // #2995: validate both operands are strings (throwing
                        // ERR_INVALID_ARG_TYPE on a non-string) before computing
                        // the relative path. Pass the NaN-boxed doubles so the
                        // runtime can inspect their type.
                        let blk = ctx.block();
                        let result = blk.call(
                            I64,
                            "js_path_win32_relative_checked",
                            &[(DOUBLE, &lowered[0]), (DOUBLE, &lowered[1])],
                        );
                        Ok(nanbox_string_inline(blk, &result))
                    }
                    PathWin32Method::Resolve | PathWin32Method::ResolveJoin => {
                        unreachable!("lowered by the path.win32.resolve arm above")
                    }
                    PathWin32Method::BasenameExt => {
                        // #7621: two-operand methods hand BOTH operands to the
                        // runtime NaN-boxed, so this arm emits no unbox at all
                        // — see `lower_path_values_call` for why that is
                        // stronger than protecting the window here.
                        let blk = ctx.block();
                        let result = blk.call(
                            I64,
                            "js_path_win32_basename_ext_value",
                            &[(DOUBLE, &lowered[0]), (DOUBLE, &lowered[1])],
                        );
                        Ok(nanbox_string_inline(blk, &result))
                    }
                    PathWin32Method::IsAbsolute => {
                        let blk = ctx.block();
                        // #7621: SSO-safe unbox — see the Dirname arm above.
                        let h = blk.call(I64, "js_path_arg_header", &[(DOUBLE, &lowered[0])]);
                        let i32_v = blk.call(I32, "js_path_win32_is_absolute", &[(I64, &h)]);
                        Ok(i32_bool_to_nanbox(blk, &i32_v))
                    }
                    PathWin32Method::MatchesGlob => {
                        let blk = ctx.block();
                        // #7621: NaN-boxed pair, no unbox here.
                        let i32_v = blk.call(
                            I32,
                            "js_path_win32_matches_glob_value",
                            &[(DOUBLE, &lowered[0]), (DOUBLE, &lowered[1])],
                        );
                        Ok(i32_bool_to_nanbox(blk, &i32_v))
                    }
                    PathWin32Method::Parse => {
                        let blk = ctx.block();
                        // #7621: SSO-safe unbox. Before this,
                        // `path.win32.parse(shortComputed).base` was silently ""
                        // rather than a throw.
                        let h = blk.call(I64, "js_path_arg_header", &[(DOUBLE, &lowered[0])]);
                        let result = blk.call(I64, "js_path_win32_parse", &[(I64, &h)]);
                        Ok(nanbox_pointer_inline(blk, &result))
                    }
                    PathWin32Method::Format => {
                        // js_path_win32_format takes a NaN-boxed double (object handle).
                        let obj_box = lowered[0].clone();
                        let blk = ctx.block();
                        let result = blk.call(I64, "js_path_win32_format", &[(DOUBLE, &obj_box)]);
                        Ok(nanbox_string_inline(blk, &result))
                    }
                }
            })
        }

        // -------- queueMicrotask(fn) stub --------
        Expr::QueueMicrotask(cb) => {
            let cb_box = lower_expr(ctx, cb)?;
            let blk = ctx.block();
            let cb_handle = blk.call(
                I64,
                "js_timer_validate_callback",
                &[(DOUBLE, &cb_box), (I32, "-1")],
            );
            blk.call_void("js_queue_microtask", &[(I64, &cb_handle)]);
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
        }

        // -------- process.nextTick(fn, ...args) --------
        // Trailing args are forwarded to the callback when the tick fires
        // (#1351). Pack them into a stack buffer of doubles and hand off to
        // the varargs runtime entry; the no-args form goes through the
        // simpler `js_queue_next_tick` to avoid the alloca cost.
        Expr::ProcessNextTick { callback, args } => {
            if args.is_empty() {
                let cb_box = lower_expr(ctx, callback)?;
                let blk = ctx.block();
                // #3046: validate the callback (non-callable → Node's
                // `ERR_INVALID_ARG_TYPE` "callback" message) before queueing.
                // `js_timer_validate_callback` always reports the "callback"
                // argument name and returns the closure handle; idx 3 selects
                // its generic-callback wording branch.
                let cb_handle = blk.call(
                    I64,
                    "js_timer_validate_callback",
                    &[(DOUBLE, &cb_box), (I32, "3")],
                );
                blk.call_void("js_queue_next_tick", &[(I64, &cb_handle)]);
                return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
            }
            // #7210: the callback and every trailing argument go through
            // `lower_exprs_rooted` together. Two windows closed at once — the
            // callback register, held across every argument's `lower_expr`, and
            // the staging buffer, in which argument *i* has no root at all
            // while argument *i+1* is lowered. See `lower_call/extern_func.rs`'s
            // `setTimeout` arm for the full argument.
            let n = args.len();
            let mut arg_refs: Vec<&Expr> = Vec::with_capacity(n + 1);
            arg_refs.push(callback);
            arg_refs.extend(args.iter());
            rooting::with_operands_rooted(ctx, &arg_refs, |ctx, vals| {
                let cb_box = vals[0].clone();
                let buf = ctx.func.alloca_entry_array(DOUBLE, n);
                for (i, v) in vals.iter().skip(1).enumerate() {
                    let blk = ctx.block();
                    let slot = blk.gep(DOUBLE, &buf, &[(I64, &format!("{}", i))]);
                    blk.store(DOUBLE, v, &slot);
                }
                let ptr_reg = ctx.block().next_reg();
                ctx.block().emit_raw(format!(
                    "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
                    ptr_reg, n, buf
                ));
                let blk = ctx.block();
                // #3046: same callback validation on the trailing-args path.
                let cb_handle = blk.call(
                    I64,
                    "js_timer_validate_callback",
                    &[(DOUBLE, &cb_box), (I32, "3")],
                );
                blk.call_void(
                    "js_queue_next_tick_args",
                    &[(I64, &cb_handle), (PTR, &ptr_reg), (I32, &n.to_string())],
                );
                Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
            })
        }

        // -------- GlobalGet stub --------
        // Most uses of GlobalGet are inside `PropertyGet { GlobalGet, ... }`
        // which is handled separately. Bare GlobalGet (e.g. passing
        // `console` as a value) returns a sentinel.
        Expr::GlobalGet(_) => Ok(double_literal(0.0)),

        // -------- path.dirname / path.relative --------
        Expr::PathDirname(p) => {
            let p_box = lower_expr(ctx, p)?;
            let blk = ctx.block();
            // #7621: SSO-safe unbox (see path/value_args.rs).
            let p_handle = blk.call(I64, "js_path_arg_header", &[(DOUBLE, &p_box)]);
            let result = blk.call(I64, "js_path_dirname", &[(I64, &p_handle)]);
            Ok(nanbox_string_inline(blk, &result))
        }
        Expr::PathRelative(from, to) => {
            // #2995: validate both operands are strings before computing the
            // relative path. The checked entry point inspects the NaN-boxed
            // doubles and throws ERR_INVALID_ARG_TYPE for non-strings.
            rooting::with_operands_rooted(ctx, &[from, to], |ctx, vals| {
                let blk = ctx.block();
                let result = blk.call(
                    I64,
                    "js_path_relative_checked",
                    &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1])],
                );
                Ok(nanbox_string_inline(blk, &result))
            })
        }

        // -------- arr.includes(value) -> boolean --------
        Expr::ArrayIncludes {
            array,
            value,
            from_index,
        } => {
            let mut operands: Vec<&Expr> = vec![array, value];
            if let Some(fi) = from_index {
                operands.push(fi);
            }
            rooting::with_operands_rooted(ctx, &operands, |ctx, vals| {
                let v = vals[1].clone();
                // #2804: optional fromIndex. has_from=1 + lowered index when
                // present; otherwise has_from=0 with a placeholder DOUBLE (`v`).
                let (from_box, has_from) = match vals.get(2) {
                    Some(fi) => (fi.clone(), "1"),
                    None => (v.clone(), "0"),
                };
                let blk = ctx.block();
                let arr_handle = unbox_cell_or_zero(blk, &vals[0]);
                // Use `js_array_includes_jsvalue` which does deep-value
                // equality (string content, not pointer identity). The
                // `*_f64` variant compares raw f64 bits which fails for
                // strings created at different sites.
                let i32_v = blk.call(
                    I32,
                    "js_array_includes_jsvalue",
                    &[
                        (I64, &arr_handle),
                        (DOUBLE, &v),
                        (DOUBLE, &from_box),
                        (I32, has_from),
                    ],
                );
                // Convert i32 boolean to NaN-tagged TAG_TRUE/FALSE so
                // console.log prints "true"/"false".
                let bit = blk.icmp_ne(I32, &i32_v, "0");
                let tagged = blk.select(
                    crate::types::I1,
                    &bit,
                    I64,
                    crate::nanbox::TAG_TRUE_I64,
                    crate::nanbox::TAG_FALSE_I64,
                );
                Ok(blk.bitcast_i64_to_double(&tagged))
            })
        }

        // -------- arr.splice(start, deleteCount?, ...items) --------
        // Real call to js_array_splice. The runtime returns the
        // deleted elements; the modified array is written to an
        // out-parameter pointer.
        Expr::ArraySplice {
            array_id,
            start,
            delete_count,
            items,
        } => {
            // #7615 slice 2: the array, the start index, the delete count and
            // every inserted item were each live in a register across the
            // lowering of the ones after them.
            let array_get = Expr::LocalGet(*array_id);
            let mut operands: Vec<&Expr> = vec![&array_get, start];
            let has_count = delete_count.is_some();
            if let Some(d) = delete_count {
                operands.push(d);
            }
            operands.extend(items.iter());
            rooting::with_operands_rooted(ctx, &operands, |ctx, vals| {
                let arr_box = vals[0].clone();
                let start_d = vals[1].clone();
                let items_at = if has_count { 3 } else { 2 };
                let count_d = if has_count {
                    vals[2].clone()
                } else {
                    "2147483647.0".to_string()
                };
                let item_vals: Vec<String> = vals[items_at..].to_vec();

                // Scratch out-parameter slot receiving the modified-array
                // handle from js_array_splice. #10463: an entry-block alloca —
                // `blk.alloca` in the current block grew the stack on every
                // loop iteration, as did the item buffer below.
                let out_slot = ctx.func.alloca_entry(I64);
                let blk = ctx.block();
                blk.store(I64, "0", &out_slot);
                // The runtime converts both operands (clamped: `fptosi` of an
                // infinite index is poison, test262 splice/S15.4.4.12_A2.1_T3),
                // with the array, the count and the items rooted.

                // A stack buffer of [N x double] holding the items (null/0
                // when there are none).
                let (items_ptr, items_count_str) = lower_js_args_array(ctx, &item_vals);

                // The call returns the DELETED elements and reports the array's
                // head in *out_arr. An operand or its `valueOf` may have
                // assigned the variable, so the head goes back to it only
                // while it still holds the array the call worked on.
                let mut deleted_handle = String::new();
                crate::lower_array_method::emit_mutator_with_writeback(
                    ctx,
                    &array_get,
                    &arr_box,
                    |ctx| {
                        let blk = ctx.block();
                        deleted_handle = blk.call(
                            I64,
                            "js_array_splice_values",
                            &[
                                (DOUBLE, &arr_box),
                                (DOUBLE, &start_d),
                                (DOUBLE, &count_d),
                                (PTR, &items_ptr),
                                (I32, &items_count_str),
                                (PTR, &out_slot),
                            ],
                        );
                        let modified_handle = blk.load(I64, &out_slot);
                        nanbox_pointer_inline(blk, &modified_handle)
                    },
                )?;
                // Return the deleted array (NaN-boxed) as the splice
                // expression's value.
                Ok(nanbox_pointer_inline(ctx.block(), &deleted_handle))
            })
        }

        // -------- ObjectFromEntries (passes through to runtime) --------
        Expr::ObjectFromEntries(arr) => {
            let v = lower_expr(ctx, arr)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_object_from_entries", &[(DOUBLE, &v)]))
        }

        // -------- Object.groupBy(items, keyFn) --------
        // Routes through `js_object_group_by(items_value, callback)`.
        // Both args are NaN-boxed f64; the runtime validates iterability and
        // callback callability (TypeError on failure) per Node semantics.
        Expr::ObjectGroupBy { items, key_fn } => {
            rooting::with_operands_rooted(ctx, &[items, key_fn], |ctx, vals| {
                let blk = ctx.block();
                Ok(blk.call(
                    DOUBLE,
                    "js_object_group_by",
                    &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1])],
                ))
            })
        }

        // -------- Map.groupBy(items, keyFn) --------
        // Routes through `js_map_group_by(items_value, callback)` — returns a
        // Map keyed by callback results without string coercion.
        Expr::MapGroupBy { items, key_fn } => {
            rooting::with_operands_rooted(ctx, &[items, key_fn], |ctx, vals| {
                let blk = ctx.block();
                Ok(blk.call(
                    DOUBLE,
                    "js_map_group_by",
                    &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1])],
                ))
            })
        }

        // -------- string.match(regex) --------
        Expr::StringMatch { string, regex } => {
            rooting::with_operands_rooted(ctx, &[string, regex], |ctx, vals| {
                Ok(ctx.block().call(
                    DOUBLE,
                    "js_string_match_js",
                    &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1])],
                ))
            })
        }

        // -------- string.matchAll(pattern) --------
        // A custom Symbol.matchAll may return any JavaScript value.
        Expr::StringMatchAll { string, regex } => {
            rooting::with_operands_rooted(ctx, &[string, regex], |ctx, vals| {
                Ok(ctx.block().call(
                    DOUBLE,
                    "js_string_match_all_js",
                    &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1])],
                ))
            })
        }

        // -------- obj.field++ / obj.field-- / a[i]++ (member updates) --------
        // Moved to `expr/member_update.rs` in #7628 to keep this file under
        // the 2000-line cap; the arms are verbatim.
        Expr::PropertyUpdate { .. } | Expr::IndexUpdate { .. } => {
            super::member_update::lower(ctx, expr)
        }

        // -------- path.basename --------
        Expr::PathBasename(p) => {
            let p_box = lower_expr(ctx, p)?;
            let blk = ctx.block();
            // #7621: SSO-safe unbox (see path/value_args.rs).
            let p_handle = blk.call(I64, "js_path_arg_header", &[(DOUBLE, &p_box)]);
            let result = blk.call(I64, "js_path_basename", &[(I64, &p_handle)]);
            Ok(nanbox_string_inline(blk, &result))
        }
        Expr::PathBasenameExt(p, ext) => {
            // path.basename(path, ext) — strips trailing `ext` suffix.
            // #7621: the runtime entry takes both operands NaN-boxed and
            // unboxes them under a root, so this arm emits no unbox — see
            // `lower_path_values_call`.
            rooting::with_operands_rooted(ctx, &[p, ext], |ctx, vals| {
                let blk = ctx.block();
                let result = blk.call(
                    I64,
                    "js_path_basename_ext_value",
                    &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1])],
                );
                Ok(nanbox_string_inline(blk, &result))
            })
        }
        Expr::PathParse(p) => {
            // path.parse(p) -> object with { dir, base, ext, name, root }
            let p_box = lower_expr(ctx, p)?;
            let blk = ctx.block();
            // #7621: SSO-safe unbox (see path/value_args.rs). Before this,
            // `path.parse(shortComputed).base` was silently "" rather than a
            // throw, because js_path_parse defaults an unreadable header.
            let p_handle = blk.call(I64, "js_path_arg_header", &[(DOUBLE, &p_box)]);
            let result = blk.call(I64, "js_path_parse", &[(I64, &p_handle)]);
            Ok(nanbox_pointer_inline(blk, &result))
        }

        // -------- JSON.parse --------
        // js_json_parse returns JSValue (u64 / i64) not f64.
        // Bitcast from i64 to double to stay in the NaN-boxed f64 ABI.
        Expr::JsonParse(text) => {
            let s_box = lower_expr(ctx, text)?;
            let blk = ctx.block();
            // ECMA-262 JSON.parse step 1: jsonText = ? ToString(text). So
            // `JSON.parse(null)` → "null" → null, `JSON.parse(123)` → "123" →
            // 123, and a Symbol arg throws TypeError. `js_json_text_to_string`
            // is ToString (throwing on symbols) and returns a real heap
            // `*StringHeader` (identity for heap strings, materializes SSO to
            // the heap), so it also fixes the #214 SIGSEGV that a bare
            // `unbox_to_i64` of an SSO short-string caused.
            let s_handle = blk.call(I64, "js_json_text_to_string", &[(DOUBLE, &s_box)]);
            crate::stmt::walk_end::collects_first(ctx);
            let blk = ctx.block();
            let result_i64 = blk.call(I64, "js_json_parse", &[(I64, &s_handle)]);
            Ok(blk.bitcast_i64_to_double(&result_i64))
        }
        // -------- JSON.rawJSON / JSON.isRawJSON (#2900) --------
        // Both runtime helpers take and return a NaN-boxed f64, so the text /
        // value operand passes straight through.
        Expr::JsonRawJson(text) => {
            let s_box = lower_expr(ctx, text)?;
            let blk = ctx.block();
            Ok(blk.call(DOUBLE, "js_json_raw_json", &[(DOUBLE, &s_box)]))
        }
        Expr::JsonIsRawJson(value) => {
            let v_box = lower_expr(ctx, value)?;
            let blk = ctx.block();
            Ok(blk.call(DOUBLE, "js_json_is_raw_json", &[(DOUBLE, &v_box)]))
        }
        // Issue #179 typed-parse, Step 1b: when `<T>` is
        // `Array<Object{fields}>`, emit a packed-keys rodata constant
        // and route through `js_json_parse_typed_array`. Any other
        // shape (or unresolved Named type) falls through to the
        // generic `js_json_parse`. Runtime semantics identical either
        // way — the typed variant is a pure perf specialization.
        Expr::JsonParseTyped {
            text,
            ty,
            ordered_keys,
        } => {
            let packed = extract_array_of_object_shape(ty, ordered_keys.as_deref());
            let s_box = lower_expr(ctx, text)?;
            let blk = ctx.block();
            // Same SSO-materialization fix as the generic JSON.parse arm above:
            // a raw unbox would pass SSO inline bytes as a StringHeader pointer.
            let s_handle = blk.call(I64, "js_get_string_pointer_unified", &[(DOUBLE, &s_box)]);
            let result_i64 = match packed {
                Some((packed_bytes, field_count)) if field_count > 0 => {
                    // Emit a per-call-site rodata constant. The IR
                    // byte-escape format matches what
                    // `add_named_string_constant` produces elsewhere.
                    let idx = ctx.next_site();
                    let gname = ctx.site_global("perry_typed_parse_keys_", idx);
                    let bytes_len = packed_bytes.len();
                    let mut lit = String::with_capacity(bytes_len + 8);
                    lit.push('c');
                    lit.push('"');
                    for &b in &packed_bytes {
                        if (32..127).contains(&b) && b != b'"' && b != b'\\' {
                            lit.push(b as char);
                        } else {
                            lit.push('\\');
                            lit.push_str(&format!("{:02X}", b));
                        }
                    }
                    lit.push('"');
                    ctx.typed_parse_rodata.push(format!(
                        "@{} = private unnamed_addr constant [{} x i8] {}",
                        gname, bytes_len, lit
                    ));
                    // Convert `ptr @global` to i64 so it matches the
                    // runtime fn's ABI (which takes `i64` for the
                    // packed-keys pointer — same convention as other
                    // runtime calls).
                    let blk = ctx.block();
                    let ptr_reg = blk.fresh_reg();
                    blk.emit_raw(format!("{} = ptrtoint ptr @{} to i64", ptr_reg, gname));
                    let len_lit = format!("{}", bytes_len);
                    let fc_lit = format!("{}", field_count);
                    crate::stmt::walk_end::collects_first(ctx);
                    ctx.block().call(
                        I64,
                        "js_json_parse_typed_array",
                        &[
                            (I64, &s_handle),
                            (I64, &ptr_reg),
                            (I32, &len_lit),
                            (I32, &fc_lit),
                        ],
                    )
                }
                _ => {
                    // Fall through to generic parse for unhandled shapes.
                    crate::stmt::walk_end::collects_first(ctx);
                    ctx.block().call(I64, "js_json_parse", &[(I64, &s_handle)])
                }
            };
            let blk = ctx.block();
            Ok(blk.bitcast_i64_to_double(&result_i64))
        }
        Expr::JsonParseReviver { text, reviver } => {
            rooting::with_operands_rooted(ctx, &[text, reviver], |ctx, vals| {
                let blk = ctx.block();
                // #11519: the text may be an inline SSO string (`"12"`).
                let s_handle = crate::expr::unbox_ffi_str_arg(blk, &vals[0]);
                // By the tag alone: a Number reviver is no function.
                let r_handle = crate::expr::unbox_pointer_or_null(blk, &vals[1]);
                let result_i64 = blk.call(
                    I64,
                    "js_json_parse_with_reviver",
                    &[(I64, &s_handle), (I64, &r_handle)],
                );
                Ok(blk.bitcast_i64_to_double(&result_i64))
            })
        }
        Expr::JsonParseWithReviver(text, reviver) => {
            rooting::with_operands_rooted(ctx, &[text, reviver], |ctx, vals| {
                let blk = ctx.block();
                // #11519: the text may be an inline SSO string (`"12"`).
                let s_handle = crate::expr::unbox_ffi_str_arg(blk, &vals[0]);
                // By the tag alone: a Number reviver is no function.
                let r_handle = crate::expr::unbox_pointer_or_null(blk, &vals[1]);
                let result_i64 = blk.call(
                    I64,
                    "js_json_parse_with_reviver",
                    &[(I64, &s_handle), (I64, &r_handle)],
                );
                Ok(blk.bitcast_i64_to_double(&result_i64))
            })
        }

        // -------- new Date() / new Date(ts) / new Date(year, month, ...) --------
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}
