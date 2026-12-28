//! String / Set / Map / URLSearchParams static-type predicates.
//!
//! Split out of `type_analysis.rs` (file-size gate). Pure code move.

use super::*;

use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, Expr};

use crate::expr::FnCtx;
use crate::type_analysis_class_fields::declared_field_type;

pub(crate) fn is_set_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::SetNew | Expr::SetNewFromArray(_) => true,
        Expr::LocalGet(id) => matches!(
            ctx.stable_local_type_proof(id),
            Some(HirType::Generic { base, .. }) if base == "Set"
        ),
        // `this.field` where the field is declared as `Set<T>` on the
        // enclosing class. Same rationale as is_map_expr.
        Expr::PropertyGet {
            object, property, ..
        } => {
            if let Some(cls_name) = receiver_class_name(ctx, object) {
                if let Some(cls) = ctx.classes.get(&cls_name) {
                    if let Some(field) = cls.fields.iter().find(|f| f.name == *property) {
                        return matches!(
                            field.ty,
                            HirType::Generic { ref base, .. } if base == "Set"
                        );
                    }
                }
            }
            false
        }
        _ => false,
    }
}

/// True when the declared receiver type is TypeScript's structural
/// `ReadonlySet<T>` interface.
///
/// This is deliberately separate from [`is_set_expr`]. A `ReadonlySet<T>`
/// annotation does not prove that the value has Perry's native `SetHeader`
/// layout: an ordinary object can implement the interface. Callers must use a
/// runtime-branded operation with a normal method-dispatch fallback.
pub(crate) fn is_readonly_set_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        // Unlike native-layout lowering, this is only a guarded candidate:
        // the runtime helper preserves generic dispatch on a brand miss. A
        // declared hint therefore remains useful even for reassigned locals.
        Expr::LocalGet(id) => ctx.local_type_hint(id).is_some_and(type_is_readonly_set),
        Expr::PropertyGet {
            object, property, ..
        } => static_type_of(ctx, object).is_some_and(|owner_ty| {
            type_may_declare_readonly_set_field(ctx, &owner_ty, property, 0)
        }),
        _ => false,
    }
}

/// True when a declared type says that the expression is a `Map<K, V>` or
/// `ReadonlyMap<K, V>`, but does not by itself prove Perry's native Map
/// layout.
///
/// In particular this retains a useful candidate through nested structural
/// fields such as `this.ctx.entityToArchetype`. Callers must use a branded
/// runtime operation with ordinary method dispatch on a brand miss.
pub(crate) fn is_declared_map_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::LocalGet(id) => ctx.local_type_hint(id).is_some_and(type_is_declared_map),
        Expr::PropertyGet {
            object, property, ..
        } => static_type_of(ctx, object).is_some_and(|owner_ty| {
            type_may_declare_collection_field(ctx, &owner_ty, property, type_is_declared_map, 0)
        }),
        _ => false,
    }
}

#[inline]
fn type_is_declared_map(ty: &HirType) -> bool {
    matches!(
        ty,
        HirType::Generic { base, .. } if base == "Map" || base == "ReadonlyMap"
    )
}

#[inline]
fn type_is_readonly_set(ty: &HirType) -> bool {
    matches!(ty, HirType::Generic { base, .. } if base == "ReadonlySet")
}

/// Look through a nullable/union owner claim for a field declared as
/// `ReadonlySet<T>`. This is a dispatch candidate, not a layout proof: a false
/// positive only reaches `js_readonly_set_has`, whose brand miss performs the
/// original method call. That lets `Archetype | undefined` retain the useful
/// candidate without weakening nullish, proxy, subclass, or structural-object
/// semantics.
fn type_may_declare_readonly_set_field(
    ctx: &FnCtx<'_>,
    owner_ty: &HirType,
    property: &str,
    depth: usize,
) -> bool {
    type_may_declare_collection_field(ctx, owner_ty, property, type_is_readonly_set, depth)
}

