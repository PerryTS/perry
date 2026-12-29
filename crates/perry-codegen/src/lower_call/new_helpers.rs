//! Constructor-body analysis helpers for `new ClassName(args…)` lowering.
//!
//! Pure predicate walkers (no codegen side effects) split out of `new.rs`
//! to keep that file under the file-size gate. They classify a constructor
//! body — does it call `super()`, dereference `this`, value-return, etc. —
//! to drive `lower_new`'s static no-super-throw / inline-vs-call decisions,
//! plus `node_stream_parent_kind` and `collect_decl_local_ids`.

use perry_hir::{Class, Expr};

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32};

/// The class whose registered runtime parent must receive a synthesized
/// default-constructor call for `class Leaf extends ... {}`.
///
/// A dynamic heritage edge can sit above one or more constructor-free static
/// edges: `Leaf extends Mid`, while `Mid extends <captured value>`. Walking only
/// `extends_name` reaches `Mid` and then silently stops, because the
/// authoritative parent of `Mid` lives in `extends_expr`. Return the owner of
/// that first dynamic edge so both inline `new` lowering and standalone
/// constructor generation can dispatch through its registered parent value.
/// Any real local/imported constructor encountered first owns the remaining
/// `super()` chain and therefore stops this search.
pub(crate) fn default_ctor_dynamic_parent_owner(ctx: &FnCtx<'_>, class: &Class) -> Option<String> {
    if class.constructor.is_some() {
        return None;
    }
    // DEC 251 B: an `extends <expression>` edge the whole-program fact
    // proves to be the class it names is a static edge (`static_heritage`).
    let dynamic_edge = |c: &Class| {
        c.extends_expr.is_some() && !crate::expr::super_constructor::static_parent_edge(ctx, c)
    };
    if dynamic_edge(class) {
        return Some(class.name.clone());
    }

    let mut parent = class.extends_name.as_deref();
    for _ in 0..64 {
        let parent_name = parent?;
        if ctx
            .imported_class_ctors
            .get(parent_name)
            .is_some_and(|ctor| ctor.stops_constructor_walk())
        {
            return None;
        }
        let parent_class = ctx.classes.get(parent_name).copied()?;
        if parent_class.constructor.is_some() {
            return None;
        }
        if dynamic_edge(parent_class) {
            return Some(parent_class.name.clone());
        }
        parent = parent_class.extends_name.as_deref();
    }
    None
}

/// The native base classes perry models by STAMPING state onto the INSTANCE at
/// construction time instead of giving it a real builtin prototype: the instance
/// is a plain `ObjectHeader`, and `super()` installs the base's surface on it —
/// an own-property method bag for `EventEmitter`, a hidden backing
/// `MapHeader`/`SetHeader` for `Map`/`Set`, the standard event fields for
/// `Event`/`CustomEvent`.
///
/// Because the install rides on `super()`, keying it on the class naming the base
/// LITERALLY in its own `extends` clause would miss the base in two directions:
///
///   * a class with no own constructor writes no `super()` at all, so the init
///     would not run — `class M extends Map {}` would have an instance with no
///     collection storage and therefore no `set`/`get`/`size` (#6325); and
///   * an INDIRECT subclass names an intermediate USER class, not the base, so
///     the init would not run either — `class D extends B {}` with `class B extends
///     EventEmitter {}` would have no emitter surface (#6326).
///
/// Both are the same hole, and both close by triggering on "the class CHAIN
/// reaches the base" — see [`native_instance_base_in_chain`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NativeInstanceBase {
    EventEmitter,
    Array,
    EventEmitterAsyncResource,
    AsyncLocalStorage,
    AsyncResource,
    Map,
    Set,
    WeakMap,
    WeakSet,
    EventTarget,
    AbortController,
    AbortSignal,
    Event,
    CustomEvent,
    DomException,
    Zlib(&'static str),
}

/// The native base a parent NAME denotes, if any.
///
/// Deliberately narrow. The other builtin bases perry supports have their own
/// construction machinery that the chain walk must not preempt: `Error` &
/// friends are handled by the Error-init arms, the `node:stream` classes by
/// `node_stream_parent_kind` (which already walks the chain), `Request`/
/// `Response` by the fetch-handle shims, `Promise` by the backing-cell shim,
/// and `Array` by `js_array_subclass_init` (whose `super(n)` argument is a
/// length, not an iterable — a no-arg implicit ctor has nothing to forward).
pub(crate) fn native_instance_base(name: &str) -> Option<NativeInstanceBase> {
    match name {
        "EventEmitter" => Some(NativeInstanceBase::EventEmitter),
        "Array" | "ReadonlyArray" => Some(NativeInstanceBase::Array),
        "EventEmitterAsyncResource" => Some(NativeInstanceBase::EventEmitterAsyncResource),
        "AsyncLocalStorage" => Some(NativeInstanceBase::AsyncLocalStorage),
        "AsyncResource" => Some(NativeInstanceBase::AsyncResource),
        "Map" => Some(NativeInstanceBase::Map),
        "Set" => Some(NativeInstanceBase::Set),
        "WeakMap" => Some(NativeInstanceBase::WeakMap),
        "WeakSet" => Some(NativeInstanceBase::WeakSet),
        "EventTarget" => Some(NativeInstanceBase::EventTarget),
        "AbortController" => Some(NativeInstanceBase::AbortController),
        "AbortSignal" => Some(NativeInstanceBase::AbortSignal),
        "Event" => Some(NativeInstanceBase::Event),
        "CustomEvent" => Some(NativeInstanceBase::CustomEvent),
        "DOMException" => Some(NativeInstanceBase::DomException),
        "Gzip" => Some(NativeInstanceBase::Zlib("js_zlib_gzip_init")),
        "Gunzip" => Some(NativeInstanceBase::Zlib("js_zlib_gunzip_init")),
        "Deflate" => Some(NativeInstanceBase::Zlib("js_zlib_deflate_init")),
        "Inflate" => Some(NativeInstanceBase::Zlib("js_zlib_inflate_init")),
        "DeflateRaw" => Some(NativeInstanceBase::Zlib("js_zlib_deflate_raw_init")),
        "InflateRaw" => Some(NativeInstanceBase::Zlib("js_zlib_inflate_raw_init")),
        "Unzip" => Some(NativeInstanceBase::Zlib("js_zlib_unzip_init")),
        "BrotliCompress" => Some(NativeInstanceBase::Zlib("js_zlib_brotli_compress_init")),
        "BrotliDecompress" => Some(NativeInstanceBase::Zlib("js_zlib_brotli_decompress_init")),
        "ZstdCompress" => Some(NativeInstanceBase::Zlib("js_zlib_zstd_compress_init")),
        "ZstdDecompress" => Some(NativeInstanceBase::Zlib("js_zlib_zstd_decompress_init")),

        _ => None,
    }
}

