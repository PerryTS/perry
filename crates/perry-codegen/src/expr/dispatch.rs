//! Issue #1098: extracted `lower_expr` dispatch table + `lower_math_operand`.
//!
//! Pure mechanical move out of `expr/mod.rs`. These `pub(crate)` free
//! functions are re-exported from the trunk so existing
//! `crate::expr::X` call paths resolve unchanged. The per-variant arm
//! bodies live in their own sibling modules (declared in the trunk); this
//! file only holds the outer dispatch `match`.
use super::*;

use anyhow::{bail, Result};
use perry_hir::Expr;

use crate::native_value::MaterializationReason;
use crate::type_analysis::is_numeric_expr;
use crate::types::DOUBLE;

/// Lower an expression to a raw LLVM `double` value. Returns the string form
/// of the value (either a `%rN` register or a literal like `42.0`).
///
/// Issue #1098: split into per-chunk sibling modules. The outer match
/// here is a dispatch table; each module's `lower(ctx, expr)` contains the
/// original arm bodies verbatim.
pub(crate) fn lower_expr(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    if let Some(hidden) = super::ta_resolve::sabotaged_read(ctx, expr) {
        return Ok(hidden);
    }
    // Hoisted byte-access proofs are dirtied by every executed call at the
    // call-emission choke point and revalidated at their next use; no
    // expression boundary refreshes them.
    let _fallback = crate::fallback_diag::enter_expr(ctx, expr);
    let _consumed = crate::facts_consumed::enter(expr, &ctx.func.name);
    crate::verify_facts::dead_site(ctx, expr);
    crate::verify_facts::zero_sign::witness(ctx, expr);
    let _absorb = crate::verify_facts::zero_sign::enter(ctx, expr);
    // What the expression does to the receiver run in flight.
    let run = crate::expr::layout_read::run_transparency(expr);
    crate::expr::layout_read::run_enter(ctx, &run);
    // SNAP census frame: `expr` is the current node for the extent of its
    // own lowering, restored on every return (`expr/snap_env_site.rs`).
    let snap_frame = super::snap_env_site::enter(ctx, expr);
    // FRAMECL check mode: frame-fated closure arguments die after the call.
    let frame_watch = crate::verify_facts::life::watch_frame_args(ctx, expr);
    let enclosing_callee_text = ctx.strings.replace_pending_callee_text(None);
    let value_used = !ctx.discard_this_expr;
    let value = lower_expr_inner(ctx, expr);
    ctx.strings
        .replace_pending_callee_text(enclosing_callee_text);
    ctx.snap_lowering = snap_frame;
    let value = crate::verify_facts::life::end_call(ctx, frame_watch, value?)?;
    crate::verify_facts::value_kinds(ctx, expr, &value, value_used);
    crate::verify_facts::life::birth_lowered(ctx, expr, &value);
    crate::verify_facts::life_measure::birth(ctx, expr, &value);
    crate::expr::layout_read::run_exit(ctx, &run);
    super::proto_key_guard::after_lower(ctx, expr, &value);
    if let Some(desc) = crate::layout_desc::array_families::birth_layout(expr) {
        Ok(ctx.block().call(
            DOUBLE,
            "perry_array_attach_layout",
            &[(DOUBLE, &value), (crate::types::PTR, &format!("@{desc}"))],
        ))
    } else {
        Ok(value)
    }
}