fn type_may_declare_collection_field(
    ctx: &FnCtx<'_>,
    owner_ty: &HirType,
    property: &str,
    matches_collection: fn(&HirType) -> bool,
    depth: usize,
) -> bool {
    if depth > 32 {
        return false;
    }
    match owner_ty {
        HirType::Union(variants) => variants.iter().any(|variant| {
            !matches!(variant, HirType::Null | HirType::Void | HirType::Never)
                && type_may_declare_collection_field(
                    ctx,
                    variant,
                    property,
                    matches_collection,
                    depth + 1,
                )
        }),
        HirType::Named(name) | HirType::Generic { base: name, .. } => {
            if let Some(class) = ctx.classes.get(name) {
                if let Some(field) = class.fields.iter().find(|field| field.name == property) {
                    return matches_collection(&field.ty);
                }
                if let Some(parent) = class.extends_name.as_deref() {
                    return type_may_declare_collection_field(
                        ctx,
                        &HirType::Named(parent.to_string()),
                        property,
                        matches_collection,
                        depth + 1,
                    );
                }
            }
            if let Some(iface) = ctx.interfaces.get(name) {
                if let Some(field) = iface.properties.iter().find(|field| field.name == property) {
                    return matches_collection(&field.ty);
                }
                if iface.extends.iter().any(|parent| {
                    type_may_declare_collection_field(
                        ctx,
                        parent,
                        property,
                        matches_collection,
                        depth + 1,
                    )
                }) {
                    return true;
                }
            }
            matches!(
                ctx.type_aliases.get(name),
                Some(HirType::Object(object))
                    if object
                        .properties
                        .get(property)
                        .is_some_and(|field| matches_collection(&field.ty))
            )
        }
        HirType::Object(object) => object
            .properties
            .get(property)
            .is_some_and(|field| matches_collection(&field.ty)),
        _ => false,
    }
}

pub(crate) fn set_static_type_args<'a>(ctx: &'a FnCtx<'_>, e: &Expr) -> Option<&'a [HirType]> {
    match e {
        Expr::LocalGet(id)
            if matches!(
                ctx.stable_local_type_proof(id),
                Some(HirType::Generic { base, .. }) if base == "Set"
            ) =>
        {
            match ctx.local_type_hint(id) {
                Some(HirType::Generic { base, type_args }) if base == "Set" => {
                    Some(type_args.as_slice())
                }
                _ => None,
            }
        }
        Expr::PropertyGet {
            object, property, ..
        } => {
            let cls_name = receiver_class_name(ctx, object)?;
            let cls = ctx.classes.get(&cls_name)?;
            let field = cls.fields.iter().find(|f| f.name == *property)?;
            match &field.ty {
                HirType::Generic { base, type_args } if base == "Set" => Some(type_args.as_slice()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Issue #650: detect URLSearchParams receivers for `sp.size` property
/// access. URLSearchParams is allocated as a generic ObjectHeader; the
/// type system tracks it as `HirType::Named("URLSearchParams")`. Used by
/// the codegen `Expr::PropertyGet { property: "size" }` arm to route
/// through `js_url_search_params_size` instead of returning undefined.
pub(crate) fn is_url_search_params_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::UrlSearchParamsNew(_) => true,
        Expr::LocalGet(id) => matches!(
            ctx.stable_local_type_proof(id),
            Some(HirType::Named(name))
                if name == "URLSearchParams" && !ctx.classes.contains_key(name)
        ),
        Expr::UrlGetSearchParams(_) => true,
        // `urlInstance.searchParams` — the HIR keeps this as a generic
        // PropertyGet (the URL HIR variant only fires for direct typed
        // receivers in `lower_member`). Detect the chained access here
        // so `url.searchParams.size` works without an intermediate let.
        Expr::PropertyGet {
            object, property, ..
        } if property == "searchParams" => {
            if let Expr::LocalGet(id) = object.as_ref() {
                return matches!(
                    ctx.stable_local_type_proof(id),
                    Some(HirType::Named(name))
                        if name == "URL" && !ctx.classes.contains_key(name)
                );
            }
            matches!(object.as_ref(), Expr::UrlNew { .. })
        }
        _ => false,
    }
}

/// #6710: True when `name` is a user class that (transitively) extends the
/// builtin `URLSearchParams` — `class ReadonlyURLSearchParams extends
/// URLSearchParams` (Next.js), `class B extends ReadonlyURLSearchParams`, …
/// `URLSearchParams` itself returns false: a directly-typed receiver is lowered
/// statically (`Expr::UrlSearchParams*`) and must not be treated as a subclass.
/// Shared by the codegen carve-outs that route a subclass instance's inherited
/// surface (methods, `.size`, iteration) onto its hidden native backing.
pub(crate) fn class_name_extends_url_search_params(ctx: &FnCtx<'_>, name: &str) -> bool {
    if name == "URLSearchParams" {
        return false;
    }
    let mut cur = Some(name.to_string());
    let mut depth = 0usize;
    while let Some(c) = cur {
        if depth > 32 {
            break;
        }
        match ctx.classes.get(&c) {
            Some(cd) => {
                if crate::lower_call::builtin_parent_name(ctx, cd) == Some("URLSearchParams") {
                    return true;
                }
                cur = cd.extends_name.clone();
            }
            // Reached a name codegen doesn't track — it may be the builtin
            // `URLSearchParams` heritage itself.
            None => return c == "URLSearchParams",
        }
        depth += 1;
    }
    false
}

/// Expr form of [`class_name_extends_url_search_params`] — resolves the
/// receiver's class name first, then walks its heritage.
pub(crate) fn is_url_search_params_subclass_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    receiver_class_name(ctx, e).is_some_and(|n| class_name_extends_url_search_params(ctx, &n))
}

pub(crate) fn is_map_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::MapNew | Expr::MapNewFromArray(_) => true,
        Expr::LocalGet(id) => matches!(
            ctx.stable_local_type_proof(id),
            Some(HirType::Generic { base, .. }) if base == "Map"
        ),
        // `this.field` where the field is declared as `Map<K, V>` on
        // the enclosing class. Needed so `this.handlers.set(...)` /
        // `this.handlers.get(...)` inside class methods dispatch
        // through the Map fast path instead of the dynamic field-set
        // fallback.
        Expr::PropertyGet {
            object, property, ..
        } => {
            if let Some(cls_name) = receiver_class_name(ctx, object) {
                if let Some(cls) = ctx.classes.get(&cls_name) {
                    if let Some(field) = cls.fields.iter().find(|f| f.name == *property) {
                        return matches!(
                            field.ty,
                            HirType::Generic { ref base, .. } if base == "Map"
                        );
                    }
                }
            }
            false
        }
        _ => false,
    }
}