/// The native base `class` ultimately derives from, found by walking
/// `extends_name` through user classes that carry no constructor of their own.
///
/// The walk STOPS (yielding `None`) at any ancestor that HAS a constructor —
/// local or imported. Such an ancestor's `super()` performs the base init
/// itself, and running it a second time here would re-stamp the surface over
/// already-live state: a fresh listener bag over an emitter the ancestor's ctor
/// already registered listeners on, a fresh empty backing over a seeded Map.
/// This is the same ctor-less walk `node_stream_parent_kind` performs for the
/// classic `node:stream` bases — generalized, not invented.
///
/// A user class in this module SHADOWS the builtin name: with `class Map {}` in
/// the source, `ctx.classes` resolves `Map` first, so the walk descends into the
/// user class and never reports a native base.
pub(crate) fn native_instance_base_in_chain(
    ctx: &FnCtx<'_>,
    class: &Class,
) -> Option<NativeInstanceBase> {
    ctorless_builtin_base(ctx, class).and_then(native_instance_base)
}

/// The exotic built-in base (`RegExp`, `ArrayBuffer`, the typed arrays) a
/// no-own-ctor class constructs through its implicit `super(...args)`, found by
/// the same ctor-less walk as [`native_instance_base_in_chain`]. Its instances
/// carry internal slots that cannot be stamped onto Perry's provisional object,
/// so the base's own `Construct` must produce `this` (#11193).
/// `SharedArrayBuffer` is absent: the synthesized constructor already reaches it
/// through the dynamic-parent super dispatch.
pub(crate) fn exotic_builtin_base_in_chain<'c>(
    ctx: &FnCtx<'c>,
    class: &'c Class,
) -> Option<&'c str> {
    ctorless_builtin_base(ctx, class).filter(|name| {
        matches!(
            *name,
            "RegExp"
                | "ArrayBuffer"
                | "Int8Array"
                | "Uint8Array"
                | "Uint8ClampedArray"
                | "Int16Array"
                | "Uint16Array"
                | "Int32Array"
                | "Uint32Array"
                | "Float32Array"
                | "Float64Array"
                | "BigInt64Array"
                | "BigUint64Array"
        )
    })
}

/// The builtin class that `class` extends. A name that the program declares or
/// imports a class under is that class (#17966).
pub(crate) fn builtin_parent_name<'c>(ctx: &FnCtx<'_>, class: &'c Class) -> Option<&'c str> {
    class
        .extends_name
        .as_deref()
        .filter(|name| class.extends.is_none() && !ctx.classes.contains_key(*name))
}

/// The non-class name the ctor-less `extends_name` walk from `class` ends at,
/// or `None` when an ancestor owns construction (see
/// [`native_instance_base_in_chain`]).
fn ctorless_builtin_base<'c>(ctx: &FnCtx<'c>, class: &'c Class) -> Option<&'c str> {
    let mut cur = class.extends_name.as_deref();
    for _ in 0..32 {
        let name = cur?;
        // #10300: an IMPORTED ancestor stops the walk only when its standalone
        // ctor actually owns construction (own body, instance fields, or
        // declared params). A bare `export class B extends EventEmitter {}`
        // compiles to a synthesized ctor that performs no base init, so
        // treating its mere presence as a stop lost the base for every
        // consumer-side subclass. Same predicate as
        // `default_ctor_dynamic_parent_owner`.
        if ctx
            .imported_class_ctors
            .get(name)
            .is_some_and(|ctor| ctor.stops_constructor_walk())
        {
            return None;
        }
        match ctx.classes.get(name).copied() {
            // A user class in this module: keep walking only while it delegates
            // construction upward (no ctor of its own).
            Some(parent) => {
                if parent.constructor.is_some() {
                    return None;
                }
                cur = parent.extends_name.as_deref();
            }
            // Not a class in this module — the chain has reached a builtin.
            None => return Some(name),
        }
    }
    None
}