fn lower_expr_inner(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    crate::lower_call::check_stored_this(ctx, expr);
    // #7590: TAKE the "this expression's value is discarded" flag before doing
    // anything else. `lower_stmt` set it for the statement's own expression;
    // taking it here means every operand lowered below reads `false`, so a
    // consumed store (`sink(buf[0] = 5);`) is never mistaken for a discarded
    // one. Handlers that care receive it as an argument, because they consult
    // it after lowering their operands — by which point the field is gone.
    let value_discarded = std::mem::take(&mut ctx.discard_this_expr);
    // R-INT-OR-MISS: a write of a local with a pair, a node over one.
    if let Some(v) = super::int_or_miss::try_lower_expr(ctx, expr)? {
        return Ok(v);
    }
    // R-STDOUT-WRITE-UNBORN: `process.stdout.on(e, f);` registers without
    // reading the stream, whose value is the only thing that read births.
    if value_discarded {
        if let Expr::ProcessStdoutOn { event, handler } = expr {
            return super::misc_methods::lower_process_stdout_on(ctx, event, handler, true);
        }
    }
    // #9856: under `--debug-symbols`, record this expression's source line
    // for the DWARF line table (`crate::debug_info`). No-op otherwise.
    crate::debug_info::mark_expr_location(ctx, expr);
    // #10943: a receiver the call-site guard already materialised is RE-READ,
    // never re-evaluated. The guard needs the receiver's value before it
    // branches, and the lowering below it is handed the same expression — so
    // without this, `make().get(k)` would call `make()` twice.
    if let Some(value) =
        crate::rooting::materialized_receiver_reread(ctx, expr as *const Expr as usize)
    {
        return Ok(value);
    }
    // I32 at rest (PR C): a site of a key some class stores in an I32 lane is
    // decided before every other tier (`rest_fields`).
    if let Some(value) = crate::try_lower!(ctx, super::rest_fields::try_lower(ctx, expr))? {
        return Ok(value);
    }
    // #10943: HIR folds a builtin method call on a proven receiver into a
    // dedicated node that lowers straight to the native helper, below the
    // chain guard entirely. An own property still beats the builtin, so the
    // same diamond is applied here, at the one place every folded node
    // passes through.
    // VR-3b: a record result of a typed call is bound to its
    // lanes (`record_sig`).
    if let Some(value) = crate::codegen::record_sig::try_fold_bound_agg(ctx, expr) {
        return Ok(value);
    }
    if let Some(value) = crate::try_lower!(
        ctx,
        crate::codegen::record_sig::try_lower_agg_set(ctx, expr)
    )? {
        return Ok(value);
    }
    // The base of a member reference the HIR folded by static type: `undefined`
    // and `null` throw before the node lowers (`member_base`).
    if let Some(value) = crate::try_lower!(
        ctx,
        super::member_base::try_lower(ctx, expr, value_discarded)
    )? {
        return Ok(value);
    }
    if let Some(value) =
        crate::try_lower!(ctx, super::folded_builtin_override::try_lower(ctx, expr))?
    {
        return Ok(value);
    }
    if let Some(value) = crate::try_lower!(ctx, super::suffix_cursor::try_lower(ctx, expr))? {
        return Ok(value);
    }
    if let Some(value) = crate::try_lower!(ctx, super::literal_descriptor::try_lower(ctx, expr))? {
        return Ok(value);
    }
    // BIGINT64: a BigInt that fits 64 bits is computed in a register.
    let lowered = match super::bigint64::try_lower_value(ctx, expr)? {
        Some(lowered) => Some(lowered),
        None => lower_expr_value(ctx, expr)?,
    };
    if let Some(lowered) = lowered {
        if ctx.discard_expr_value {
            return Ok(materialize_js_value_without_record(ctx, lowered));
        }
        return Ok(materialize_js_value(
            ctx,
            lowered,
            MaterializationReason::RuntimeApi,
        ));
    }
    match expr {
        Expr::Integer(..)
        | Expr::Number(..)
        | Expr::Bool(..)
        | Expr::Undefined
        | Expr::Null
        | Expr::Void(..)
        | Expr::TypeOf(..)
        | Expr::String(..)
        | Expr::WtfString(..)
        | Expr::LocalGet(..)
        | Expr::ScopedTemp { .. }
        | Expr::LocalSet(..)
        | Expr::Update { .. }
        | Expr::DateNow
        | Expr::ArrayIterationPatched => super::literals_vars::lower(ctx, expr, value_discarded),
        Expr::Binary { .. } => super::binary::lower(ctx, expr),
        Expr::Unary { .. } => super::unary::lower(ctx, expr),
        Expr::Compare { left, right, .. } => {
            super::literals_vars::with_compare_operand_read(ctx, left, right, |ctx| {
                super::compare::lower(ctx, expr)
            })
        }
        Expr::Object(..) | Expr::Array(..) | Expr::ArraySpread(..) => {
            super::objects_arrays_lit::lower(ctx, expr)
        }
        Expr::IndexGet { object, index, .. } => super::literals_vars::with_character_read(
            ctx,
            object,
            std::slice::from_ref(index),
            |ctx| super::index_get::lower(ctx, expr),
        ),
        // A split region's output read lowers as the element read it is.
        Expr::RegionOut { object, index } => super::index_get::lower(
            ctx,
            &Expr::IndexGet {
                object: object.clone(),
                index: index.clone(),
                byte_offset: 0,
                byte_end: 0,
                element_offset: 0,
            },
        ),
        Expr::IndexSet { .. } => {
            let strict = ctx.is_strict_fn;
            super::index_set::lower(ctx, expr, value_discarded, strict)
        }
        Expr::PropertySet { .. } => {
            // #9459, twin of the `IndexSet` line above (#9426): `Expr::PropertySet`
            // carries no strictness of its own, so the assignment's `Throw` flag
            // comes from the CONTEXT it is lowered in. Every spelling that reaches
            // this arm -- `o.x += 1`, `for (o.x of it)`, `[o.x] = arr` -- is a
            // `PutValue` on a property reference whose strictness is the enclosing
            // code's (ES2024 SS6.2.5.7). A `PutValueSet` that routes here instead
            // carries the reference's own flag and passes it explicitly
            // (`expr/proxy_reflect.rs`).
            let strict = ctx.is_strict_fn;
            super::property_set::lower(ctx, expr, strict)
        }
        Expr::PropertyGet {
            object, property, ..
        } => match object.as_ref() {
            // `s.length` reads the binding only to measure it: the string
            // cannot escape through a length read (a string's `length` is an
            // own data property, so no getter runs with the string as `this`).
            // Skipping the unique-owner demote for exactly that read keeps an
            // accumulator measured between appends (`linePos = output.length`)
            // on the in-place append path instead of copying the whole
            // accumulator on the next `+=`.
            Expr::LocalGet(id) if property == "length" => {
                // DYNP E13: a for-in keys local's length is the loop's bound,
                // written by its begin call (E13-BOUND).
                if let Some(len) = for_in_bound_slot(ctx, *id) {
                    let n = ctx.block().load(crate::types::I64, &len);
                    return Ok(ctx.block().sitofp(crate::types::I64, &n, DOUBLE));
                }
                let saved = ctx.non_escaping_read_of.replace(*id);
                let result = super::property_get::lower(ctx, expr);
                ctx.non_escaping_read_of = saved;
                result
            }
            Expr::ExternFuncRef { name, .. } if property == "length" => {
                super::literals_vars::with_non_escaping_import(ctx, name, |ctx| {
                    super::property_get::lower(ctx, expr)
                })
            }
            _ => {
                // Object model step 3 (§3.6): inherited data through a known
                // prototype is a read of the known holder.
                if let Some(read) =
                    crate::proto_constants::lower_known_holder_read(ctx, object, property, expr)
                {
                    return read;
                }
                // §3.6: an inherited method through a class family's layout
                // is a read of its holder's slot.
                if let Some(read) =
                    crate::proto_constants::lower_class_holder_read(ctx, object, property, expr)
                {
                    return read;
                }
                // §3.6: an inherited read on an `Object.create(P)` family's
                // object through its chain's carried layouts.
                if let Some(read) = crate::layout_desc::create_families::lower_holder_read(
                    ctx, object, property, expr,
                ) {
                    return read;
                }
                super::property_get::lower(ctx, expr)
            }
        },
        Expr::Conditional { .. } => super::conditional::lower(ctx, expr, value_discarded),
        Expr::ArrayPush { .. } | Expr::ArrayPushSpread { .. } => {
            super::array_push::lower(ctx, expr, value_discarded)
        }
        Expr::Closure { .. } => super::closure::lower(ctx, expr),
        Expr::New { .. } | Expr::NewDynamic { .. } | Expr::NewDynamicSpread { .. } => {
            super::new_dynamic::lower(ctx, expr)
        }
        Expr::LiteralChunks(_) => super::literal_chunks::lower_fill(ctx),
        Expr::LiteralChunkObject => {
            anyhow::bail!("literal chunks: the chunk object outside a chunk call")
        }
        Expr::LiteralSlotInit {
            object,
            slot,
            value,
            ..
        } => super::literal_chunks::lower_slot_init(ctx, object, *slot, value),
        Expr::This | Expr::NewTarget | Expr::SuperCall(..) | Expr::SuperCallSpread(..) => {
            super::this_super_call::lower(ctx, expr)
        }
        Expr::IsNaN(..)
        | Expr::MathPow(..)
        | Expr::MathImul(..)
        | Expr::ErrorNew(..)
        | Expr::ArrayPop(..)
        | Expr::ArrayMap { .. }
        | Expr::MapSet { .. }
        | Expr::MapGet { .. }
        | Expr::MapHas { .. }
        | Expr::MathSqrt(..)
        | Expr::MathFloor(..)
        | Expr::MathCeil(..)
        | Expr::MathRound(..)
        | Expr::MathTrunc(..)
        | Expr::MathSign(..)
        | Expr::MathAbs(..)
        | Expr::MathLog(..)
        | Expr::MathLog2(..)
        | Expr::MathLog10(..)
        | Expr::MathLog1p(..)
        | Expr::MathRandom
        | Expr::WebAssemblyValidate(..)
        | Expr::WebAssemblyCompile(..)
        | Expr::WebAssemblyModuleNew(..)
        | Expr::WebAssemblyModuleExports(..)
        | Expr::WebAssemblyModuleImports(..)
        | Expr::WebAssemblyModuleCustomSections { .. }
        | Expr::WebAssemblyInstantiate { .. }
        | Expr::WebAssemblyCallExport { .. }
        | Expr::JsonStringifyFull(..)
        | Expr::MapNew => super::math_simple::lower(ctx, expr),
        Expr::PrivateLexicalBrand(_)
        | Expr::PrivateLexicalBrandPush(_)
        | Expr::PrivateLexicalBrandPop
        | Expr::ThisProvenClass(_)
        | Expr::Logical { .. }
        | Expr::ArrayFilter { .. }
        | Expr::ArraySome { .. }
        | Expr::ArrayEvery { .. }
        | Expr::ArrayJoin { .. }
        | Expr::MapDelete { .. }
        | Expr::ObjectKeys(..)
        | Expr::ForInKeys(..)
        | Expr::IsFinite(..)
        | Expr::NumberIsFinite(..)
        | Expr::MathMin(..)
        | Expr::MathMinSpread(..)
        | Expr::MathMax(..)
        | Expr::MathMaxSpread(..)
        | Expr::StringCoerce(..)
        | Expr::TemplateStringCoerce(..)
        | Expr::ObjectCoerce(..)
        | Expr::BooleanCoerce(..)
        | Expr::ArraySlice { .. }
        | Expr::ArrayShift(..)
        | Expr::ArrayLikeMethod { .. }
        | Expr::SetNew
        | Expr::In { .. }
        | Expr::PrivateBrandCheck { .. }
        | Expr::PrivateGuard { .. }
        | Expr::ParseInt { .. }
        | Expr::ParseFloat(..)
        | Expr::RegExp { .. }
        | Expr::RegExpDynamic { .. }
        | Expr::ObjectSpread { .. }
        | Expr::ObjectAssign { .. }
        | Expr::SetNewFromArray(..) => {
            super::logical_collections::lower(ctx, expr, value_discarded)
        }
        Expr::StaticMethodCall { .. } => super::static_method::lower(ctx, expr),
        Expr::ClassMethodHome { .. }
        | Expr::SuperMethodCall { .. }
        | Expr::SuperMethodCallSpread { .. }
        | Expr::SuperPropertyGet { .. }
        | Expr::SuperPropertySet { .. }
        | Expr::ObjectSuperPropertyGet { .. }
        | Expr::ObjectSuperPropertySet { .. }
        | Expr::ObjectSuperMethodCall { .. }
        | Expr::FsReadFileBinary(..) => super::super_method::lower(ctx, expr),
        Expr::WithGet { .. }
        | Expr::WithSet { .. }
        | Expr::InstanceOf { .. }
        | Expr::Delete(..)
        | Expr::Sequence(..)
        | Expr::ArrayFrom(..)
        | Expr::ArrayFromArrayLikeHoley(..)
        | Expr::IteratorFrom(..)
        | Expr::TaggedTemplateStrings { .. }
        | Expr::TemplateRaw(..)
        | Expr::ArrayFromMapped { .. }
        | Expr::Uint8ArrayFrom(..)
        | Expr::ObjectValues(..)
        | Expr::ObjectEntries(..)
        | Expr::PathJoin(..)
        | Expr::PathWin32Join(..)
        | Expr::PathResolve(..)
        | Expr::PathResolveJoin(..)
        | Expr::PathWin32 { .. }
        | Expr::QueueMicrotask(..)
        | Expr::ProcessNextTick { .. }
        | Expr::GlobalGet(..)
        | Expr::PathDirname(..)
        | Expr::PathRelative(..)
        | Expr::ArrayIncludes { .. }
        | Expr::ArraySplice { .. }
        | Expr::ObjectFromEntries(..)
        | Expr::ObjectGroupBy { .. }
        | Expr::MapGroupBy { .. }
        | Expr::StringMatch { .. }
        | Expr::StringMatchAll { .. }
        | Expr::PropertyUpdate { .. }
        | Expr::IndexUpdate { .. }
        | Expr::PathBasename(..)
        | Expr::PathBasenameExt(..)
        | Expr::PathParse(..)
        | Expr::JsonParse(..)
        | Expr::JsonRawJson(..)
        | Expr::JsonIsRawJson(..)
        | Expr::JsonParseTyped { .. }
        | Expr::JsonParseReviver { .. }
        | Expr::JsonParseWithReviver(..) => {
            super::instance_misc1::lower(ctx, expr, value_discarded)
        }
        Expr::DateNew(..)
        | Expr::BoxedPrimitiveNew { .. }
        | Expr::ArrayFind { .. }
        | Expr::ArrayFindIndex { .. }
        | Expr::ArrayFindLast { .. }
        | Expr::ArrayFindLastIndex { .. }
        | Expr::ObjectIs(..)
        | Expr::NumberIsInteger(..)
        | Expr::MapClear(..)
        | Expr::MapEntries(..)
        | Expr::MapKeys(..)
        | Expr::MapValues(..)
        | Expr::MapEntryKeyAt { .. }
        | Expr::MapEntryValueAt { .. }
        | Expr::SetValueAt { .. }
        | Expr::SetValues(..)
        | Expr::ObjectIsFrozen(..)
        | Expr::ObjectIsSealed(..)
        | Expr::ObjectIsExtensible(..)
        | Expr::FuncRef(..)
        | Expr::PathExtname(..)
        | Expr::PathSep
        | Expr::PathDelimiter
        | Expr::PathFormat(..)
        | Expr::PathToNamespacedPath(..)
        | Expr::PathMatchesGlob(..)
        | Expr::ProcessVersion
        | Expr::ObjectHasOwn(..)
        | Expr::NumberIsNaN(..)
        | Expr::FsMkdirSync(..)
        | Expr::IteratorToArray(..)
        | Expr::GetIterator(..)
        | Expr::GetAsyncIterator(..)
        | Expr::ForOfToArray(..)
        | Expr::ForAwaitToArray(..)
        | Expr::WeakRefDeref(..)
        | Expr::Uint8ArrayNew(..)
        | Expr::Uint8ArrayLength(..)
        | Expr::Uint8ArrayGet { .. }
        | Expr::Uint8ArraySet { .. }
        | Expr::BufferIndexGet { .. }
        | Expr::BufferIndexSet { .. }
        | Expr::TypedArrayNew { .. }
        | Expr::NativeArenaAlloc(..)
        | Expr::NativeArenaView { .. }
        | Expr::NativePodView { .. }
        | Expr::NativeArenaDispose(..)
        | Expr::ArrayUnshift { .. }
        | Expr::ArrayEntries(..)
        | Expr::ArrayKeys(..)
        | Expr::ArrayValues(..)
        | Expr::ClassRef(..) => super::arrays_finds::lower(ctx, expr, value_discarded),
        Expr::NativeMemoryFillU32 { .. } | Expr::NativeMemoryCopy { .. } => {
            super::native_memory::lower(ctx, expr)
        }
        Expr::CallSpread { .. } => super::call_spread::lower(ctx, expr),
        Expr::MathFround(..)
        | Expr::MathF16round(..)
        | Expr::MapNewFromArray(..)
        | Expr::DateGetTime(..)
        | Expr::DateGetTimezoneOffset(..)
        | Expr::DateUtc(..)
        | Expr::ObjectDefineProperty(..)
        | Expr::PathIsAbsolute(..)
        | Expr::ProcessHrtimeBigint
        | Expr::ProcessHrtime(..)
        | Expr::ProcessTitle
        | Expr::ProcessSetTitle(..)
        | Expr::RegExpExecIndex
        | Expr::CryptoRandomUUID
        | Expr::CryptoRandomUUIDv7
        | Expr::CryptoRandomBytes(..)
        | Expr::CryptoSha256(..)
        | Expr::CryptoMd5(..)
        | Expr::WebCryptoDigest { .. }
        | Expr::WebCryptoImportKey { .. }
        | Expr::WebCryptoExportKey { .. }
        | Expr::WebCryptoSign { .. }
        | Expr::WebCryptoVerify { .. }
        | Expr::WebCryptoDeriveBits { .. }
        | Expr::WebCryptoDeriveKey { .. }
        | Expr::WebCryptoEncrypt { .. }
        | Expr::WebCryptoDecrypt { .. }
        | Expr::WebCryptoGenerateKey { .. }
        | Expr::WebCryptoWrapKey { .. }
        | Expr::WebCryptoUnwrapKey { .. }
        | Expr::CryptoRandomFillSync { .. }
        | Expr::ArrayIndexOf { .. }
        | Expr::ArrayLastIndexOf { .. }
        | Expr::ArrayForEach { .. }
        | Expr::ObjectGetOwnPropertyDescriptor(..)
        | Expr::ObjectGetOwnPropertyDescriptors(..)
        | Expr::MathCbrt(..)
        | Expr::DateGetFullYear(..)
        | Expr::DateGetMonth(..)
        | Expr::DateGetUtcDay(..)
        | Expr::DateValueOf(..)
        | Expr::ProcessOn { .. }
        | Expr::ProcessOnce { .. }
        | Expr::ProcessStdinSetRawMode(..)
        | Expr::ProcessStdinOn { .. }
        | Expr::ProcessStdinRemoveListener { .. }
        | Expr::ProcessStdinLifecycle(..)
        | Expr::ProcessStdoutOn { .. }
        | Expr::TtyIsAtty(..)
        | Expr::ProcessStdinIsTTY
        | Expr::ProcessStdoutIsTTY
        | Expr::ProcessStderrIsTTY
        | Expr::ProcessStdoutColumns
        | Expr::ProcessStdoutRows
        | Expr::PerformanceNow
        | Expr::IterResultSet(..)
        | Expr::IterResultGetValue
        | Expr::IterResultGetDone
        | Expr::AsyncStepChain { .. }
        | Expr::AsyncStepResumeNow { .. }
        | Expr::AsyncStepDeclined(..)
        | Expr::AwaitSite { .. }
        | Expr::AsyncStepAdmitted { .. }
        | Expr::AsyncStepDone { .. }
        | Expr::CurrentStepClosure
        | Expr::AsyncFirstCall { .. }
        | Expr::AsyncGenResume { .. }
        | Expr::ObjectGetOwnPropertyNames(..)
        | Expr::MathHypot(..)
        | Expr::RegExpExecGroups => super::misc_methods::lower(ctx, expr),
        Expr::SetClear(..)
        | Expr::StringFromCodePoint(..)
        | Expr::StringFromCharCodeSpread(..)
        | Expr::StringRaw { .. }
        | Expr::StringAt { .. }
        | Expr::StringCodePointAt { .. }
        | Expr::ProcessChdir(..)
        | Expr::ProcessExit(..)
        | Expr::ProcessAbort
        | Expr::ProcessUmask(..)
        | Expr::ObjectGetPrototypeOf(..)
        | Expr::ObjectDefineProperties(..)
        | Expr::ObjectSetPrototypeOf(..)
        | Expr::MathExpm1(..)
        | Expr::MathExp(..)
        | Expr::DateSetUtcFullYear { .. }
        | Expr::DateGetDate(..)
        | Expr::DateGetDay(..)
        | Expr::DateGetUtcDate(..)
        | Expr::DateGetUtcFullYear(..)
        | Expr::DateGetUtcMonth(..)
        | Expr::DateGetHours(..)
        | Expr::DateGetMinutes(..)
        | Expr::DateGetSeconds(..)
        | Expr::DateGetMilliseconds(..)
        | Expr::DateGetUtcHours(..)
        | Expr::DateGetUtcMinutes(..)
        | Expr::DateGetUtcSeconds(..)
        | Expr::DateGetUtcMilliseconds(..)
        | Expr::Atob(..)
        | Expr::Btoa(..)
        | Expr::ArrayFlat { .. }
        | Expr::ArrayFlatMap { .. }
        | Expr::MathSin(..)
        | Expr::MathCos(..)
        | Expr::MathSinh(..)
        | Expr::MathCosh(..)
        | Expr::MathTanh(..)
        | Expr::MathTan(..)
        | Expr::MathAsin(..)
        | Expr::MathAcos(..)
        | Expr::MathAtan(..)
        | Expr::MathAtan2(..)
        | Expr::StringFromCharCode(..)
        | Expr::ProcessStdin
        | Expr::ProcessStdout
        | Expr::ProcessStderr
        | Expr::MathAsinh(..)
        | Expr::MathAcosh(..)
        | Expr::MathAtanh(..)
        | Expr::DateSetUtcDate { .. }
        | Expr::DateSetUtcHours { .. }
        | Expr::ProcessKill { .. }
        | Expr::SymbolNew(..)
        | Expr::SymbolFor(..)
        | Expr::WellKnownSymbol(..)
        | Expr::SymbolKeyFor(..)
        | Expr::SymbolDescription(..)
        | Expr::RegExpEscape(..)
        | Expr::SymbolToString(..)
        | Expr::ObjectGetOwnPropertySymbols(..)
        | Expr::TextEncoderNew
        | Expr::TextDecoderNew { .. }
        | Expr::TextEncoderEncode(..)
        | Expr::TextEncoderEncodeInto { .. }
        | Expr::TextDecoderDecode { .. }
        | Expr::TextDecoderEncoding(..)
        | Expr::TextDecoderFatal(..)
        | Expr::TextDecoderIgnoreBom(..)
        | Expr::OsArch
        | Expr::OsType
        | Expr::OsPlatform
        | Expr::OsRelease
        | Expr::OsHostname
        | Expr::OsHomedir
        | Expr::OsTmpdir
        | Expr::OsTotalmem
        | Expr::OsFreemem
        | Expr::OsUptime
        | Expr::OsCpus
        | Expr::OsNetworkInterfaces
        | Expr::OsUserInfo
        | Expr::OsUserInfoBuffer
        | Expr::OsDevNull
        | Expr::OsAvailableParallelism
        | Expr::OsEndianness
        | Expr::OsLoadavg
        | Expr::OsMachine => super::string_regex_proc::lower(ctx, expr),
        Expr::OsVersion
        | Expr::ProcessMemoryUsage
        | Expr::ProcessThreadCpuUsage(..)
        | Expr::ProcessAvailableMemory
        | Expr::ProcessConstrainedMemory
        | Expr::ProcessPosixCredential(..)
        | Expr::ProcessEmitWarning(..)
        | Expr::ProcessCpuUsage(..)
        | Expr::ProcessResourceUsage
        | Expr::ProcessActiveResourcesInfo
        | Expr::EncodeURI(..)
        | Expr::DecodeURI(..)
        | Expr::EncodeURIComponent(..)
        | Expr::DecodeURIComponent(..)
        | Expr::DateToString(..)
        | Expr::DateToDateString(..)
        | Expr::DateToTimeString(..)
        | Expr::DateToUTCString(..)
        | Expr::DateToLocaleDateString(..)
        | Expr::DateToLocaleTimeString(..)
        | Expr::DateToJSON(..)
        | Expr::ArrayReverseValue { .. }
        | Expr::ArrayWith { .. }
        | Expr::ArrayCopyWithin { .. }
        | Expr::ArrayCopyWithinValue { .. }
        | Expr::ArrayToReversed { .. }
        | Expr::ArrayToSorted { .. }
        | Expr::ArrayToSpliced { .. }
        | Expr::ArrayAt { .. }
        | Expr::DateSetUtcMinutes { .. }
        | Expr::DateSetUtcSeconds { .. }
        | Expr::DateSetUtcMilliseconds { .. }
        | Expr::Yield { .. }
        | Expr::TypeErrorNew(..)
        | Expr::RangeErrorNew(..)
        | Expr::SyntaxErrorNew(..)
        | Expr::ReferenceErrorNew(..)
        | Expr::NumberIsSafeInteger(..)
        | Expr::ObjectFreeze(..)
        | Expr::ObjectSeal(..)
        | Expr::ObjectPreventExtensions(..)
        | Expr::DateSetUtcMonth { .. }
        | Expr::DateSetFullYear { .. }
        | Expr::DateSetMonth { .. }
        | Expr::DateSetDate { .. }
        | Expr::DateSetHours { .. }
        | Expr::DateSetMinutes { .. }
        | Expr::DateSetSeconds { .. }
        | Expr::DateSetMilliseconds { .. }
        | Expr::DateSetTime { .. } => super::os_uri_dates::lower(ctx, expr),
        Expr::ArrayIsArray(..)
        | Expr::AggregateErrorNew { .. }
        | Expr::BufferConcat(..)
        | Expr::BufferConcatWithLength { .. }
        | Expr::BufferSlice { .. }
        | Expr::BufferIsBuffer(..)
        | Expr::BufferIsEncoding(..)
        | Expr::StaticPluginResolve(..)
        | Expr::PathNormalize(..)
        | Expr::ObjectCreate(..)
        | Expr::MathClz32(..)
        | Expr::FsReadFileSync(..)
        | Expr::FinalizationRegistryNew(..)
        | Expr::FinalizationRegistryRegister { .. }
        | Expr::FinalizationRegistryUnregister { .. }
        | Expr::ErrorNewWithCause { .. }
        | Expr::ErrorNewWithOptions { .. }
        | Expr::EnvGet(..)
        | Expr::EnvGetDynamic(..)
        | Expr::ProcessEnv => super::array_methods::lower(ctx, expr),
        Expr::NamespacePatched(ns) => {
            let bit = crate::builtin_proto::emit_namespace_patched(ctx, ns);
            let blk = ctx.block();
            let tagged = blk.select(
                crate::types::I1,
                &bit,
                crate::types::I64,
                crate::nanbox::TAG_TRUE_I64,
                crate::nanbox::TAG_FALSE_I64,
            );
            Ok(blk.bitcast_i64_to_double(&tagged))
        }
        Expr::GlobalThisExpr
        | Expr::ModuleTopThis
        | Expr::DateToISOString(..)
        | Expr::DateToLocaleString(..)
        | Expr::FetchGetWithAuth { .. }
        | Expr::FetchPostWithAuth { .. }
        | Expr::NetCreateServer { .. }
        | Expr::DateParse(..)
        | Expr::ProcessVersions
        | Expr::ProcessUptime
        | Expr::ProcessCwd
        | Expr::OsEOL
        | Expr::BufferFrom { .. }
        | Expr::BufferFromArrayBuffer { .. }
        | Expr::BufferAllocUnsafe(..)
        | Expr::BufferByteLength { .. }
        | Expr::BufferAlloc { .. }
        | Expr::ProcessPid
        | Expr::ProcessPpid
        | Expr::ProcessArgv
        | Expr::StructuredClone { .. }
        | Expr::WeakRefNew(..) => super::env_clones::lower(ctx, expr),
        Expr::FsUnlinkSync(..) | Expr::Await(..) => super::fs_await::lower(ctx, expr),
        Expr::ClassEnvGet { .. }
        | Expr::ClassEnvSet { .. }
        | Expr::ClassEnvStamp { .. }
        | Expr::ClassEnvCurrent { .. } => super::class_env::lower(ctx, expr),
        Expr::StaticFieldGet { .. }
        | Expr::StaticFieldSet { .. }
        | Expr::RegisterClassParentDynamic { .. }
        | Expr::RegisterClassCaptures { .. }
        | Expr::RefreshClassExprCaptures { .. }
        | Expr::ClassCaptureValue { .. }
        | Expr::RegisterClassStaticSymbol { .. }
        | Expr::RegisterClassComputedMethod { .. }
        | Expr::RegisterClassComputedAccessor { .. }
        | Expr::ClassExprFresh { .. }
        | Expr::ClassIsFirstEvaluation { .. }
        | Expr::SetFunctionPrototype { .. }
        | Expr::RegisterPrototypeMethod { .. }
        | Expr::RegisterFunctionPrototypeMethod { .. }
        | Expr::GetFunctionPrototypeMethod { .. }
        | Expr::ClassStaticSymbolSet { .. }
        | Expr::LinkGeneratorPrototype { .. }
        | Expr::NativeModuleRef(..) => super::static_field_meta::lower(ctx, expr),
        Expr::PodLayoutSizeOf { .. }
        | Expr::PodLayoutAlignOf { .. }
        | Expr::PodLayoutOffsetOf { .. } => super::pod_layout_constants::lower(ctx, expr),
        Expr::ObjectRest { .. }
        | Expr::BigInt(..)
        | Expr::BigIntCoerce(..)
        | Expr::ArraySort { .. }
        | Expr::ArrayReduce { .. }
        | Expr::ArrayReduceRight { .. }
        | Expr::EnumMember { .. }
        | Expr::FsExistsSync(..)
        | Expr::NumberCoerce(..)
        | Expr::SetAdd { .. }
        | Expr::SetHas { .. }
        | Expr::SetDelete { .. }
        | Expr::SetSize(..)
        | Expr::FsWriteFileSync(..)
        | Expr::FsAppendFileSync(..) => super::bigint_set::lower(ctx, expr),
        Expr::Call { .. } | Expr::RegionCall { .. }
            if let Some((string, operands)) = super::literals_vars::character_read(expr) =>
        {
            super::literals_vars::with_character_read(ctx, string, operands, |ctx| {
                super::calls::lower(ctx, expr)
            })
        }
        Expr::NativeMethodCall { .. } | Expr::Call { .. } | Expr::RegionCall { .. } => {
            super::calls::lower(ctx, expr)
        }
        Expr::ProxyNew { .. }
        | Expr::ProxyGet { .. }
        | Expr::ProxySet { .. }
        | Expr::ProxyHas { .. }
        | Expr::ProxyDelete { .. }
        | Expr::ProxyApply { .. }
        | Expr::ProxyConstruct { .. }
        | Expr::ProxyRevocable { .. }
        | Expr::ProxyRevoke(..)
        | Expr::ReflectGet { .. }
        | Expr::ReflectSet { .. }
        | Expr::PutValueSet { .. }
        | Expr::ReflectHas { .. }
        | Expr::ReflectDelete { .. }
        | Expr::ReflectOwnKeys(..)
        | Expr::ReflectApply { .. }
        | Expr::ReflectConstruct { .. }
        | Expr::ReflectDefineProperty { .. }
        | Expr::ReflectGetOwnPropertyDescriptor { .. }
        | Expr::ReflectGetPrototypeOf(..)
        | Expr::ReflectSetPrototypeOf { .. }
        | Expr::ReflectIsExtensible(..)
        | Expr::ReflectPreventExtensions(..)
        | Expr::ReflectDefineMetadata { .. }
        | Expr::ReflectGetMetadata { .. }
        | Expr::ReflectGetOwnMetadata { .. }
        | Expr::ReflectHasMetadata { .. }
        | Expr::ReflectHasOwnMetadata { .. }
        | Expr::ReflectGetMetadataKeys { .. }
        | Expr::ReflectGetOwnMetadataKeys { .. }
        | Expr::ReflectDeleteMetadata { .. } => {
            super::proxy_reflect::lower(ctx, expr, value_discarded)
        }
        Expr::DynamicImport { .. }
        | Expr::WorkerNew { .. }
        | Expr::ExternFuncRef { .. }
        | Expr::I18nString { .. } => super::dyn_extern_i18n::lower(ctx, expr),
        Expr::ChildProcessExecSync { .. }
        | Expr::ChildProcessSpawnSync { .. }
        | Expr::ChildProcessSpawnBackground { .. }
        | Expr::ChildProcessSpawn { .. }
        | Expr::ChildProcessFork { .. }
        | Expr::ChildProcessExec { .. }
        | Expr::ChildProcessExecFile { .. }
        | Expr::ChildProcessExecFileSync { .. }
        | Expr::ChildProcessGetProcessStatus(..)
        | Expr::ChildProcessKillProcess(..) => super::child_proc::lower(ctx, expr),
        Expr::FileURLToPath(..)
        | Expr::UrlNew { .. }
        | Expr::UrlPatternNew { .. }
        | Expr::UrlGetHref(..)
        | Expr::UrlGetPathname(..)
        | Expr::UrlGetProtocol(..)
        | Expr::UrlGetHost(..)
        | Expr::UrlGetHostname(..)
        | Expr::UrlGetPort(..)
        | Expr::UrlGetSearch(..)
        | Expr::UrlGetHash(..)
        | Expr::UrlGetOrigin(..)
        | Expr::UrlGetSearchParams(..)
        | Expr::UrlInstanceToString(..)
        | Expr::UrlInstanceToJSON(..)
        | Expr::UrlSetPathname { .. }
        | Expr::UrlSetSearch { .. }
        | Expr::UrlSetHash { .. }
        | Expr::UrlSetProtocol { .. }
        | Expr::UrlSetHostname { .. }
        | Expr::UrlSetPort { .. }
        | Expr::UrlSetUsername { .. }
        | Expr::UrlSetPassword { .. }
        | Expr::UrlSetHref { .. }
        | Expr::UrlCanParse(..)
        | Expr::UrlCanParseWithBase { .. }
        | Expr::UrlParse(..)
        | Expr::UrlParseWithBase { .. }
        | Expr::UrlSearchParamsNew(..)
        | Expr::UrlSearchParamsMissingArgs { .. }
        | Expr::UrlSearchParamsGet { .. }
        | Expr::UrlSearchParamsHas { .. }
        | Expr::UrlSearchParamsSet { .. }
        | Expr::UrlSearchParamsAppend { .. }
        | Expr::UrlSearchParamsDelete { .. }
        | Expr::UrlSearchParamsToString(..)
        | Expr::UrlSearchParamsEntries(..)
        | Expr::UrlSearchParamsKeys(..)
        | Expr::UrlSearchParamsValues(..)
        | Expr::UrlSearchParamsSort(..)
        | Expr::UrlSearchParamsForEach { .. }
        | Expr::UrlSearchParamsGetAll { .. }
        | Expr::FsRmRecursive(..) => super::url_main::lower(ctx, expr),
        Expr::JsLoadModule { .. }
        | Expr::JsGetExport { .. }
        | Expr::JsCallFunction { .. }
        | Expr::JsCallMethod { .. }
        | Expr::JsCallValue { .. }
        | Expr::JsGetProperty { .. }
        | Expr::JsSetProperty { .. }
        | Expr::JsNew { .. }
        | Expr::JsNewFromHandle { .. }
        | Expr::JsCreateCallback { .. } => super::js_runtime::lower(ctx, expr),
        // -------- Unsupported (clear error) --------
        other => bail!(
            "perry-codegen Phase 2: expression {} not yet supported",
            variant_name(other)
        ),
    }
}