pub(crate) fn map_static_type_args<'a>(ctx: &'a FnCtx<'_>, e: &Expr) -> Option<&'a [HirType]> {
    match e {
        Expr::LocalGet(id)
            if matches!(
                ctx.stable_local_type_proof(id),
                Some(HirType::Generic { base, .. }) if base == "Map"
            ) =>
        {
            match ctx.local_type_hint(id) {
                Some(HirType::Generic { base, type_args }) if base == "Map" => {
                    Some(type_args.as_slice())
                }
                _ => None,
            }
        }
        Expr::PropertyGet {
            object, property, ..
        } => {
            let cls_name = receiver_class_name(ctx, object)?;
            let cls = ctx.classes.get(&cls_name)?;
            let field = cls.fields.iter().find(|f| f.name == *property)?;
            match &field.ty {
                HirType::Generic { base, type_args } if base == "Map" => Some(type_args.as_slice()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Stricter variant of `is_string_expr` that requires the type to be
/// definitely `String` — unions are NOT treated as strings. Used in the
/// string-concat fast path where dispatching through the string-only
/// codegen on a non-string union value produces garbage (e.g. masking an
/// f64 number's bits with POINTER_MASK yields a null pointer).
///
/// For JS `+` semantics on a union of string and number, the correct
/// behavior depends on the runtime value: `1 + "foo"` concatenates,
/// `1 + 42` adds. The generic numeric-add path (with `js_number_coerce`
/// fallback) handles narrowed-numeric cases correctly and is safer than
/// the string path when the value might actually be a number.
pub(crate) fn is_definitely_string_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::String(_) | Expr::WtfString(_) => true,
        Expr::LocalGet(id) => matches!(
            ctx.local_type_hint(id),
            Some(HirType::String | HirType::StringLiteral(_))
        ),
        Expr::PathToNamespacedPath(path) => is_definitely_string_expr(ctx, path),
        Expr::PathWin32 {
            method: perry_hir::PathWin32Method::ToNamespacedPath,
            args,
        } => args
            .first()
            .is_some_and(|arg| is_definitely_string_expr(ctx, arg)),
        Expr::StringCoerce(_)
        | Expr::TemplateStringCoerce(_)
        | Expr::TypeOf(_)
        | Expr::ArrayJoin { .. }
        | Expr::JsonStringify(_)
        | Expr::JsonStringifyPretty { .. }
        | Expr::JsonStringifyFull(..)
        | Expr::StringFromCodePoint(_)
        | Expr::StringFromCharCode(_)
        | Expr::StringFromCharCodeSpread(_)
        | Expr::StringRaw { .. }
        | Expr::FsReadFileSync(_)
        | Expr::PathSep
        | Expr::PathDelimiter
        | Expr::PathJoin(..)
        | Expr::PathDirname(_)
        | Expr::PathBasename(_)
        | Expr::PathExtname(_)
        | Expr::PathResolve(_)
        | Expr::PathNormalize(_)
        | Expr::PathResolveJoin(..)
        | Expr::PathWin32Join(..)
        | Expr::PathWin32 {
            method:
                perry_hir::PathWin32Method::Dirname
                | perry_hir::PathWin32Method::Basename
                | perry_hir::PathWin32Method::BasenameExt
                | perry_hir::PathWin32Method::Extname
                | perry_hir::PathWin32Method::Normalize
                | perry_hir::PathWin32Method::Format
                | perry_hir::PathWin32Method::Relative
                | perry_hir::PathWin32Method::Resolve
                | perry_hir::PathWin32Method::ResolveJoin,
            ..
        }
        | Expr::ProcessVersion
        | Expr::ProcessCwd
        | Expr::ProcessTitle
        | Expr::OsArch
        | Expr::OsType
        | Expr::OsPlatform
        | Expr::OsRelease
        | Expr::OsHostname
        | Expr::OsEOL
        | Expr::OsDevNull
        | Expr::OsEndianness
        | Expr::OsMachine
        | Expr::OsVersion => true,
        // A user-defined toString can return any value. Only a string
        // or numeric receiver supports the string result inference here.
        Expr::Call { callee, .. } | Expr::RegionCall { callee, .. }
            if matches!(
                callee.as_ref(),
                Expr::PropertyGet { property, object, .. } if matches!(
                    property.as_str(),
                    "toString" | "toLowerCase" | "toUpperCase" | "trim"
                        | "trimStart" | "trimEnd" | "slice" | "substring"
                        | "substr" | "charAt" | "repeat" | "replace"
                        | "replaceAll" | "padStart" | "padEnd" | "concat"
                        | "normalize" | "toFixed" | "toPrecision" | "toExponential"
                ) && (property != "toString" || is_definitely_string_expr(ctx, object)
                    || is_numeric_expr(ctx, object))
            ) =>
        {
            true
        }
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => is_definitely_string_expr(ctx, left) || is_definitely_string_expr(ctx, right),
        // Ternary `cond ? a : b` is definitely a string when BOTH
        // branches are definitely strings. Without this, code like
        //   (d ? "D" : "") + (v ? "V" : "")
        // misses the string-concat fast path because each ternary is
        // typed as Any, the `+` falls through to numeric Add, both
        // operands get js_number_coerce'd (string → NaN), and the
        // result prints as "NaN" instead of the concatenation.
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => is_definitely_string_expr(ctx, then_expr) && is_definitely_string_expr(ctx, else_expr),
        Expr::PropertyGet {
            object, property, ..
        } if is_process_namespace_version_property(object, property) => true,
        _ => false,
    }
}

/// True when a DECLARATION says this expression is a `string`: a `string`
/// field on a class, interface or object-type alias (`this.tag`, `r.kind`), a
/// method whose declared return type is `string`, an element of a `string[]`.
///
/// This is deliberately NOT folded into [`is_definitely_string_expr`], and the
/// distinction is the whole point. Perry does not enforce annotations at
/// runtime, so a declaration is evidence, not proof — the same gap #7831 is
/// closing on the numeric side, where a declared-`number` field that actually
/// held a string made `fadd` propagate the string's NaN payload and
/// `typeof (v * 2)` answer `"string"`.
///
/// So this predicate has exactly ONE consumer: the two-operand
/// `a + b` concat in `expr::binary`, which lowers to `js_string_concat_box`.
/// That helper tag-dispatches both operands and hands ANY non-string pair
/// straight to `js_dynamic_string_or_number_add`, so every combination of
/// runtime values — string+string, string+number, number+number — produces
/// exactly the result the dynamic path would have produced. The declaration
/// therefore selects a *lowering*, never an *answer*.
///
/// The places that must NOT use it, and why:
/// - the `l ^ r` arm of `+` lowers through `js_string_concat_value` /
///   `js_value_concat_string`, which take an already-unboxed `StringHeader*`
///   and cannot tell a lie from a string;
/// - the N-way chain fold formats each part as a string, so an all-declared
///   chain of numbers would concatenate where the spec adds;
/// - the `Map` string-key fast paths in `expr::math_simple` key a lookup on
///   the claim.
///
/// Each of those keeps [`is_definitely_string_expr`] — but note that predicate
/// is NOT purely structural either, which is #7837: its `LocalGet` arm trusts
/// `let s: string`, and its `.toString()` / `.slice()` / … arm matches on the
/// method NAME with no look at the receiver. Use
/// [`string_value_is_runtime_guaranteed`] below when what you need is a claim
/// about the bits.
pub(crate) fn is_declared_string_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if is_definitely_string_expr(ctx, e) {
        return true;
    }
    if let Expr::LocalGet(id) = e {
        return matches!(
            ctx.local_type_hint(id),
            Some(HirType::String | HirType::StringLiteral(_))
        );
    }
    if let Expr::PropertyGet {
        object, property, ..
    } = e
    {
        if matches!(
            super::refine::declared_property_type_from_annotation(ctx, object, property),
            Some(HirType::String | HirType::StringLiteral(_))
        ) {
            return true;
        }
    }
    matches!(
        e,
        Expr::PropertyGet { .. }
            | Expr::Call { .. }
            | Expr::RegionCall { .. }
            | Expr::IndexGet { .. }
            | Expr::RegionOut { .. }
    ) && matches!(
        static_type_of(ctx, e),
        Some(HirType::String) | Some(HirType::StringLiteral(_))
    )
}

/// Does this expression's string-ness say something about the BITS, or is it
/// just an erased TypeScript annotation repeated back? (#7837)
///
/// `is_definitely_string_expr` mixes two very different kinds of evidence.
/// Most of its arms name a runtime entry point that CONSTRUCTS a string —
/// a literal, `String(x)`, `JSON.stringify`, `path.join`, `os.arch()`. Those
/// are proofs. Two are not:
///
/// * **`LocalGet`** trusts `let s: string`, and Perry does not enforce
///   declared types at runtime (CLAUDE.md, Known Limitations). `const s:
///   string = (42 as any)` type-checks and puts a number in the slot.
/// * **the `.toString()` / `.slice()` / `.replace()` … arm** matches on the
///   METHOD NAME alone, with no look at the receiver. `Array.prototype.slice`
///   returns an array; `({toString(){return 5}}).toString()` returns a number.
///
/// This answers `true` only for the first kind, so `+` can keep the concat
/// lowering where the string is real and dispatch on the tag where it is a
/// claim. The whitelist is deliberately **closed**: an arm nobody has thought
/// about answers `false` and gets guarded, which costs one predictable
/// compare, whereas defaulting the other way costs a silent wrong answer.
pub(crate) fn string_value_is_runtime_guaranteed(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if crate::expr::string_window::proves_index_string(ctx, e) {
        return true;
    }
    match e {
        Expr::LocalGet(id) => matches!(
            ctx.stable_local_type_proof(id),
            Some(HirType::String | HirType::StringLiteral(_))
        ),
        Expr::String(_)
        | Expr::WtfString(_)
        | Expr::StringCoerce(_)
        | Expr::TemplateStringCoerce(_)
        | Expr::TypeOf(_)
        | Expr::ArrayJoin { .. }
        | Expr::JsonStringify(_)
        | Expr::JsonStringifyPretty { .. }
        | Expr::JsonStringifyFull(..)
        | Expr::StringFromCodePoint(_)
        | Expr::StringFromCharCode(_)
        | Expr::StringFromCharCodeSpread(_)
        | Expr::StringRaw { .. }
        | Expr::FsReadFileSync(_)
        | Expr::PathSep
        | Expr::PathDelimiter
        | Expr::PathJoin(..)
        | Expr::PathDirname(_)
        | Expr::PathBasename(_)
        | Expr::PathExtname(_)
        | Expr::PathResolve(_)
        | Expr::PathNormalize(_)
        | Expr::PathResolveJoin(..)
        | Expr::PathWin32Join(..)
        | Expr::PathToNamespacedPath(_)
        | Expr::PathWin32 {
            method:
                perry_hir::PathWin32Method::ToNamespacedPath
                | perry_hir::PathWin32Method::Dirname
                | perry_hir::PathWin32Method::Basename
                | perry_hir::PathWin32Method::BasenameExt
                | perry_hir::PathWin32Method::Extname
                | perry_hir::PathWin32Method::Normalize
                | perry_hir::PathWin32Method::Format
                | perry_hir::PathWin32Method::Relative
                | perry_hir::PathWin32Method::Resolve
                | perry_hir::PathWin32Method::ResolveJoin,
            ..
        }
        | Expr::ProcessVersion
        | Expr::ProcessCwd
        | Expr::ProcessTitle
        | Expr::OsArch
        | Expr::OsType
        | Expr::OsPlatform
        | Expr::OsRelease
        | Expr::OsHostname
        | Expr::OsEOL
        | Expr::OsDevNull
        | Expr::OsEndianness
        | Expr::OsMachine
        | Expr::OsVersion => true,
        // A string METHOD is a proof only when the receiver is one: every name
        // in `is_definitely_string_expr`'s list also exists on `Array` or on a
        // user object, where it returns something else entirely.
        Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => match callee.as_ref() {
            Expr::PropertyGet {
                object, property, ..
            } if matches!(
                property.as_str(),
                "toString"
                    | "toLowerCase"
                    | "toUpperCase"
                    | "trim"
                    | "trimStart"
                    | "trimEnd"
                    | "slice"
                    | "substring"
                    | "substr"
                    | "charAt"
                    | "repeat"
                    | "replace"
                    | "replaceAll"
                    | "padStart"
                    | "padEnd"
                    | "concat"
                    | "normalize"
                    | "toFixed"
                    | "toPrecision"
                    | "toExponential"
            ) =>
            {
                string_value_is_runtime_guaranteed(ctx, object)
            }
            _ => false,
        },
        // `a + b` really is a string whenever ONE side really is: the spec's
        // `+` concatenates on either operand being a string, whatever the
        // other holds.
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => {
            string_value_is_runtime_guaranteed(ctx, left)
                || string_value_is_runtime_guaranteed(ctx, right)
        }
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            string_value_is_runtime_guaranteed(ctx, then_expr)
                && string_value_is_runtime_guaranteed(ctx, else_expr)
        }
        Expr::PropertyGet {
            object, property, ..
        } if is_process_namespace_version_property(object, property) => true,
        Expr::PropertyGet { .. } | Expr::IndexGet { .. } | Expr::RegionOut { .. } => matches!(
            crate::lower_call::guarded_path_type(ctx, e),
            Some(HirType::String | HirType::StringLiteral(_))
        ),
        _ => false,
    }
}

/// The expression reads as a string to `is_definitely_string_expr`, but the
/// only evidence is a declared type or a receiver-blind name guess (#7837).
///
/// The string mirror of `numeric_proof_is_declared_only` (#7773/#7831), and
/// the same policy: **a static type selects a lowering, never an answer.**
pub(crate) fn string_proof_is_declared_only(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    is_definitely_string_expr(ctx, e) && !string_value_is_runtime_guaranteed(ctx, e)
}

/// A value that is a string by its declared type only: `list[i]` with `list`
/// declared a `string[]` or a `string`, and the result of a string method on
/// such a value. Nothing checks a store into the array, and either read is
/// `undefined` past the end, so a lowering that uses this tests the tag of the
/// value. It asks the type of the receiver of a read, not of the read like
/// [`is_declared_string_expr`], to cover `text[i]`. [`is_string_expr`] is false
/// for each of these values.
pub(crate) fn is_string_claim(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if let Some(receiver) = string_method_receiver(e) {
        return is_string_claim(ctx, receiver);
    }
    let (Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. }) = e else {
        return false;
    };
    match static_type_of(ctx, object) {
        Some(HirType::String) => true,
        Some(HirType::Array(element)) => matches!(*element, HirType::String),
        _ => false,
    }
}