/// Install a native base's surface on `this_box`.
///
/// `lowered_args` are the already-lowered constructor arguments. The JS spec's
/// implicit derived constructor is `constructor(...args) { super(...args) }`, so
/// forwarding them is exactly what a written-out `super(...)` would have done —
/// which is how `new Seeded([["k", 9]])` on a `class Seeded extends Map {}`
/// seeds its backing, and how `new (class extends Event {})("tick")` gets its
/// `type`.
pub(crate) fn emit_native_instance_base_init(
    ctx: &mut FnCtx<'_>,
    base: NativeInstanceBase,
    this_box: &str,
    lowered_args: &[String],
) {
    let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    match base {
        NativeInstanceBase::Zlib(init) => {
            let options = lowered_args.first().cloned().unwrap_or(undef);
            ctx.block()
                .call(DOUBLE, init, &[(DOUBLE, this_box), (DOUBLE, &options)]);
        }
        NativeInstanceBase::EventEmitter => {
            // node's `EventEmitter.init(opts)`: the first argument is the
            // options bag (`captureRejections`).
            let options = lowered_args
                .first()
                .cloned()
                .unwrap_or_else(|| undef.clone());
            crate::expr::lower_event_emitter_subclass_init(ctx, this_box, &options);
        }
        NativeInstanceBase::Array => {
            let n = lowered_args.len();
            let (args_ptr, args_len) = if n == 0 {
                ("null".to_string(), "0".to_string())
            } else {
                let buf = ctx.func.alloca_entry_array(DOUBLE, n);
                for (i, value) in lowered_args.iter().enumerate() {
                    let slot =
                        ctx.block()
                            .gep(DOUBLE, &buf, &[(crate::types::I64, &i.to_string())]);
                    ctx.block().store(DOUBLE, value, &slot);
                }
                let ptr = ctx.block().next_reg();
                ctx.block().emit_raw(format!(
                    "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
                    ptr, n, buf
                ));
                (ptr, n.to_string())
            };
            ctx.block().call(
                DOUBLE,
                "js_array_subclass_init_args",
                &[
                    (DOUBLE, this_box),
                    (crate::types::PTR, &args_ptr),
                    (crate::types::I64, &args_len),
                ],
            );
        }
        NativeInstanceBase::EventEmitterAsyncResource => {
            let options = lowered_args.first().cloned().unwrap_or(undef);
            crate::expr::lower_event_emitter_async_resource_subclass_init(ctx, this_box, &options);
        }
        NativeInstanceBase::AsyncLocalStorage => {
            ctx.block().call(
                DOUBLE,
                "js_async_local_storage_subclass_init",
                &[(DOUBLE, this_box)],
            );
        }
        NativeInstanceBase::AsyncResource => {
            let type_value = lowered_args
                .first()
                .cloned()
                .unwrap_or_else(|| undef.clone());
            let options = lowered_args
                .get(1)
                .cloned()
                .unwrap_or_else(|| undef.clone());
            ctx.block().call(
                DOUBLE,
                "js_async_resource_subclass_init",
                &[
                    (DOUBLE, this_box),
                    (DOUBLE, &type_value),
                    (DOUBLE, &options),
                ],
            );
        }
        NativeInstanceBase::Map | NativeInstanceBase::Set => {
            let kind: i32 = if base == NativeInstanceBase::Map {
                0
            } else {
                1
            };
            // `new Map(iterable)` / `new Set(iterable)` — extra args are ignored
            // by the builtin, and `undefined` seeds an empty collection.
            let iterable = lowered_args.first().cloned().unwrap_or(undef);
            ctx.block().call(
                DOUBLE,
                "js_map_set_subclass_init",
                &[
                    (DOUBLE, this_box),
                    (I32, &kind.to_string()),
                    (DOUBLE, &iterable),
                ],
            );
        }
        NativeInstanceBase::WeakMap | NativeInstanceBase::WeakSet => {
            let kind = if base == NativeInstanceBase::WeakMap {
                0
            } else {
                1
            };
            let iterable = lowered_args.first().cloned().unwrap_or(undef);
            ctx.block().call(
                DOUBLE,
                "js_weak_collection_subclass_init",
                &[
                    (DOUBLE, this_box),
                    (I32, &kind.to_string()),
                    (DOUBLE, &iterable),
                ],
            );
        }
        NativeInstanceBase::EventTarget
        | NativeInstanceBase::AbortController
        | NativeInstanceBase::AbortSignal => {
            let kind = match base {
                NativeInstanceBase::EventTarget => "0",
                NativeInstanceBase::AbortController => "1",
                _ => "2",
            };
            ctx.block().call(
                DOUBLE,
                "js_event_target_subclass_init",
                &[(DOUBLE, this_box), (I32, kind)],
            );
        }
        NativeInstanceBase::Event | NativeInstanceBase::CustomEvent => {
            let arg0 = lowered_args
                .first()
                .cloned()
                .unwrap_or_else(|| undef.clone());
            let arg1 = lowered_args
                .get(1)
                .cloned()
                .unwrap_or_else(|| undef.clone());
            // `argc` drives the runtime's missing-`type` throw, matching Node's
            // `new Event()` TypeError.
            let argc = lowered_args.len().min(2).to_string();
            let is_custom = if base == NativeInstanceBase::CustomEvent {
                "1"
            } else {
                "0"
            }
            .to_string();
            ctx.block().call(
                DOUBLE,
                "js_event_subclass_init",
                &[
                    (DOUBLE, this_box),
                    (DOUBLE, &arg0),
                    (DOUBLE, &arg1),
                    (I32, &argc),
                    (I32, &is_custom),
                ],
            );
        }
        NativeInstanceBase::DomException => {
            // `super(message, name)` — both optional (`new DOMException()` is
            // legal; the runtime defaults name to "Error").
            let arg0 = lowered_args
                .first()
                .cloned()
                .unwrap_or_else(|| undef.clone());
            let arg1 = lowered_args
                .get(1)
                .cloned()
                .unwrap_or_else(|| undef.clone());
            ctx.block().call(
                DOUBLE,
                "js_dom_exception_subclass_init",
                &[(DOUBLE, this_box), (DOUBLE, &arg0), (DOUBLE, &arg1)],
            );
        }
    }
}