pub(crate) fn lower_math_operand(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    let raw = lower_expr(ctx, expr)?;
    if math_operand_is_proven_number(ctx, expr) {
        Ok(raw)
    } else {
        Ok(emit_math_to_number(ctx, &raw))
    }
}

/// The operands of a Math call that reads several of its arguments: every
/// argument EXPRESSION is evaluated first, left to right (ECMA-262 13.3.6.1
/// ArgumentListEvaluation), then the call coerces them in order (21.3.2.x:
/// `Math.atan2( { valueOf() { … } }, log( 2 ) )` runs `log` before the
/// `valueOf`). Lowering each operand together with its coercion would run an
/// earlier operand's `valueOf` before a later operand's expression. When
/// nothing can collect, the emitted IR is the one the interleaved lowering gave.
pub(crate) fn with_math_operands<'f>(
    ctx: &mut FnCtx<'f>,
    exprs: &[&Expr],
    body: impl FnOnce(&mut FnCtx<'f>, Vec<String>) -> Result<String>,
) -> Result<String> {
    crate::rooting::with_operands_rooted(ctx, exprs, |ctx, vals| {
        let mut coerced = Vec::with_capacity(vals.len());
        for (e, v) in exprs.iter().zip(vals.iter()) {
            coerced.push(if math_operand_is_proven_number(ctx, e) {
                v.clone()
            } else {
                emit_math_to_number(ctx, v)
            });
        }
        body(ctx, coerced)
    })
}