/// A string by proof or by claim: for a lowering that tests the tag of the
/// value, and so needs no proof.
pub(crate) fn reads_as_string(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    is_string_expr(ctx, e) || is_string_claim(ctx, e)
}

/// `r` of a call `r.trim()`, of a string method that returns a string.
pub(super) fn string_method_receiver(e: &Expr) -> Option<&Expr> {
    let (Expr::Call { callee, .. } | Expr::RegionCall { callee, .. }) = e else {
        return None;
    };
    let Expr::PropertyGet {
        property, object, ..
    } = callee.as_ref()
    else {
        return None;
    };
    matches!(
        property.as_str(),
        "toString"
            | "toLowerCase"
            | "toUpperCase"
            | "trim"
            | "trimStart"
            | "trimEnd"
            | "slice"
            | "substring"
            | "substr"
            | "charAt"
            | "repeat"
            | "replace"
            | "replaceAll"
            | "padStart"
            | "padEnd"
            | "concat"
            | "normalize"
            | "at"
            | "toWellFormed"
    )
    .then_some(object)
}

/// A property key that reads as a string, but may hold any value: no string is
/// constructed for it. An element is one whatever its array was made from.
pub(crate) fn is_claimed_string_key(ctx: &FnCtx<'_>, key: &Expr) -> bool {
    is_string_claim(ctx, key) || !string_value_is_runtime_guaranteed(ctx, key)
}