/// Emit `js_promise_subclass_init(this, executor)` for a no-own-ctor
/// `class X extends Promise {}` on the runtime `new X(executor)` path. Runs the
/// ECMA-262 Promise constructor against a hidden backing cell stashed on the
/// freshly-allocated instance. `lowered_args` are the already-lowered `new`
/// arguments; the first is the executor.
pub(crate) fn emit_promise_subclass_init(ctx: &mut FnCtx<'_>, lowered_args: &[String]) {
    let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let executor = lowered_args
        .first()
        .cloned()
        .unwrap_or_else(|| undef.clone());
    let this_box = ctx
        .this_stack
        .last()
        .cloned()
        .map(|slot| ctx.block().load(DOUBLE, &slot))
        .unwrap_or(undef);
    ctx.block().call(
        DOUBLE,
        "js_promise_subclass_init",
        &[(DOUBLE, &this_box), (DOUBLE, &executor)],
    );
}

/// Generic "does any statement in this ctor body satisfy `stmt_pred` or
/// contain an expression satisfying `expr_pred`" walker, shared by the
/// no-super static-throw heuristics below.
fn ctor_body_any(
    body: &[perry_hir::Stmt],
    expr_pred: &dyn Fn(&Expr) -> bool,
    stmt_pred: &dyn Fn(&perry_hir::Stmt) -> bool,
) -> bool {
    body.iter().any(|s| stmt_any(s, expr_pred, stmt_pred))
}

fn stmt_any(
    stmt: &perry_hir::Stmt,
    expr_pred: &dyn Fn(&Expr) -> bool,
    stmt_pred: &dyn Fn(&perry_hir::Stmt) -> bool,
) -> bool {
    use perry_hir::Stmt;
    if stmt_pred(stmt) {
        return true;
    }
    match stmt {
        Stmt::Let { init, .. } => init.as_ref().is_some_and(expr_pred),
        Stmt::Expr(e) | Stmt::Throw(e) => expr_pred(e),
        Stmt::Return(opt, _) => opt.as_ref().is_some_and(expr_pred),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_pred(condition)
                || ctor_body_any(then_branch, expr_pred, stmt_pred)
                || else_branch
                    .as_ref()
                    .is_some_and(|b| ctor_body_any(b, expr_pred, stmt_pred))
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            expr_pred(condition) || ctor_body_any(body, expr_pred, stmt_pred)
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_deref()
                .is_some_and(|s| stmt_any(s, expr_pred, stmt_pred))
                || condition.as_ref().is_some_and(expr_pred)
                || update.as_ref().is_some_and(expr_pred)
                || ctor_body_any(body, expr_pred, stmt_pred)
        }
        Stmt::Labeled { body, .. } => stmt_any(body, expr_pred, stmt_pred),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            ctor_body_any(body, expr_pred, stmt_pred)
                || catch
                    .as_ref()
                    .is_some_and(|c| ctor_body_any(&c.body, expr_pred, stmt_pred))
                || finally
                    .as_ref()
                    .is_some_and(|f| ctor_body_any(f, expr_pred, stmt_pred))
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            expr_pred(discriminant)
                || cases.iter().any(|c| {
                    c.test.as_ref().is_some_and(expr_pred)
                        || ctor_body_any(&c.body, expr_pred, stmt_pred)
                })
        }
        Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => false,
    }
}

const NO_STMT_PRED: &dyn Fn(&perry_hir::Stmt) -> bool = &|_| false;

/// True when a DIRECT `super(...)` call appears in this constructor body
/// (`walk_expr_children` does not descend into `Expr::Closure` bodies). A
/// derived constructor that never calls `super()` leaves `this`
/// uninitialized — ECMAScript then throws ReferenceError at the implicit
/// `return this`. We detect the static no-super case at compile time so
/// `new Sub()` throws instead of returning a half-built object.
pub(crate) fn ctor_body_calls_super(body: &[perry_hir::Stmt]) -> bool {
    ctor_body_any(body, &expr_calls_super, NO_STMT_PRED)
}

fn expr_calls_super(expr: &Expr) -> bool {
    if matches!(expr, Expr::SuperCall(_, _) | Expr::SuperCallSpread(_)) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !found && expr_calls_super(child) {
            found = true;
        }
    });
    found
}

