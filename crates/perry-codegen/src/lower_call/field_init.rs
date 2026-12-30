//! Recursive field-initializer application for `new ClassName(...)`.
//!
//! Extracted from `new.rs` (pure move, no behavior change) to keep that
//! file under the 2,000-LOC CI size gate. Holds the `FieldInitMode` enum
//! and `apply_field_initializers_recursive`, which walks a class's
//! inheritance chain and installs each class's field initializers onto
//! `this` per the requested mode.

use anyhow::Result;
use perry_hir::{Expr, Stmt};

use crate::expr::{FnCtx, lower_expr};
use crate::nanbox::{POINTER_MASK_I64, double_literal};
use crate::types::{DOUBLE, I32, I64, PTR};

/// Monomorphization changes the instance layout, not the lexical private-name
/// environment. Its guards and private storage keys still name the original
/// declaration (#11183). Follow only specialization edges: a subclass's own
/// private names must remain distinct from those of its base class.
fn private_element_class_id(ctx: &FnCtx<'_>, class_name: &str) -> u32 {
    let mut declaring_name = class_name;
    // A valid origin chain is acyclic and cannot be longer than the class map.
    for _ in 0..ctx.classes.len() {
        let Some(origin) = ctx
            .classes
            .get(declaring_name)
            .and_then(|class| class.specialized_from.as_deref())
        else {
            break;
        };
        declaring_name = origin;
    }
    ctx.class_ids.get(declaring_name).copied().unwrap_or(0)
}

/// The field name a constructor-prologue statement assigns from a plain
/// parameter, or `None` if the statement is not of that shape.
///
/// **Two HIR shapes mean the same thing here, and matching only one of them is
/// what #7512 was** (`new Node(v, w)` measured 63% slower than the equivalent
/// `{v, w}` literal, the reverse of the expected ordering):
///
/// - `Expr::PropertySet` is what the compiler SYNTHESIZES. Every anon-shape
///   object-literal constructor (`lower/context.rs::mint_anon_shape_class`)
///   and the destructuring lowering emit it directly.
/// - `Expr::PutValueSet` is what USER SOURCE lowers to. `lower_expr`'s
///   assignment arm (`perry-hir/src/lower/lower_expr/assignment.rs`) turns
///   *every* source-level `obj.prop = value` — `this.v = v` in a hand-written
///   constructor included — into the spec `PutValue` node. Nothing a user can
///   type produces `Expr::PropertySet`.
///
/// So #7469's elision, which only ever matched `PropertySet`, fired on the
/// synthesized literal ctor and was structurally unreachable for the declared
/// class it was documented as covering. The class paid two extra full
/// class-field-set IC diamonds per construction — a guard call plus a
/// by-name `js_class_field_set_fallback` each, since a fresh instance has no
/// typed-shape descriptor yet and the raw-f64 guard therefore cannot pass —
/// writing a compile-time-constant `undefined` that the next two statements
/// overwrite.
///
/// The proof obligation is identical for both shapes and is entirely about the
/// *operand* expressions, not the store opcode: neither `This` nor any RHS
/// [`prologue_rhs_cannot_observe_this`] admits can observe `this`, so the
/// assignment is reached before anything that could read the field.
///
/// **What the elided write is NOT** (the obvious objection, and it is
/// measurably wrong — `tests/parity/language/class/class-field-init-proto-setter.ts`): it
/// is not an observable `[[Set]]`, so eliding it cannot change how many times
/// an accessor runs. A class field declaration is a `CreateDataProperty` — a
/// DEFINE — per `ClassFieldDefinitionRecord` evaluation, so it never consults
/// an inherited accessor, and it installs an OWN data property that the
/// prologue's assignment then writes directly rather than dispatching past.
/// A setter installed on the prototype *after* compilation (which the
/// `class.setters` check below cannot see, by construction) runs **zero**
/// times either way, matching Node exactly. The reading in which the field
/// init is a `[[Set]]` and the setter therefore fires twice is the legacy
/// `useDefineForClassFields: false` behaviour, which neither this compiler nor
/// Node implements. The `class.setters` refusal below exists for the separate
/// case of a setter the class DECLARES, where Perry's own class-field-set
/// lowering does dispatch to the synthesized `__set_<name>` method.
///
/// `PutValueSet` additionally requires a constant string key (a computed key
/// is an arbitrary expression that can run user code) and `receiver` to be
/// `This` as well, since codegen evaluates both.
fn prologue_assigned_field<'a>(
    stmt: &'a Stmt,
    param_ids: &std::collections::HashSet<u32>,
) -> Option<&'a str> {
    let admissible = |e: &Expr| prologue_rhs_cannot_observe_this(e, param_ids);
    match stmt {
        // Synthesized (anon-shape ctor, destructuring lowering).
        Stmt::Expr(Expr::PropertySet {
            object,
            property,
            value,
            ..
        }) if matches!(object.as_ref(), Expr::This) && admissible(value.as_ref()) => {
            Some(property.as_str())
        }
        // User-written `this.f = p;`.
        Stmt::Expr(Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        }) if matches!(target.as_ref(), Expr::This)
            && matches!(receiver.as_ref(), Expr::This)
            && admissible(value.as_ref()) =>
        {
            match key.as_ref() {
                Expr::String(property) => Some(property.as_str()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The RHS forms a prologue statement may carry.
///
/// The whole prologue guarantee is "this statement cannot throw, allocate, or
/// **observe `this`**" — see [`ctor_prologue_param_assigned_fields`]. A plain
/// parameter read is admitted, and so are two other expression families that satisfy it
/// by construction (#7469):
///
/// * **Literals** (`null`, `undefined`, a number, a string, a bool). `this.next
///   = null` is the single most common opening statement of a linked-structure
///   constructor, and refusing it would truncate the prologue at statement 0 — which,
///   since #7510 consults the same set, would also deny the class an at-allocation
///   layout declaration and leave every store in its constructor on the by-name fallback.
/// * **Pure operator trees over those two** (`s + 1`, `-n`, `a * b + 1`). Every
///   leaf is a parameter read or a literal, and `Binary`/`Unary`/`Compare`/
///   `Logical` evaluate their operands and combine them — no member access, no
///   call, no `new`, no closure, and (decisively) no `This` anywhere in the
///   tree. `s + 1` can still *allocate* when `s` is a string, and that is fine:
///   the guarantee this predicate underwrites is about observability of `this`,
///   not about the absence of a collection. A GC that scans the
///   still-constructing instance reads the allocator's `undefined` fill through
///   the declared descriptor and rejects it at the tag check.
///
/// Deliberately NOT admitted: `PropertyGet` (a getter runs user code),
/// `Call`/`New` (arbitrary user code), `Closure` (captures), `Await`/`Yield`
/// (suspension), and anything containing `This`. None of those can reach the
/// half-built instance today — it has not escaped — but each makes the
/// "cannot observe `this`" claim rest on a reachability argument instead of on
/// the expression's own shape, and this predicate is consumed by two callers
/// with different failure modes (a dead-store elision and a GC layout
/// declaration).
fn prologue_rhs_cannot_observe_this(
    expr: &Expr,
    param_ids: &std::collections::HashSet<u32>,
) -> bool {
    match expr {
        Expr::LocalGet(id) => param_ids.contains(id),
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_) => true,
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            prologue_rhs_cannot_observe_this(left, param_ids)
                && prologue_rhs_cannot_observe_this(right, param_ids)
        }
        Expr::Unary { operand, .. } => prologue_rhs_cannot_observe_this(operand, param_ids),
        _ => false,
    }
}

/// Field names whose default-`undefined` initializer write is provably dead
/// because the class's own constructor unconditionally overwrites them before
/// anything can observe `this` (#7469; extended to user-written constructors
/// by #7512).
///
/// A field declared without an initializer must normally be written as
/// `undefined` in the init phase (#486: `new C().x === undefined` is spec, not
/// zero-bytes-from-the-allocator). But the most common constructor shape —
/// every synthesized anon-shape literal ctor
/// (`lower/context.rs::mint_anon_shape_class`), and the hand-written
/// `constructor(v, w) { this.v = v; this.w = w }` — opens with a run of plain
/// `this.f = <param>` statements. For those fields the `undefined` write is a
/// dead store: it is overwritten before any code that could read `this.f`
/// runs. The set feeds the at-allocation layout (`typed_shape_init.rs`) and the keys
/// defined at birth (`new_alloc.rs`); the field definitions themselves are still emitted,
/// since declaration order can differ from assignment order. (On the `js_object_alloc_class_inline_keys`
/// allocation path the slots are ALREADY `undefined`-prefilled (#4717), making
/// the write doubly dead — but this set does not rely on that: the
/// prologue overwrite guarantee is allocator-independent.)
///
/// Returns the empty set unless every condition holds:
///
/// - **The class extends nothing** (`extends`/`extends_name`/`native_extends`/
///   `extends_expr` all `None`). A base class is still fine to *be* extended:
///   its field-init phase and ctor body may then be separated by a derived
///   ctor's pre-`super()` statements, but those cannot touch `this` (TDZ), so
///   the skipped slot stays unobservable. What this condition excludes is the
///   class having its OWN super machinery in between.
/// - **No field anywhere on the class carries an initializer expression or a
///   computed key, and the class and its fields are undecorated.** Initializer
///   and key expressions run during the init phase and may legally read
///   `this.<f>` of an earlier field — eliding f's `undefined` write would let
///   them observe whatever the allocator left in the slot. All-`init: None`
///   fields mean the init phase contains no user expression at all.
/// - **Every constructor parameter is plain**: no default (a default expression
///   evaluates before the prologue and, in the general lowering, could observe
///   `this`), no rest, no decorators, no `arguments` materialization.
/// - **No setter shares a name with a prologue-assigned field** — the store
///   would dispatch to the setter instead of writing the slot, and the elided
///   `undefined` write was the only slot write.
/// - The field itself is public and non-computed (`is_private` false,
///   `key_expr` none).
///
/// The prologue is the maximal leading run of statements that
/// [`prologue_assigned_field`] recognizes as `this.<f> = <expr that cannot
/// observe `this`>` — a plain parameter read, a literal, or a pure operator
/// tree over those (see [`prologue_rhs_cannot_observe_this`] for why those
/// three and nothing else). None of them can reach the half-built instance, so
/// every field they assign is written before anything can read it — which is
/// exactly the guarantee that makes the earlier `undefined` write dead.
pub(crate) fn ctor_prologue_param_assigned_fields(
    class: &perry_hir::Class,
) -> std::collections::HashSet<String> {
    ctor_prologue_assigned_fields_inner(class, false).unwrap_or_default()
}

/// Does `expr`'s subtree contain `this`?
///
/// Recurses through [`perry_hir::walker::walk_expr_children`], which is
/// exhaustive over `Expr` and drift-checked against its `_mut` twin by
/// `walker_arms_match` — so a new expression variant cannot silently smuggle a
/// `This` past this scan. That completeness is the whole reason the trailing
/// region is screened at the EXPRESSION level; there is no equivalent shared
/// `Stmt` walker in the HIR, and hand-rolling one would make a missed variant a
/// silent wrong answer.
fn expr_mentions_this(expr: &Expr) -> bool {
    if matches!(expr, Expr::This) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child: &Expr| {
        if !found && expr_mentions_this(child) {
            found = true;
        }
    });
    found
}