/// c1: the operands of a Math call that lowers to an LLVM intrinsic and
/// nothing else, once every operand is a proven Number
/// (`expr::math_simple` / `logical_collections`: `llvm.fabs`, `llvm.floor`,
/// `llvm.ceil`, `llvm.sqrt`, and `llvm.minimum` / `llvm.maximum` folds, which
/// give JS's NaN and signed-zero results; `Math.max()` folds to its
/// identity). `MathRound`, `MathTrunc`, `MathSign` call `js_math_*`, and the
/// spread forms allocate: not listed. Whatever the lowering of the node is,
/// this describes it; a `Math` member the program writes never becomes the
/// node (`perry_hir::patched_builtins`, #10848; under dynamic code the node
/// sits inside the `NamespacePatched` guard, #12643).
pub(crate) fn math_intrinsic_operands(e: &Expr) -> Option<&[Expr]> {
    if !inert_math_enabled() {
        return None;
    }
    match e {
        Expr::MathAbs(x) | Expr::MathFloor(x) | Expr::MathCeil(x) | Expr::MathSqrt(x) => {
            Some(std::slice::from_ref(x.as_ref()))
        }
        Expr::MathMin(v) | Expr::MathMax(v) => Some(v.as_slice()),
        _ => None,
    }
}

/// `PERRY_INERT_MATH=0` turns c1 off (the Math-intrinsic and conditional arms
/// of `expr_is_inert_primitive` and everything that reads it).
pub(crate) fn inert_math_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_INERT_MATH").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// The operand lowers to a plain double by construction.
pub(crate) fn math_operand_is_proven_number(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    is_numeric_expr(ctx, expr)
        && !crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(ctx, expr)
}