/// Which `super(...)` forms this constructor body contains, arrows included:
/// `(has_spread, has_plain)`. A `super(...spread)` cannot inline its parent
/// (the argument count is dynamic), so it lowers to `js_super_construct_apply`,
/// which runs the parent's whole standalone constructor — field initializers
/// of every class from the root down to the parent included (#11120).
pub(crate) fn ctor_body_super_call_forms(body: &[perry_hir::Stmt]) -> (bool, bool) {
    let spread = ctor_body_any(body, &|e: &Expr| expr_has_super_form(e, true), NO_STMT_PRED);
    let plain = ctor_body_any(
        body,
        &|e: &Expr| expr_has_super_form(e, false),
        NO_STMT_PRED,
    );
    (spread, plain)
}

fn expr_has_super_form(expr: &Expr, spread: bool) -> bool {
    match expr {
        Expr::SuperCallSpread(_) if spread => return true,
        Expr::SuperCall(_, _) if !spread => return true,
        Expr::Closure { body, .. } => {
            return ctor_body_any(
                body,
                &|e: &Expr| expr_has_super_form(e, spread),
                NO_STMT_PRED,
            );
        }
        _ => {}
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !found && expr_has_super_form(child, spread) {
            found = true;
        }
    });
    found
}

/// True when a closure (arrow) created in the ctor body contains a
/// `super(...)` call. Such an arrow can run DURING construction (e.g.
/// stored on an iterator and invoked from its `return()` while the ctor's
/// for-of is still iterating), so the static no-super throw must not fire.
/// Refs class/subclass/derived-class-return-override-{for-of,finally-super}-arrow.
pub(crate) fn ctor_body_closure_calls_super(body: &[perry_hir::Stmt]) -> bool {
    ctor_body_any(body, &expr_calls_super_incl_closures, NO_STMT_PRED)
}

fn expr_calls_super_incl_closures(expr: &Expr) -> bool {
    if matches!(expr, Expr::SuperCall(_, _) | Expr::SuperCallSpread(_)) {
        return true;
    }
    if let Expr::Closure { body, .. } = expr {
        return ctor_body_any(body, &expr_calls_super_incl_closures, NO_STMT_PRED);
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !found && expr_calls_super_incl_closures(child) {
            found = true;
        }
    });
    found
}

/// Does an arrow of this constructor body call `super(...)`?
fn ctor_body_arrow_calls_super(body: &[perry_hir::Stmt]) -> bool {
    fn in_arrow(expr: &Expr) -> bool {
        if let Expr::Closure { body, .. } = expr {
            return ctor_body_closure_calls_super(body);
        }
        let mut found = false;
        perry_hir::walker::walk_expr_children(expr, &mut |child| found |= in_arrow(child));
        found
    }
    ctor_body_any(body, &in_arrow, NO_STMT_PRED)
}

/// Does a `super(...)` statement stand in this list with only declarations and
/// expression statements before it?
fn completes_after_super(body: &[perry_hir::Stmt]) -> bool {
    use perry_hir::Stmt;
    fn starts_with_super(expr: &Expr) -> bool {
        match expr {
            Expr::SuperCall(..) | Expr::SuperCallSpread(_) => true,
            Expr::Sequence(steps) => steps.first().is_some_and(starts_with_super),
            _ => false,
        }
    }
    for stmt in body {
        match stmt {
            Stmt::Expr(e) | Stmt::Let { init: Some(e), .. } if starts_with_super(e) => return true,
            Stmt::Expr(_)
            | Stmt::Let { .. }
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_) => {}
            _ => return false,
        }
    }
    false
}

/// A derived constructor that completes without an object returns its `this`,
/// which nothing has initialized when no `super()` ran. `binding` is the cell
/// `super()` sets, `raw` the completion value. A constructor that cannot
/// complete before its `super()` keeps its unchecked return.
pub(crate) fn check_derived_completion(
    ctx: &mut FnCtx<'_>,
    class: &perry_hir::Class,
    binding: Option<crate::expr::this_super_call::SuperBinding>,
    raw: &str,
) {
    let (Some(binding), Some(ctor)) = (binding, &class.constructor) else {
        return;
    };
    if completes_after_super(&ctor.body) {
        return;
    }
    let throw_idx = ctx.new_block("derived.return.uninitialized");
    let done_idx = ctx.new_block("derived.return.done");
    let throw_label = ctx.block_label(throw_idx);
    let done_label = ctx.block_label(done_idx);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(raw);
    let no_value = blk.icmp_eq(crate::types::I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let bound = blk.load(crate::types::I1, &binding.called);
    let unbound = blk.xor(crate::types::I1, &bound, "true");
    let throws = blk.and(crate::types::I1, &no_value, &unbound);
    blk.cond_br(&throws, &throw_label, &done_label);
    ctx.current_block = throw_idx;
    ctx.block()
        .call(DOUBLE, "js_throw_reference_error_this_before_super", &[]);
    ctx.block().unreachable();
    ctx.current_block = done_idx;
}

/// `this[key] = value` evaluates `this` before the key and the value. The
/// stores lower their receiver after them, which only shows when one of the
/// two runs the `super()` that initializes `this`.
pub(crate) fn check_stored_this(ctx: &mut FnCtx<'_>, expr: &Expr) {
    let (object, operands) = match expr {
        Expr::PropertySet { object, value, .. } => (object, [value, value]),
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => (object, [index, value]),
        Expr::PutValueSet {
            target, key, value, ..
        } => (target, [key, value]),
        _ => return,
    };
    let plain = |e: &Expr| {
        matches!(
            e,
            Expr::Number(_)
                | Expr::Integer(_)
                | Expr::String(_)
                | Expr::Bool(_)
                | Expr::Null
                | Expr::Undefined
                | Expr::LocalGet(_)
        )
    };
    if !matches!(object.as_ref(), Expr::This) || operands.iter().all(|e| plain(e)) {
        return;
    }
    let runs_super = operands.iter().any(|e| expr_calls_super(e))
        || ctx
            .class_stack
            .last()
            .and_then(|name| ctx.classes.get(name).copied())
            .and_then(|class| class.constructor.as_ref())
            .is_some_and(|ctor| ctor_body_arrow_calls_super(&ctor.body));
    if runs_super {
        crate::expr::this_super_call::check_derived_this_initialized(ctx);
    }
}

/// True when the closure `func_id` sits in this constructor body with the
/// constructor's lexical `this`: directly, or inside enclosing arrows. A
/// non-arrow function has its own `this`, so the search stops there.
pub(crate) fn ctor_body_lexically_contains_arrow(
    body: &[perry_hir::Stmt],
    func_id: perry_hir::types::FuncId,
) -> bool {
    ctor_body_any(
        body,
        &|e: &Expr| expr_contains_lexical_arrow(e, func_id),
        NO_STMT_PRED,
    )
}

fn expr_contains_lexical_arrow(expr: &Expr, target: perry_hir::types::FuncId) -> bool {
    if let Expr::Closure {
        func_id,
        is_arrow,
        body,
        ..
    } = expr
    {
        if !*is_arrow {
            return false;
        }
        return *func_id == target
            || ctor_body_any(
                body,
                &|e: &Expr| expr_contains_lexical_arrow(e, target),
                NO_STMT_PRED,
            );
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !found && expr_contains_lexical_arrow(child, target) {
            found = true;
        }
    });
    found
}