/// May `stmt` follow the prologue run without endangering a raw-f64 slot that
/// a LATER constructor on the chain has yet to write?
///
/// A whitelist, deliberately: only `Stmt::Expr(e)` with no `this` anywhere in
/// `e`. Everything else — `Return` (would skip a later assignment), `If` /
/// loops / `Try` (would make the assignments conditional), `Let`, `Throw` — is
/// refused by not being matched, so adding a `Stmt` variant cannot widen this
/// by accident. `Shape.made = Shape.made + 1` is the motivating admission: a
/// static-field bump between `this.tag = tag` and the subclass's `this.w = w`,
/// which cannot reach the half-built instance because `this` never appears in
/// it.
fn stmt_is_this_free_expr(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Expr(e) => !expr_mentions_this(e),
        _ => false,
    }
}

/// Is `stmt` a `super(...)` whose arguments cannot observe `this`?
fn stmt_is_safe_super_call(stmt: &Stmt, param_ids: &std::collections::HashSet<u32>) -> bool {
    match stmt {
        Stmt::Expr(Expr::SuperCall(args, _)) => args
            .iter()
            .all(|a| prologue_rhs_cannot_observe_this(a, param_ids)),
        _ => false,
    }
}

/// `None` = the class is DISQUALIFIED (its constructor's effect on `this`
/// cannot be bounded). `Some(set)` = qualified, and `set` is the field names
/// its prologue unconditionally assigns — possibly EMPTY, which is a real and
/// useful answer for a fieldless subclass like `Marker` whose whole body is
/// `super(x, y)`. The two are different facts, so a disqualified class must not be
/// reported as an empty set.
fn ctor_prologue_assigned_fields_inner(
    class: &perry_hir::Class,
    allow_heritage: bool,
) -> Option<std::collections::HashSet<String>> {
    // A dynamic, native, or lexically-shadowed parent is out of scope in both
    // arms: `super()` then runs a built-in or a runtime-resolved constructor
    // whose effect on `this` this analysis cannot see.
    if class.native_extends.is_some()
        || class.extends_expr.is_some()
        || class.heritage_lexically_shadowed
        || !class.decorators.is_empty()
    {
        return None;
    }
    let has_heritage = class.extends.is_some() || class.extends_name.is_some();
    if has_heritage && !allow_heritage {
        return None;
    }
    // Checked BEFORE the missing-constructor early return: a field initializer
    // runs during the init phase whether or not the class declares a ctor, and
    // it may legally read `this.<f>` of an earlier field.
    let all_fields_bare = class.fields.iter().all(|f| {
        f.origin.is_definition()
            && f.init.is_none()
            && f.key_expr.is_none()
            && f.decorators.is_empty()
            && !f.is_private
    });
    if !all_fields_bare {
        return None;
    }
    let Some(ctor) = class.constructor.as_ref() else {
        // No constructor of its own: it assigns nothing, but it also cannot
        // observe anything. A chain containing it is still analysable — its
        // raw-f64 fields simply go uncovered, which the caller's coverage test
        // then rejects.
        return Some(std::collections::HashSet::new());
    };
    let params_plain = ctor.params.iter().all(|p| {
        p.default.is_none() && !p.is_rest && p.decorators.is_empty() && p.arguments_object.is_none()
    });
    if !params_plain {
        return None;
    }
    let param_ids: std::collections::HashSet<_> = ctor.params.iter().map(|p| p.id).collect();
    let mut assigned = std::collections::HashSet::new();
    let mut body = ctor.body.as_slice();
    if allow_heritage {
        // A leading `super(...)` is not a prologue assignment, so the maximal
        // leading run used to truncate at statement 0. Skip it — the argument
        // check is what keeps the parent from being handed the half-built
        // instance.
        if let Some(first) = body.first() {
            if stmt_is_safe_super_call(first, &param_ids) {
                body = &body[1..];
            } else if has_heritage {
                // A derived constructor that opens with anything else may run
                // arbitrary code before `super()`.
                return None;
            }
        } else if has_heritage {
            return None;
        }
    }
    let mut rest = body;
    while let Some(stmt) = rest.first() {
        match prologue_assigned_field(stmt, &param_ids) {
            Some(property) => {
                assigned.insert(property.to_string());
                rest = &rest[1..];
            }
            None => break,
        }
    }
    if allow_heritage {
        // Everything after the run runs BEFORE a subclass's own field writes,
        // so it must not be able to read a raw-f64 slot that is still holding
        // the allocator's `undefined` fill.
        if !rest.iter().all(stmt_is_this_free_expr) {
            return None;
        }
    }
    if class
        .setters
        .iter()
        .any(|(name, _)| assigned.contains(name))
    {
        return None;
    }
    Some(assigned)
}