/// `js_number_coerce(value)` (ToNumber) with the plain-double case decided inline: a
/// value outside Perry's tag band already is the Number the call would
/// return, so only tagged values (int32 boxes, strings, objects, …) take the
/// coercing call.
pub(crate) fn emit_math_to_number(ctx: &mut FnCtx<'_>, raw: &str) -> String {
    let plain = crate::codegen::emit_plain_number_test(ctx.block(), raw);
    let entry_label = ctx.block().label.clone();
    let slow_idx = ctx.new_cold_block("math.tonum.slow");
    let merge_idx = ctx.new_block("math.tonum.merge");
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&plain, &merge_label, &slow_label);
    ctx.current_block = slow_idx;
    let coerced = ctx
        .block()
        .call(DOUBLE, "js_number_coerce", &[(DOUBLE, raw)]);
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);
    ctx.current_block = merge_idx;
    ctx.block()
        .phi(DOUBLE, &[(raw, &entry_label), (&coerced, &slow_end)])
}

/// DYNP E13: the bound slot (I64, written by `js_for_in_begin`) behind a for-in
/// keys local's `.length`, when `keys_id` is a for-in desugar's keys binding.
pub(crate) fn for_in_bound_slot(ctx: &FnCtx<'_>, keys_id: u32) -> Option<String> {
    ctx.for_in_keys_locals
        .get(&keys_id)
        .and_then(|recv| ctx.for_in.lens.get(recv))
        .cloned()
}