/// #2768: true when the constructor body reads `new.target` — directly, or
/// lexically from an arrow/closure that captured it. The default `new C()`
/// path calls the standalone `<class>_constructor` symbol (a separate compiled
/// function whose only `new.target` source is the runtime cell), so the cell
/// must be set around that call. Gating on this keeps the common ctor (no
/// `new.target`) on the zero-overhead fast path — no per-`new`-site cell writes.
pub(crate) fn ctor_body_uses_new_target(body: &[perry_hir::Stmt]) -> bool {
    ctor_body_any(body, &expr_uses_new_target, NO_STMT_PRED)
}

fn expr_uses_new_target(expr: &Expr) -> bool {
    match expr {
        Expr::NewTarget => true,
        // A closure's precomputed flag is authoritative; don't descend (the
        // walk below would otherwise re-scan its body).
        Expr::Closure {
            captures_new_target,
            ..
        } => *captures_new_target,
        _ => {
            let mut found = false;
            perry_hir::walker::walk_expr_children(expr, &mut |child| {
                if !found && expr_uses_new_target(child) {
                    found = true;
                }
            });
            found
        }
    }
}

/// True when the constructor body contains a value-bearing `return` in its
/// own body (closures excluded; a bare `return undefined` does NOT count —
/// spec falls back to the uninitialized `this` and still throws). The
/// return-override path initializes the `new` expression's value without
/// `super()`, so the static no-super ReferenceError must not fire —
/// `js_ctor_return_override` still enforces the derived-ctor rules on the
/// returned value at runtime. Refs
/// class/subclass/class-definition-null-proto-contains-return-override and
/// class/subclass/builtin-objects/Object/constructor-return-undefined-throws.
pub(crate) fn ctor_body_has_value_return(body: &[perry_hir::Stmt]) -> bool {
    ctor_body_any(
        body,
        &|_| false,
        &|s| matches!(s, perry_hir::Stmt::Return(Some(e), _) if !matches!(e, Expr::Undefined)),
    )
}

/// The imported class whose constructor function `new class` must call although
/// a class of this module above it has a constructor body: `class A extends P`
/// in a module that this module, the one of `P`, imports. The class nearest to
/// `class` counts; a local constructor below it runs first and calls it.
pub(crate) fn imported_ctor_below_local_parent(ctx: &FnCtx<'_>, class: &Class) -> Option<String> {
    let parent = |class: &Class| {
        let name = class.extends_name.as_deref()?;
        ctx.classes.get(name).copied()
    };
    let mut owner = class;
    for _ in 0..64 {
        if owner.constructor.is_some() {
            return None;
        }
        if owner.is_imported_stub()
            && ctx
                .imported_class_ctors
                .get(&owner.name)
                .is_some_and(|ctor| ctor.stops_constructor_walk())
        {
            break;
        }
        owner = parent(owner)?;
    }
    let mut above = owner;
    for _ in 0..64 {
        above = parent(above)?;
        if !above.is_imported_stub() {
            return Some(owner.name.clone());
        }
    }
    None
}