/// [`ctor_prologue_param_assigned_fields`] for a class that DOES extend a plain
/// user class — the shape the no-heritage rule above refuses outright.
///
/// Refusing it is #7512 repeating one level up. A subclass instance never gets
/// an at-allocation typed-shape declaration, so *every* raw-f64 field store in
/// *every* constructor on its chain — including the base class's own
/// `this.x = x`, which is textually in a heritage-free class — misses its
/// exact ShapeId/rep guard and falls back to `js_put_value_set`.
/// Measured on `shapes.ts`: 528 000 by-name field stores, and a two-class
/// probe (`gc-handoff/bench/shapes_baseclass_field.ts`) runs **2.0x** slower
/// than the hand-flattened single class doing identical work.
///
/// The extra obligations heritage brings, and how each is discharged:
///
/// * **A leading `super(...)` is not a prologue assignment**, so the maximal
///   leading run truncated at statement 0 and came back empty. It is skipped
///   here instead — but only when every argument satisfies
///   [`prologue_rhs_cannot_observe_this`], so the parent constructor cannot be
///   handed the half-built instance.
/// * **A non-leaf constructor's trailing statements run BEFORE the leaf's field
///   writes.** `Shape`'s body finishes before `Rect` assigns `this.w`, so a
///   trailing `this.w` read there would see a raw-f64-masked slot that still
///   holds `undefined`'s NaN-box bits and yield `NaN` instead of `undefined`.
///   The heritage arm therefore requires the ctor body to contain **no `This`
///   at all after the prologue run** — a whole-subtree scan, not a top-level
///   one. (The no-heritage arm keeps its existing, laxer rule: a class that is
///   never extended has no later writer, and one that IS extended is caught by
///   this same check when the chain is walked from the leaf.)
/// * **An early `return` would skip a later assignment**, leaving a raw-f64
///   field unwritten, so any `Return` anywhere in the body is rejected.
///   Per-class prologue sets for `leaf`'s whole inheritance chain, root → leaf,
///   or `None` if ANY class on it is disqualified.
pub(crate) fn chain_prologue_assigned_fields(
    classes: &std::collections::HashMap<String, &perry_hir::Class>,
    leaf: &str,
) -> Option<Vec<(String, std::collections::HashSet<String>)>> {
    let mut chain: Vec<&perry_hir::Class> = Vec::new();
    let mut cur = classes.get(leaf).copied();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    while let Some(c) = cur {
        if !seen.insert(c.name.clone()) || chain.len() > 64 {
            return None;
        }
        chain.push(c);
        cur = match c.extends_name.as_deref() {
            // A named parent this module cannot resolve is a class whose
            // constructor we cannot analyse — refuse rather than assume it is
            // inert.
            Some(parent) => {
                let pc = classes.get(parent).copied()?;
                Some(pc)
            }
            None => None,
        };
    }
    chain.reverse();
    let mut out = Vec::with_capacity(chain.len());
    for c in chain {
        let assigned = ctor_prologue_assigned_fields_inner(c, true)?;
        out.push((c.name.clone(), assigned));
    }
    Some(out)
}