/// Resolve the declared type of `<object>.<field>` when `object` is a
/// known user class or interface that declares (or inherits) a field
/// named `field`. Returns `None` when the receiver isn't a tracked
/// class/interface, or when no such field is declared on it.
///
/// Used to keep name-only field heuristics (the Error `.message` /
/// `.stack` / `.name` string assumption) from hijacking a user class
/// whose own field happens to share that name with a non-string type
/// (e.g. `effect`'s `RedBlackTreeIterator.stack: Array<...>` — #321).
pub(crate) fn is_string_expr(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::String(_) | Expr::WtfString(_) => true,
        Expr::LocalGet(id) => {
            match ctx.stable_local_type_proof(id) {
                Some(HirType::String | HirType::StringLiteral(_)) => true,
                // Union(String, Null/Void) — nullable strings are still
                // strings at runtime when non-null. The ?. and != null
                // guard paths lower the non-null case through the string
                // method dispatch. Without this, `(s: string | null).
                // toUpperCase()` fell through to the generic path and
                // returned undefined. Any other member (`string | number`)
                // can be a non-string at runtime: `a < b` on two such
                // numbers compared their decimal strings (`20 < 3`).
                Some(HirType::Union(members)) => {
                    let is_string =
                        |m: &HirType| matches!(m, HirType::String | HirType::StringLiteral(_));
                    members.iter().any(is_string)
                        && members
                            .iter()
                            .all(|m| is_string(m) || matches!(m, HirType::Null | HirType::Void))
                }
                _ => false,
            }
        }
        // Enum string members lower to string literals at the use
        // site, so a comparison like `c === Color.Red` should fire
        // the string equality fast path.
        Expr::EnumMember { enum_name, member_name } => {
            matches!(
                ctx.enums.get(&(enum_name.clone(), member_name.clone())),
                Some(perry_hir::EnumValue::String(_))
            )
        }
        Expr::Binary { op: BinaryOp::Add, left, right, .. } => {
            is_string_expr(ctx, left) || is_string_expr(ctx, right)
        }
        Expr::PathToNamespacedPath(path) => is_definitely_string_expr(ctx, path),
        Expr::PathWin32 {
            method: perry_hir::PathWin32Method::ToNamespacedPath,
            args,
        } => args
            .first()
            .is_some_and(|arg| is_definitely_string_expr(ctx, arg)),
        // String coerce, JSON.stringify, ArrayJoin, etc. all return
        // strings.
        Expr::StringCoerce(_) | Expr::TemplateStringCoerce(_)
        | Expr::TypeOf(_)
        | Expr::ArrayJoin { .. }
        | Expr::JsonStringifyFull(..)
        | Expr::FsReadFileSync(_)
        | Expr::PathJoin(..)
        | Expr::PathDirname(_)
        | Expr::PathBasename(_)
        | Expr::PathExtname(_)
        | Expr::PathResolve(_)
        | Expr::PathNormalize(_)
        | Expr::PathResolveJoin(..)
        | Expr::PathWin32Join(..)
        | Expr::PathWin32 {
            method:
                perry_hir::PathWin32Method::Dirname
                | perry_hir::PathWin32Method::Basename
                | perry_hir::PathWin32Method::BasenameExt
                | perry_hir::PathWin32Method::Extname
                | perry_hir::PathWin32Method::Normalize
                | perry_hir::PathWin32Method::Format
                | perry_hir::PathWin32Method::Relative
                | perry_hir::PathWin32Method::Resolve
                | perry_hir::PathWin32Method::ResolveJoin,
            ..
        } => true,
        // String.fromCodePoint(...) / String.fromCharCode(...) / str.at(i)
        // / RegExp.source|flags — all produce string handles.
        Expr::StringFromCodePoint(_)
        | Expr::StringFromCharCode(_)
        | Expr::StringFromCharCodeSpread(_)
        | Expr::StringRaw { .. }
        | Expr::StringAt { .. }
        // Date.prototype.to*String() → string
        | Expr::DateToString(_)
        | Expr::DateToDateString(_)
        | Expr::DateToTimeString(_)
        | Expr::DateToUTCString(_)
        | Expr::DateToLocaleString(_)
        | Expr::DateToLocaleDateString(_)
        | Expr::DateToLocaleTimeString(_)
        | Expr::DateToISOString(_)
        | Expr::DateToJSON(_)
        // node:path constants
        | Expr::PathSep
        | Expr::PathDelimiter
        // JSON.stringify returns a string. #853: `JsonStringifyFull(..)`
        // is already enumerated in the earlier (line ~878) arm — listing
        // it again here was dead.
        | Expr::JsonStringify(_)
        | Expr::JsonStringifyPretty { .. } => true,
        // process.* / os.* string-returning accessors. These lower to runtime
        // calls that return raw StringHeader* pointers, NaN-boxed with STRING_TAG
        // in expr.rs. Without this, `process.version.startsWith('v')` falls
        // through to the generic native method dispatch and returns undefined.
        Expr::ProcessVersion
        | Expr::ProcessCwd
        | Expr::ProcessTitle
        | Expr::OsArch
        | Expr::OsType
        | Expr::OsPlatform
        | Expr::OsRelease
        | Expr::OsHostname
        | Expr::OsEOL
        | Expr::OsDevNull
        | Expr::OsEndianness
        | Expr::OsMachine
        | Expr::OsVersion => true,
        // A chained string method needs evidence about the receiver.
        Expr::Call { callee, .. } | Expr::RegionCall { callee, .. }
            if string_method_receiver(e).is_some_and(|object| {
                is_string_expr(ctx, object)
                    || matches!(
                        callee.as_ref(),
                        Expr::PropertyGet { property, .. } if property == "toString"
                    ) && is_numeric_expr(ctx, object)
            }) =>
        {
            true
        }
        // Error instance field access — e.message / e.stack / e.name
        // all route through the runtime's GC_TYPE_ERROR dispatch and
        // return string pointers. Recognize them so chained calls like
        // `e.stack!.includes("...")` hit the string method fast path.
        //
        // BUT this name-only heuristic must NOT hijack a user class /
        // interface whose own field happens to be called `stack` /
        // `name` / `message` with a non-string declared type. The
        // RedBlackTreeIterator in `effect` has `readonly stack:
        // Array<Node<K,V>>`; without this guard `this.stack[i]` was
        // mis-lowered as a string `char_at` (garbage element reads →
        // null SortedSet iteration, #321). When the receiver resolves
        // to a concrete declared field type, defer to it; only fall
        // back to the Error-string assumption when the receiver's type
        // is genuinely unknown (a real caught `Error`/`unknown`/`any`).
        Expr::PropertyGet { object, property, .. }
            // `.stack` excluded — may be an array via `Error.prepareStackTrace`.
            if matches!(property.as_str(), "message" | "name") =>
        {
            // If the receiver is a known user class / interface that
            // *declares* a field with this name, that field's declared
            // type wins over the name-only Error heuristic.
            if let Some(declared) = declared_field_type(ctx, object, property) {
                return matches!(declared, HirType::String);
            }
            // Otherwise it's an Error-shaped property (caught `e`,
            // `unknown`/`any`, or an untracked receiver) → string.
            true
        }
        // Namespace `node:process` exports share the same runtime process
        // surface as bare `process`. Keep the string method dispatch
        // available for namespace imports:
        // `import * as process from "node:process"; process.version.startsWith("v")`.
        Expr::PropertyGet { object, property, .. }
            if is_process_namespace_version_property(object, property) =>
        {
            true
        }
        // PropertyGet on a known class field with declared type String.
        Expr::PropertyGet { object, property, .. } => {
            let Some(class_name) = receiver_class_name(ctx, object) else {
                return false;
            };
            let Some(class) = ctx.classes.get(&class_name) else {
                return false;
            };
            class
                .fields
                .iter()
                .find(|f| f.name == *property)
                .map(|f| matches!(f.ty, HirType::String))
                .unwrap_or(false)
        }
        // `crypto.createHash(alg).update(data).digest(enc)` chain — only
        // when an encoding is given. Recognized so chained `.length` /
        // `.includes` / `===` on the resulting hex/base64 string hit the
        // string fast paths. The no-arg `digest()` returns a Buffer, not a
        // string, so it must NOT be classified here — otherwise
        // `digest().toString('hex')` skips the buffer encoding path and
        // mis-reads the bytes as Latin-1 (#1353).
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
            if crypto_digest_call_result(callee, args)
                == Some(super::refine::CryptoDigestResult::String) =>
        {
            true
        }
        // atob/btoa always return strings.
        Expr::Atob(_) | Expr::Btoa(_) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