/// #8648: can `new <leaf>(…)` complete with a `this` other than the instance
/// the allocator just handed out?
///
/// Exactly three things substitute the receiver, and all three are statically
/// decidable from the heritage chain:
///
/// * a constructor anywhere on the chain with a value-bearing `return` — the
///   `js_ctor_return_override` route, and the only way a Proxy or any other
///   foreign object can become the construction result;
/// * a native base (`native_extends`) or a heritage the compiler cannot resolve
///   (`extends_expr`, an id-only `extends` edge, a class this module never
///   declared), whose `super()` materializes an exotic object.
///
/// Conservative on every edge it cannot see: unknown answers `true`.
pub(crate) fn ctor_chain_can_replace_this(
    classes: &std::collections::HashMap<String, &perry_hir::Class>,
    leaf: &str,
) -> bool {
    let mut name = leaf.to_string();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..32 {
        // A cyclic heritage has been walked whole: every class on it passed.
        if !seen.insert(name.clone()) {
            return false;
        }
        let Some(class) = classes.get(&name).copied() else {
            return true;
        };
        if class.native_extends.is_some() || class.extends_expr.is_some() {
            return true;
        }
        if class
            .constructor
            .as_ref()
            .is_some_and(|ctor| ctor_body_has_value_return(&ctor.body))
        {
            return true;
        }
        // `extends` is a class id; `extends_name` is the textual parent. Only
        // the latter can be followed through `classes`, so an id-only edge is
        // treated as unknown.
        match class.extends_name.as_ref() {
            Some(parent) => name = parent.clone(),
            None if class.extends.is_some() => return true,
            None => return false,
        }
    }
    true
}

/// Does a constructor on the visible heritage chain of `leaf` carry a
/// value-bearing `return`? Then `new <leaf>(..)` may produce an object of any
/// layout, and no class-specific slot knowledge applies to its result.
pub(crate) fn ctor_chain_has_value_return(
    classes: &std::collections::HashMap<String, &perry_hir::Class>,
    leaf: &str,
) -> bool {
    let mut name = leaf.to_string();
    for _ in 0..32 {
        let Some(class) = classes.get(&name).copied() else {
            return false;
        };
        if class
            .constructor
            .as_ref()
            .is_some_and(|ctor| ctor_body_has_value_return(&ctor.body))
        {
            return true;
        }
        match class.extends_name.as_ref() {
            Some(parent) => name = parent.clone(),
            None => return false,
        }
    }
    false
}

/// The node:stream base `class` inherits through constructor-less parents. A
/// parent resolved to a program class (`Class::extends`) is that class,
/// whatever its name.
pub(super) fn node_stream_parent_kind(
    ctx: &FnCtx<'_>,
    class: &perry_hir::Class,
) -> Option<&'static str> {
    let mut cur = class;
    for _ in 0..=32 {
        let name = cur.extends_name.as_deref()?;
        if cur.extends.is_none() {
            match name {
                "Readable" => return Some("readable"),
                "Duplex" => return Some("duplex"),
                "Transform" => return Some("transform"),
                "PassThrough" => return Some("passthrough"),
                _ => {}
            }
        }
        if ctx.imported_class_ctors.contains_key(name) {
            return None;
        }
        cur = ctx.classes.get(name).copied()?;
        if cur.constructor.is_some() {
            return None;
        }
    }
    None
}