/// Walk the inheritance chain from the root down and apply each class's
/// field initializers to `this`. Call this inside `lower_new` after the
/// `this` slot is pushed but before the constructor body is inlined.
///
/// Initializers run in declaration order: root parent first, then each
/// child, matching JavaScript / TypeScript class semantics where fields
/// are initialized before user-written constructor code executes (field
/// initializers are conceptually prepended to the constructor body).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FieldInitMode {
    /// Apply field initializers for the entire chain root → leaf.
    All,
    /// Apply only the ancestors' field initializers (skip the leaf class).
    /// Used to set up parent fields before a parent ctor body runs.
    AncestorsOnly,
    /// Apply only the named class's own field initializers (skip ancestors).
    /// Used after a parent ctor body has run to install the leaf's fields,
    /// which may reference state set by the parent body (e.g.
    /// `enumValues = this.config.enumValues` in drizzle's PgText). Refs #420.
    SelfOnly,
    /// `SelfOnly` for a base class (no heritage of any kind) at the inline
    /// `new` site that just allocated the instance, with no code run on it
    /// since (R-FIELD-HOLE, /root/GCCONC3/DESIGN_p4_fieldhole.md): its field
    /// definitions open a run whose stores fill birth holes
    /// (`layout_read::FamilyRun::from_birth`).
    Birth,
    /// Issue #631-followup: apply fields for the chain root → `stop_at`
    /// (inclusive). Used in the no-own-ctor path BEFORE the inherited-
    /// ctor body runs, so only the inherited-ctor class's chain has its
    /// fields set up. Intermediate classes between `stop_at` and the leaf
    /// (e.g. SQLiteBaseInteger between SQLiteColumn and SQLiteInteger)
    /// have their fields applied AFTER the inherited-ctor body, via
    /// `BetweenExclusiveTo`.
    UpToInclusive(String),
    /// Apply fields for chain (`stop_at` exclusive) → leaf (inclusive).
    /// Mirror of `UpToInclusive` for the post-body chain. Skips
    /// `stop_at` itself because that class's SelfOnly fields are
    /// applied via the SuperCall site inside the inlined body.
    BetweenExclusiveTo(String),
    /// Apply every class after the root ancestor through the leaf. Used
    /// when a default-derived constructor chain has no explicit inherited
    /// constructor body, so there is no SuperCall site to apply intermediate
    /// class fields. A root that extends a native constructor is included:
    /// nothing staged it (`fields_follow_native_super`).
    AfterRoot,
    /// Apply the named class and every descendant through the leaf. Used when
    /// a constructor-free static chain reaches a dynamic-parent edge: the
    /// runtime parent constructor initializes everything above `start_at`, and
    /// the local default-derived chain must then initialize the dynamic-edge
    /// owner and its descendants in order.
    FromInclusive(String),
}

/// Does the inheritance-chain ROOT `root` install its own field initializers
/// at its own `super()` call?
///
/// A root has no user-class parent. When it also owns a constructor body, that
/// body's `super(...)` lowers through the non-user-parent block of
/// `expr/this_super_call.rs` — a built-in base (`Error`, `EventEmitter`, `Map`,
/// a stream, ...) or a runtime `extends <expr>` value — and every arm of that
/// block applies the root's fields (`SelfOnly`) once the base constructor has
/// returned, which is the spec position for a derived class.
///
/// The construction-time staging below (`AncestorsOnly` / `UpToInclusive`)
/// must then leave the root out. Staging it as well ran every initializer
/// twice when the root was built as an ANCESTOR (a private `#field` throws on
/// the second install), and ahead of the base constructor. #10443: the `Error`
/// arm was the one arm that did not apply the fields, so `class E extends
/// Error { labels = new Set(); constructor(m) { super(m); } }` constructed
/// directly never ran its initializers at all, while a subclass of `E` only
/// got them through this up-front staging.
fn root_fields_run_at_own_super(ctx: &FnCtx<'_>, root: &str) -> bool {
    if ctx.imported_class_ctors.contains_key(root) {
        return false;
    }
    let Some(class) = ctx.classes.get(root).copied() else {
        return false;
    };
    if class.constructor.is_none() {
        return false;
    }
    // Mirrors `this_super_call.rs`'s `static_parent_lookup`: a dynamic
    // heritage value, or a parent name that is not a local class, reaches the
    // non-user-parent block.
    class.extends_expr.is_some()
        || class
            .extends_name
            .as_deref()
            .is_some_and(|parent| !ctx.classes.contains_key(parent))
}

/// Does `class_name`'s own constructor reach its parent ONLY through
/// `super(...spread)` lowered to `js_super_construct_apply`, or through a body
/// run in place whose own `super()` is live?
///
/// That runtime helper runs the parent's registered standalone constructor on
/// the same `this` (every local class registers one), and that constructor
/// installs the field initializers of every class from the chain root down to
/// the parent. The construction-time staging below must then stage nothing
/// above `class_name`: staging the root as well ran its initializers twice —
/// silently for public fields, and "Cannot initialize a private field twice"
/// for a `#field` (#11120, redis's `linked-list.js`: a CommonJS-wrapped class
/// gets a synthesized capture constructor whose `super(...args)` is spread).
///
/// Mirrors the arm selection of `Expr::SuperCallSpread` in
/// `expr/this_super_call.rs`: only a LOCAL user parent reaches the generic
/// `js_super_construct_apply` arm (the `Map`/`Set`/`URLSearchParams`/
/// `DOMException` arms key on the parent's name alone), and without a class id
/// no call is emitted at all. A body that ALSO has a plain `super(...)` keeps
/// the staging, which that form relies on.
///
/// A body with only a plain `super(...)` to a local static parent inlines the
/// nearest ancestor constructor body (the static-parent arm's walk past
/// constructor-free classes), so the question is asked again of that
/// ancestor: `class F extends E { constructor() { super(); } }` over a spread
/// `E` still reaches `js_super_construct_apply` from the inlined `E` body.
pub(crate) fn ctor_super_reruns_parent_ctor(ctx: &FnCtx<'_>, class_name: &str) -> bool {
    let mut current = class_name.to_string();
    // Bounded like the runtime's own ancestor walk; a well-formed chain is
    // far shorter.
    for _ in 0..64 {
        let Some(class) = ctx.classes.get(&current).copied() else {
            return false;
        };
        let Some(ctor) = class.constructor.as_ref() else {
            return false;
        };
        let Some(parent) = class.extends_name.as_deref() else {
            return false;
        };
        if !ctx.classes.contains_key(parent) {
            return false;
        }
        let (has_spread, has_plain) = super::new_helpers::ctor_body_super_call_forms(&ctor.body);
        match (has_spread, has_plain) {
            (true, false) => {
                return !matches!(parent, "Map" | "Set" | "URLSearchParams" | "DOMException")
                    && ctx.class_ids.contains_key(&current);
            }
            (false, true) if class.extends_expr.is_none() => {
                // Mirror the static-parent arm of `Expr::SuperCall`: walk to
                // the nearest local ancestor with a constructor body; an
                // effectful imported constructor, or running out of local
                // classes, ends the question with "no".
                let mut ancestor = parent.to_string();
                loop {
                    let Some(ac) = ctx.classes.get(&ancestor).copied() else {
                        return false;
                    };
                    if ac.constructor.is_some() {
                        break;
                    }
                    if ctx
                        .imported_class_ctors
                        .get(&ancestor)
                        .is_some_and(|ctor| ctor.stops_constructor_walk())
                    {
                        return false;
                    }
                    let Some(next) = ac.extends_name.as_deref() else {
                        return false;
                    };
                    ancestor = next.to_string();
                }
                // The body that runs in place next may have a live `super()`:
                // `class C extends B { constructor() { super(); } }` over the
                // same form of `B`, whose parent has fields, no constructor and
                // a builtin or dynamic parent. That `super()` runs the parent's
                // whole constructor, the root's fields included.
                if ctx
                    .classes
                    .get(&ancestor)
                    .is_some_and(|body| crate::expr::super_constructor::requires_live(ctx, body))
                {
                    return true;
                }
                current = ancestor;
            }
            _ => return false,
        }
    }
    false
}