/// Collect every LocalId DECLARED (via `Stmt::Let`, incl. nested in compound
/// statements) within a constructor body. Used to detect the wall-44 inline
/// collision: a ctor local whose id is also a capture of the enclosing closure.
/// Mirrors `collect_let_ids` in `class_members.rs`.
pub(super) fn collect_decl_local_ids(
    stmts: &[perry_hir::Stmt],
    out: &mut std::collections::HashSet<u32>,
) {
    use perry_hir::Stmt;
    for s in stmts {
        match s {
            Stmt::Let { id, .. } => {
                out.insert(*id);
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_decl_local_ids(then_branch, out);
                if let Some(e) = else_branch {
                    collect_decl_local_ids(e, out);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                collect_decl_local_ids(body, out)
            }
            Stmt::For { init, body, .. } => {
                if let Some(init_stmt) = init
                    && let Stmt::Let { id, .. } = init_stmt.as_ref()
                {
                    out.insert(*id);
                }
                collect_decl_local_ids(body, out);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_decl_local_ids(body, out);
                if let Some(c) = catch {
                    collect_decl_local_ids(&c.body, out);
                }
                if let Some(f) = finally {
                    collect_decl_local_ids(f, out);
                }
            }
            Stmt::Switch { cases, .. } => {
                for case in cases {
                    collect_decl_local_ids(&case.body, out);
                }
            }
            Stmt::Labeled { body, .. } => {
                collect_decl_local_ids(std::slice::from_ref(body.as_ref()), out)
            }
            _ => {}
        }
    }
}

pub(crate) fn effective_constructor_param_count(ctx: &FnCtx<'_>, class: &Class) -> usize {
    if let Some(ctor) = class.constructor.as_ref() {
        return ctor.params.len();
    }
    let mut parent = class.extends_name.as_deref();
    while let Some(pname) = parent {
        if let Some(ctor) = ctx.imported_class_ctors.get(pname)
            && ctor.stops_constructor_walk()
        {
            return ctor.param_count;
        }
        match ctx.classes.get(pname).copied() {
            Some(pc) => {
                if let Some(pctor) = pc.constructor.as_ref() {
                    return pctor.params.len();
                }
                parent = pc.extends_name.as_deref();
            }
            None => break,
        }
    }
    0
}

/// True when the standalone `<class>_constructor` symbol exists (so the
/// recursion-guard / capture-collision redirect can call it instead of
/// inlining). Mirrors the lookup in `call_local_constructor_symbol`.
pub(crate) fn local_constructor_symbol_exists(ctx: &FnCtx<'_>, class: &Class) -> bool {
    let ctor_method_name = format!("{}_constructor", class.name);
    ctx.methods
        .contains_key(&(class.name.clone(), ctor_method_name))
}

/// #2768: true when the standalone `<class>_constructor` symbol's body reads
/// `new.target` — either the class's OWN ctor body, or an ancestor ctor body
/// it reaches through `super(...)`. The symbol is a separately compiled
/// function whose only `new.target` source is the runtime cell, and a
/// `super(...)` call inlines the parent ctor body into that same symbol, so an
/// ancestor that reads `new.target` (e.g. an abstract-class guard in a base)
/// still observes the cell. Gating the cell write on the WHOLE chain keeps
/// `new Child()` correct when only the inherited body reads `new.target`, while
/// a chain with no reader anywhere stays on the zero-overhead fast path. The
/// walk follows `extends_name` through the codegen class map. A runtime or
/// unresolved parent may read new.target, so it conservatively needs the cell;
/// only a fully inspected chain with no readers may omit it.
pub(crate) fn ctor_chain_uses_new_target(ctx: &FnCtx<'_>, class: &Class) -> bool {
    let reads = |c: &Class| {
        c.extends_expr.is_some()
            || c.constructor
                .as_ref()
                .is_some_and(|f| ctor_body_uses_new_target(&f.body))
    };
    if class.id == 0 || reads(class) {
        return true;
    }
    let mut child = class;
    let mut depth = 0;
    while let Some(parent_name) = child.extends_name.as_deref() {
        depth += 1;
        if depth > 64 {
            return true;
        }
        let Some(parent_id) = child.extends else {
            return true;
        };
        let Some(pc) = ctx.classes.get(parent_name).copied() else {
            return true;
        };
        if pc.id != parent_id || reads(pc) {
            return true;
        }
        child = pc;
    }
    false
}

/// ECMAScript constructor return-override, with the `undefined` case decided
/// **inline** (#7834).
///
/// Every `new` site has to apply the spec's return-override rule: a
/// constructor that returns an Object yields that object, `undefined` yields
/// the implicit `this`, and any other primitive yields `this` for a base
/// constructor or throws for a derived one. `js_ctor_return_override` decides
/// all three.
///
/// The overwhelmingly common case is the one it can answer from a single
/// 64-bit compare: a constructor with no `return <expr>` at all completes as
/// `undefined`, and the runtime's answer for `undefined` is *exactly*
/// `this_val` — `JSValue::is_undefined` is `bits == TAG_UNDEFINED`, and
/// `constructor_return_overrides_this(undefined)` is `false` at its first
/// `is_pointer()` test. Emitting that compare here turns a cross-crate call
/// into a never-taken branch: measured at 8.2% of `churn_alloc` and `push_cls`,
/// where the synthesized object-literal constructor's only `ret` is the
/// `TAG_UNDEFINED` constant.
///
/// The second compare is for a derived constructor compiled as a function,
/// which returns its `this`: the runtime's answer for `this` is `this`, and
/// rebinding the private brand from `this` to itself changes nothing (#17663).
///
/// The slow arm is byte-for-byte the previous emission, so derived-constructor
/// `TypeError`s, `return new Promise(…)`, arguments objects and arrays all keep
/// the runtime's answer. Skipping the call cannot lose a relocation either:
/// `js_ctor_return_override` is in `root_reload`'s no-reload set, so no live
/// value's address depends on having made it.
///
/// The enclosing body's run of family stores ends here
/// (`InlineCtorReturn::this_replaced`). A lowering that replaces `this` after
/// field stores of the same body must go through this function.
pub(crate) fn emit_ctor_return_override(
    ctx: &mut FnCtx<'_>,
    obj_box: &str,
    ctor_ret: &str,
    is_derived: bool,
) -> String {
    // The run's check proved the `this` from before the constructor that has
    // just completed. That one may have returned another object.
    if let Some(body) = ctx.inline_ctor_return.last_mut() {
        body.family_run = None;
        body.this_replaced = true;
    }
    let override_idx = ctx.new_block("ctor_ret.override");
    let merge_idx = ctx.new_block("ctor_ret.merge");
    let override_label = ctx.block_label(override_idx);
    let merge_label = ctx.block_label(merge_idx);
    let this_pred_label = ctx.block_label(ctx.current_block);
    {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(ctor_ret);
        let is_undef = blk.icmp_eq(crate::types::I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
        let this_bits = blk.bitcast_double_to_i64(obj_box);
        let is_this = blk.icmp_eq(crate::types::I64, &bits, &this_bits);
        let keeps = blk.or(crate::types::I1, &is_undef, &is_this);
        blk.cond_br(&keeps, &merge_label, &override_label);
    }
    ctx.current_block = override_idx;
    let is_derived_lit = if is_derived { "1" } else { "0" };
    let overridden = ctx.block().call(
        DOUBLE,
        "js_ctor_return_override",
        &[(DOUBLE, obj_box), (DOUBLE, ctor_ret), (I32, is_derived_lit)],
    );
    let override_pred_label = ctx.block_label(ctx.current_block);
    ctx.block().br(&merge_label);
    ctx.current_block = merge_idx;
    ctx.block().phi(
        DOUBLE,
        &[
            (obj_box, &this_pred_label),
            (&overridden, &override_pred_label),
        ],
    )
}