/// Modules that import each other: is a class of `chain` (root first) imported
/// and its root a class of this module? The constructor function of the
/// imported class then installs the root's fields.
fn imported_constructor_installs_root(ctx: &FnCtx<'_>, chain: &[String]) -> bool {
    let local = |name: &String| {
        ctx.classes
            .get(name)
            .is_some_and(|class| !class.is_imported_stub())
    };
    local(&chain[0])
        && chain[1..].iter().any(|name| {
            !local(name)
                && ctx
                    .imported_class_ctors
                    .get(name)
                    .is_some_and(|ctor| ctor.stops_constructor_walk())
        })
}

/// Is `name` a class of this module that extends something and writes no
/// constructor? As a chain's root its implicit `super(...args)` is a native
/// constructor. Its fields are never staged: whoever runs that constructor
/// applies them (`AfterRoot`, or the walk after `Expr::SuperCall`).
pub(crate) fn fields_follow_native_super(ctx: &FnCtx<'_>, name: &str) -> bool {
    ctx.classes.get(name).is_some_and(|class| {
        !class.is_imported_stub()
            && class.constructor.is_none()
            && (class.extends.is_some()
                || class.extends_name.is_some()
                || class.native_extends.is_some()
                || class.extends_expr.is_some())
    })
}

/// The classes a constructor-owning `leaf` must stage BEFORE its body runs:
/// the chain root only (every later class is installed by the body's
/// `super()` — see `AncestorsOnly`), and not even the root when it extends a
/// native constructor (`fields_follow_native_super`, or #10443 when it writes
/// a constructor) or when the leaf's `super(...spread)` re-runs the whole
/// parent constructor (#11120).
fn staged_before_ctor_body(ctx: &FnCtx<'_>, chain: &[String], leaf: &str) -> Vec<String> {
    if chain.len() <= 1
        || imported_constructor_installs_root(ctx, chain)
        || root_fields_run_at_own_super(ctx, &chain[0])
        || fields_follow_native_super(ctx, &chain[0])
        || ctor_super_reruns_parent_ctor(ctx, leaf)
    {
        Vec::new()
    } else {
        vec![chain[0].clone()]
    }
}

pub(crate) fn apply_field_initializers_recursive(
    ctx: &mut FnCtx<'_>,
    class_name: &str,
    mode: FieldInitMode,
) -> Result<()> {
    // Issue #26 / #321: prefer the authoritative, source-prefix-disambiguated
    // ancestor chain (built once in `compile_module` alongside the per-class
    // keys global). Walking `ctx.classes` by `extends_name` mis-resolves
    // same-named cross-module parents (effect's `Type` in SchemaAST.ts vs
    // ParseResult.ts) and writes that wrong parent's fields onto the instance
    // as `undefined`, surfacing as spurious enumerable keys (`_tag,ast,actual,
    // message` on a `PropertySignature`). The authoritative chain is root →
    // leaf and carries each ancestor's resolved fields, so we use both its
    // ORDER (for the mode filter) and its FIELDS (per class below).
    let mut chain_field_override: std::collections::HashMap<String, Vec<perry_hir::ClassField>> =
        std::collections::HashMap::new();
    // Collect the inheritance chain from root down.
    let mut chain: Vec<String> = Vec::new();
    if let Some(auth) = ctx.class_init_chains.get(class_name) {
        for (name, fields) in auth {
            chain.push(name.clone());
            chain_field_override.insert(name.clone(), fields.clone());
        }
    } else {
        let mut cur = Some(class_name.to_string());
        while let Some(c) = cur {
            let Some(class) = ctx.classes.get(&c).copied() else {
                break;
            };
            chain.push(c.clone());
            cur = class.extends_name.clone();
        }
        chain.reverse();
    }

    // Apply mode filter:
    //   All: keep entire chain
    //   AncestorsOnly: drop the leaf (last entry)
    //   SelfOnly: keep only the leaf
    //   UpToInclusive(stop_at): keep chain[0..=index_of(stop_at)]
    //   BetweenExclusiveTo(stop_at): keep chain[index_of(stop_at)+1..]
    //   AfterRoot: keep chain[1..], or all when the root extends a native
    //   FromInclusive(start_at): keep chain[index_of(start_at)..]
    let chain: Vec<String> = match &mode {
        FieldInitMode::All => chain,
        FieldInitMode::AncestorsOnly => {
            // Issue #631-followup: keep only the ROOT class's fields.
            // Per ECMAScript spec, derived-class field initializers run
            // AFTER super() returns (so they may depend on parent body
            // state, e.g. drizzle's `class SQLiteBaseInteger extends
            // SQLiteColumn { autoIncrement = this.config.autoIncrement }`
            // — `this.config` is set by Column's body two levels up).
            //
            // Each intermediate class's fields are applied via the
            // SuperCall site (`expr.rs::Expr::SuperCall`'s post-body
            // intermediate-walk). Root's fields need to be applied here because root has no
            // super() and its body may reference its own fields directly — unless the
            // root's own constructor calls `super()` into a non-user parent,
            // which installs them itself (#10443, see
            // `root_fields_run_at_own_super`), or unless the leaf's
            // `super(...spread)` re-runs the parent's whole constructor
            // (#11120, `ctor_super_reruns_parent_ctor`).
            staged_before_ctor_body(ctx, &chain, class_name)
        }
        FieldInitMode::SelfOnly | FieldInitMode::Birth => {
            if let Some(last) = chain.last().cloned() {
                vec![last]
            } else {
                Vec::new()
            }
        }
        FieldInitMode::UpToInclusive(stop_at) => {
            if let Some(idx) = chain.iter().position(|n| n == stop_at) {
                let stop_is_derived = ctx.classes.get(stop_at).is_some_and(|c| {
                    c.extends.is_some()
                        || c.extends_name.is_some()
                        || c.native_extends.is_some()
                        || c.extends_expr.is_some()
                });
                if stop_is_derived {
                    // The inherited body is `stop_at`'s own constructor, so it
                    // is staged exactly as that constructor is when `stop_at`
                    // itself is constructed (`AncestorsOnly`): its `super()`
                    // installs every class after the root through `stop_at`
                    // — the static-parent arm walks the intermediates and
                    // then applies `SelfOnly(stop_at)`, `stop_at` being on top
                    // of `class_stack` while its body is inlined. Staging the
                    // whole prefix here as well ran each of those initializers
                    // twice: `class F extends E {}` over `class E extends S {
                    // #b = 1; constructor() { super(); } }` threw "Cannot
                    // initialize a private field twice" from a plain `new F()`
                    // (#11120).
                    //
                    // When that `super()` lowers live (`requires_live`, the
                    // predicate `this_super_call` asks of the body's class),
                    // it installs every class above `stop_at` itself: the
                    // checked arm stages them right before its static parent
                    // body, the live arm runs the parent constructor. Nothing
                    // is staged here then, exactly as for an own body with a
                    // live `super()` (`lower_new_impl_inner`).
                    let body_super_live = ctx
                        .classes
                        .get(stop_at)
                        .is_some_and(|c| crate::expr::super_constructor::requires_live(ctx, c));
                    if body_super_live {
                        Vec::new()
                    } else {
                        staged_before_ctor_body(ctx, &chain[..=idx], stop_at)
                    }
                } else {
                    // A heritage-free `stop_at` is the root and has no
                    // `super()` to install it. Same root exception as
                    // `AncestorsOnly` (#10443).
                    let start = usize::from(root_fields_run_at_own_super(ctx, &chain[0]));
                    chain[start..=idx].to_vec()
                }
            } else {
                Vec::new()
            }
        }
        FieldInitMode::BetweenExclusiveTo(stop_at) => {
            if let Some(idx) = chain.iter().position(|n| n == stop_at) {
                if idx + 1 < chain.len() {
                    chain[idx + 1..].to_vec()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            }
        }
        FieldInitMode::AfterRoot => {
            if chain.len() > 1
                && (imported_constructor_installs_root(ctx, &chain)
                    || !fields_follow_native_super(ctx, &chain[0]))
            {
                chain[1..].to_vec()
            } else {
                // The leaf directly extends a NON-user parent (a built-in like
                // `Error`, or an imported class) — such a parent is not in the
                // user-class `chain`, so there is no root ancestor to skip. Its
                // own field initializers must still run after the (built-in)
                // super; without this a no-own-ctor `class A extends Error {
                // v = 42 }` left `v` at the raw-0 slot, and a later
                // `this.arr.includes(x)` on an unset field threw
                // `Cannot read properties of undefined`.
                chain
            }
        }
        FieldInitMode::FromInclusive(start_at) => {
            if let Some(idx) = chain.iter().position(|n| n == start_at) {
                chain[idx..].to_vec()
            } else {
                Vec::new()
            }
        }
    };

    // I32 at rest (PR C): a root class born keyless gets its I32 lanes once
    // its own field definitions have run here (`rest_fields::emit_lanes`); a
    // call that defines none (an importer's construction, whose definitions
    // run in the class's own constructor) emits nothing.
    let mut lanes_after = chain.len() == 1
        && chain[0] == class_name
        && ctx
            .classes
            .get(class_name)
            .is_some_and(|c| !c.is_imported_stub());
    let mut defined = false;
    // R-FIELD-HOLE: the birth phase is the base class's own, alone.
    let mut birth = mode == FieldInitMode::Birth
        && chain.len() == 1
        && ctx.classes.get(class_name).is_some_and(|c| {
            c.extends.is_none()
                && c.extends_name.is_none()
                && c.native_extends.is_none()
                && c.extends_expr.is_none()
                && !c.is_imported_stub()
        });
    for class_name_in_chain in chain {
        if crate::verify_facts::enabled() {
            crate::verify_facts::body_entry(
                ctx,
                u32::MAX,
                &format!("{class_name_in_chain}::<fields>"),
            );
        }
        // Issue #26: prefer the authoritative chain's resolved fields for this
        // class (correct cross-module parent layout); fall back to the
        // name-keyed `ctx.classes` only when no authoritative entry exists.
        // Local classes carry their real init exprs here; imported/inherited
        // fields carry `init: None` (→ `undefined`), exactly as before — just
        // resolved against the RIGHT parent.
        let class_fields: Vec<perry_hir::ClassField> =
            if let Some(fields) = chain_field_override.get(&class_name_in_chain) {
                fields.clone()
            } else {
                match ctx.classes.get(&class_name_in_chain).copied() {
                    Some(c) => c.fields.clone(),
                    None => continue,
                }
            };
        // Collect (property_name, init_expr) pairs up-front to avoid
        // holding an immutable borrow of ctx.classes across lower_expr.
        // In declaration order, computed-key fields (`[Symbol.for("k")]`
        // etc.) included: their keys are defined between their neighbours'.
        //
        // Fields declared without an initializer (`#x;` / `x: any;`) must
        // still be written in the constructor as `undefined` — JS semantics
        // is `new C().x === undefined`, not zero-bytes from the allocator.
        // Without the explicit write, regular methods see `undefined` (the
        // field-by-name dispatcher returns undefined for absent fields),
        // but arrow-class-field bodies that load `this.x` through the
        // captured-this slot read raw zero bytes — `0 ?? fallback` then
        // takes the wrong branch (0 is falsy but not nullish), breaking
        // common patterns like `this.#preparedHeaders ?? new Headers()`
        // in hono's Context. Lower the missing-init case to
        // `Expr::Undefined` so the constructor writes the spec-correct
        // value into the field slot. Refs #486.
        // A default-undefined definition still creates a key. Even when the
        // constructor immediately overwrites its value, its creation cannot be
        // elided: declaration order can differ from assignment order.
        // In declaration order: (key, initializer, private, the hidden class
        // slot of a computed key the compiler cannot name).
        let mut init_pairs: Vec<(String, Expr, bool, Option<String>)> = Vec::new();
        // An imported stub's fields are the defining class's key names, all
        // `Definition` here. The constructor of the defining module makes
        // them, as at its own `new`. Defining them here first would add every
        // key at birth: before the computed keys and the keys of a parent
        // this module does not know, which come first in the class's order,
        // and into the overflow of a family object, whose keys are holes
        // until stored.
        let made_by_definer = ctx
            .classes
            .get(&class_name_in_chain)
            .is_some_and(|class| class.is_imported_stub())
            && (ctx.imported_class_ctors.contains_key(&class_name_in_chain)
                || ctx
                    .class_ids
                    .get(&class_name_in_chain)
                    .is_some_and(|cid| ctx.program_layouts.families.contains_key(cid)));
        for field in &class_fields {
            // The defining module's constructor makes an imported entry.
            if field.origin.is_reservation()
                || field.origin == perry_hir::ClassFieldOrigin::ImportedEntry
                || made_by_definer
            {
                continue;
            }
            // Closed literals publish their positional keys and undefined fills
            // together at birth. Their synthetic constructor only replaces those
            // values; defining the same keys again adds no observable operation.
            // User classes still create each key through its actual definition.
            if ctx
                .classes
                .get(&class_name_in_chain)
                .is_some_and(|class| class.is_literal_shape())
            {
                continue;
            }
            // Wall 46: synthesized capture fields (`__perry_cap_*`) are populated
            // EXCLUSIVELY by the constructor's capture-param assignments — for a
            // class constructed directly, by its own ctor; for a subclass of an
            // (inherited) dynamic parent, by super()'s parent-ctor run. They carry
            // `init: None`, so the default `Expr::Undefined` write below would
            // re-initialize them to `undefined` during the derived field-init
            // phase (which runs AFTER super()), CLOBBERING the real captured value
            // super already stored. That is the Next.js `NextNodeServer extends
            // _baseserver.default` failure: base-server's `_iserror`/`_utils`/
            // `_log` read `undefined` in inherited methods. Field-init must never
            // touch these — skip them so the ctor param assignment is the sole
            // writer (verified: captures are correct at the parent ctor end and
            // only vanish during the derived ctor's post-super field-init).
            if field.key_expr.is_none() && field.origin.is_capture() {
                continue;
            }
            // Reuse the completed layout's numeric fact, proved once by
            // birth_lanes before emitting this class. Preserve membership at
            // this definition, but use the same fill as a fused birth when
            // the constructor overwrites the default before any observation.
            // Undefined would generalize a fused F64 lane, or teach a deferred
            // key-add an Any lane that later overwrites retain.
            let numeric_default = field.init.is_none()
                && crate::type_analysis::class_field_global_index(ctx, class_name, &field.name)
                    .is_some_and(|slot| {
                        crate::expr::class_field_inline_guard::class_birth_slot_is_f64(
                            ctx, class_name, slot,
                        )
                    });
            let init = match &field.init {
                Some(e) => e.clone(),
                None if numeric_default => Expr::Number(0.0),
                None => Expr::Undefined,
            };
            match &field.key_expr {
                Some(_) => {
                    init_pairs.push((field.name.clone(), init, false, Some(field.name.clone())))
                }
                None => init_pairs.push((field.name.clone(), init, field.is_private, None)),
            }
        }
        // #8962: an IMPORTED class installs nothing here. Its whole
        // field-initializer phase — public field writes, private-field adds AND
        // the shared private brand — is baked into the defining module's
        // standalone `<prefix>__<class>_constructor`, which `codegen/method.rs`
        // emits for exactly that reason ("At the `new ImportedClass(...)` call
        // site, `lower_new` applies initializers against the imported class
        // stub — which has none"). That premise holds for FIELDS because the
        // stub flattens every field to `is_private: false` with `init: None`,
        // so the worst this loop could do was write `undefined` into a slot the
        // real constructor overwrites moments later.
        //
        // It does NOT hold for the private BRAND. The stub copies private
        // METHOD and accessor names verbatim (it needs them to resolve dispatch
        // symbols), and `has_private_instance_brand` is defined purely over
        // `#`-prefixed method/getter/setter names — so a stub answers `true` and
        // this site emitted `js_private_brand_add` at the importing module's
        // `new`, on top of the one the defining module's constructor emits.
        // Installing a class's brand twice on one object is the observable
        // error PrivateMethodOrAccessorAdd requires, so the runtime threw
        // "Cannot initialize private elements twice on the same object" out of
        // `new Hono()` — any imported class with a private method or accessor,
        // whether constructed directly or reached as an ancestor through
        // `AncestorsOnly`.
        //
        // Suppressing BOTH flags (not just the brand) is what restores the
        // `continue` below for a stub whose only private elements are methods:
        // for a stub the two predicates are the same question, since its fields
        // are never private.
        let (class_has_private_elements, class_has_private_brand) = ctx
            .classes
            .get(&class_name_in_chain)
            .copied()
            .filter(|class| !class.is_imported_stub())
            .map(|class| {
                (
                    class.has_private_instance_elements(),
                    class.has_private_instance_brand(),
                )
            })
            .unwrap_or((false, false));
        if init_pairs.is_empty() && !class_has_private_elements {
            continue;
        }

        // Temporarily swap class_stack so `this.field` in the init
        // resolves against the correct class.
        ctx.class_stack.push(class_name_in_chain.clone());
        let private_class_id = private_element_class_id(ctx, &class_name_in_chain).to_string();
        // Private methods/accessors are installed before fields and share a
        // single per-class brand. Private fields are added individually below
        // so their initializer ordering and duplicate check remain observable.
        if class_has_private_brand {
            let this_val = ctx
                .this_stack
                .last()
                .cloned()
                .map(|slot| ctx.block().load(DOUBLE, &slot))
                .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
            ctx.block().call(
                DOUBLE,
                "js_private_brand_add",
                &[(DOUBLE, &this_val), (I32, &private_class_id)],
            );
        }
        // The run of this class's field definitions (`layout_read::field_run_plan`).
        let mut field_run = None;
        // I32 at rest (PR C): the lanes follow definitions this call emits.
        let defines_any = !init_pairs.is_empty();
        for (prop, init_expr, is_private, computed) in init_pairs {
            // A definition keeps the birth property only as a run store whose
            // value runs no user code (below); every other kind ends it.
            let field_birth = std::mem::take(&mut birth);
            // Computed-key fields reuse the PropertyKey resolved once during
            // ClassDefinitionEvaluation. DefineField uses CreateDataProperty
            // semantics (including Proxy [[DefineOwnProperty]]), not
            // assignment. The key's evaluation ends a run of family stores.
            if let Some(key_slot) = computed {
                field_run = None;
                let value = lower_expr(ctx, &init_expr)?;
                let this_val = ctx
                    .this_stack
                    .last()
                    .cloned()
                    .map(|slot| ctx.block().load(DOUBLE, &slot))
                    .unwrap_or_else(|| {
                        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                    });
                let class_id = ctx
                    .class_ids
                    .get(&class_name_in_chain)
                    .copied()
                    .unwrap_or(0)
                    .to_string();
                let key_idx = ctx.strings.intern(&key_slot);
                let entry = ctx.strings.entry(key_idx);
                let key_bytes = format!("@{}", entry.bytes_global);
                let key_len = entry.byte_len.to_string();
                let key = ctx.block().call(
                    DOUBLE,
                    "js_class_computed_field_key",
                    &[
                        (DOUBLE, &this_val),
                        (I32, &class_id),
                        (PTR, &key_bytes),
                        (I64, &key_len),
                    ],
                );
                ctx.block().call(
                    DOUBLE,
                    "js_class_field_add",
                    &[(DOUBLE, &this_val), (DOUBLE, &key), (DOUBLE, &value)],
                );
                continue;
            }
            // A scalar-replaced `new C()` has no heap receiver. Its fields are
            // represented by the allocas in `ctx.scalar_replaced`, and the
            // dummy `this_stack` slot exists only so ordinary constructor
            // assignments can reach the scalar PropertySet fast path. DefineField
            // lowering bypasses PropertySet, so route public named initializers
            // to those allocas directly as well. Otherwise `js_class_field_add`
            // receives the uninitialized dummy `this` value.
            if !is_private && let Some(target_id) = ctx.scalar_ctor_target.last().copied() {
                let slot = ctx
                    .scalar_replaced
                    .get(&target_id)
                    .and_then(|fields| fields.get(&prop))
                    .cloned();
                let value = lower_expr(ctx, &init_expr)?;
                if let Some(slot) = slot {
                    ctx.block().store(DOUBLE, &value, &slot);
                    crate::expr::root_scalar_replaced_slot(ctx, &slot, &init_expr);
                }
                continue;
            }
            if is_private {
                // A private add changes the receiver: the run ends here.
                field_run = None;
                let value = lower_expr(ctx, &init_expr)?;
                let this_val = ctx
                    .this_stack
                    .last()
                    .cloned()
                    .map(|slot| ctx.block().load(DOUBLE, &slot))
                    .unwrap_or_else(|| {
                        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                    });
                let key_idx = ctx.strings.intern(&prop);
                let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
                let key = ctx.block().load(DOUBLE, &key_global);
                ctx.block().call(
                    DOUBLE,
                    "js_private_field_add",
                    &[
                        (DOUBLE, &this_val),
                        (I32, &private_class_id),
                        (DOUBLE, &key),
                        (DOUBLE, &value),
                    ],
                );
                continue;
            }
            // Issue #263: arrow-function class fields like
            // `arrowField = () => this.value` need their reserved `this`
            // capture slot patched with the constructor's `this` AFTER
            // the closure is built — same pattern `lower_object_literal`
            // already uses for object-literal methods. Without this, the
            // arrow's body reads slot `auto_captures.len()` of the
            // closure's capture array (initialized to 0.0 by the
            // closure-build site at expr.rs:3294-3304), then `this.value`
            // dereferences address 0 and SIGSEGVs.
            if let Expr::Closure {
                params: cparams,
                body: cbody,
                captures: ccaps,
                captures_this: true,
                ..
            } = &init_expr
            {
                field_run = None;
                let auto_caps =
                    crate::type_analysis::compute_auto_captures(ctx, cparams, cbody, ccaps);
                let this_idx = auto_caps.len() as u32;

                // Lower the closure expression to a NaN-boxed pointer.
                let closure_val = lower_expr(ctx, &init_expr)?;

                // Read the current `this` from the constructor's this_stack.
                let this_val = if let Some(slot) = ctx.this_stack.last().cloned() {
                    ctx.block().load(DOUBLE, &slot)
                } else {
                    double_literal(0.0)
                };

                // Patch the closure's reserved this-slot in-place, then
                // store the closure as the field via the runtime FFI.
                let blk = ctx.block();
                let bits = blk.bitcast_double_to_i64(&closure_val);
                let closure_handle = blk.and(I64, &bits, POINTER_MASK_I64);
                let idx_str = this_idx.to_string();
                let this_bits = blk.bitcast_double_to_i64(&this_val);
                blk.call_void(
                    "js_closure_set_capture_bits",
                    &[(I64, &closure_handle), (I32, &idx_str), (I64, &this_bits)],
                );

                // Now store the patched closure as the field. Emit the
                // property-write call directly, mirroring PropertySet's
                // codegen path (expr.rs:2559+) — we can't go through
                // `lower_expr` again because that would re-lower the
                // closure expression and produce a fresh, unpatched
                // closure pointer.
                let key_idx = ctx.strings.intern(&prop);
                let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
                let blk = ctx.block();
                let key_box = blk.load(DOUBLE, &key_handle_global);
                ctx.block().call(
                    DOUBLE,
                    "js_class_field_add",
                    &[
                        (DOUBLE, &this_val),
                        (DOUBLE, &key_box),
                        (DOUBLE, &closure_val),
                    ],
                );
                continue;
            }

            // A declared field is created here, at its actual initializer,
            // including an undefined initializer. DefineField bypasses inherited
            // setters and observes a replacement receiver's defineProperty trap.
            // The runtime's ordinary field-definition path owns the key-add.
            // On a family-born instance the field's key is a family key, and
            // its definition joins the constructor's run of family stores
            // (`layout_read::family_run_plan`, object model step 2c): while
            // the run's check holds and the key's slot still holds the hole
            // its birth wrote, DefineField is that slot's plain fill. The
            // check also proves the chain does not intercept the key, which
            // DefineField never consults: a refusal only costs the runtime's
            // definition below.
            let plan = crate::expr::layout_read::field_run_plan(
                ctx,
                &prop,
                &init_expr,
                &mut field_run,
                field_birth,
            );
            let keeps_birth = plan
                .as_ref()
                .is_some_and(|p| p.value != crate::expr::layout_read::RunValue::Runs);
            let value = lower_expr(ctx, &init_expr)?;
            let this_val = ctx
                .this_stack
                .last()
                .cloned()
                .map(|slot| ctx.block().load(DOUBLE, &slot))
                .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
            let fill = plan.and_then(|plan| {
                let this_bits = ctx.block().bitcast_double_to_i64(&this_val);
                let run = crate::expr::layout_read::field_run_arm(
                    ctx,
                    plan,
                    &this_bits,
                    &prop,
                    &mut field_run,
                );
                let value_bits = ctx.block().bitcast_double_to_i64(&value);
                crate::expr::layout_read::begin_family_init_store(
                    ctx,
                    &this_bits,
                    &value,
                    &value_bits,
                    false,
                    run.as_ref(),
                )
            });
            let key_idx = ctx.strings.intern(&prop);
            let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
            let key = ctx.block().load(DOUBLE, &key_global);
            let defined = ctx.block().call(
                DOUBLE,
                "js_class_field_add",
                &[(DOUBLE, &this_val), (DOUBLE, &key), (DOUBLE, &value)],
            );
            if let Some(fill) = fill {
                crate::expr::layout_read::finish_store(ctx, fill, &value, &defined);
            }
            birth = field_birth && keeps_birth;
        }

        defined |= defines_any;
        ctx.class_stack.pop();
    }
    lanes_after &= defined;
    if lanes_after && let Some(slot) = ctx.this_stack.last().cloned() {
        let this_val = ctx.block().load(DOUBLE, &slot);
        crate::expr::rest_fields::emit_lanes(ctx, class_name, &this_val);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
