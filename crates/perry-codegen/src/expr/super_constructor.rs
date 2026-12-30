//! Constructor super lowering when the live heritage can change.
#[cfg(test)]
#[path = "super_constructor_forwarded_list_tests.rs"]
mod forwarded_list_tests;
#[cfg(test)]
#[path = "super_constructor_no_heritage_tests.rs"]
pub(crate) mod no_heritage_tests;
#[cfg(test)]
#[path = "super_constructor_scalar_tests.rs"]
mod scalar_tests;

use super::{FnCtx, lower_expr};
use crate::types::{DOUBLE, I1, I32, I64, PTR};
use anyhow::Result;
use perry_hir::{Class, Expr};

/// Type specialization changes the instance layout, not the lexical class
/// whose [[Prototype]] super() observes. Only its source declaration evaluates
/// heritage and can be named by a JavaScript prototype write.
pub(crate) fn lexical_class_id(ctx: &FnCtx<'_>, class: &Class) -> u32 {
    let mut owner = class;
    for _ in 0..ctx.classes.len() {
        let Some(parent) = owner
            .specialized_from
            .as_deref()
            .and_then(|name| ctx.classes.get(name).copied())
        else {
            break;
        };
        owner = parent;
    }
    ctx.class_ids.get(&owner.name).copied().unwrap_or(owner.id)
}

/// DEC 251 B, the one predicate for static construction through a parent:
/// the whole-program fact (`super_unrelinked`) proves `class`'s heritage
/// unrelinked AND names the class its evaluated `extends` value is, and the
/// chain codegen constructs through (`extends_name`) is that class.
/// `Some(Some(p))`: construct statically through local class `p`;
/// `Some(None)`: proven, with no local class to construct through (no class
/// parent, or an imported one); `None`: the construction follows the live
/// superclass (no proof, or the evaluated value is not the named class).
pub(crate) fn static_heritage<'a>(ctx: &FnCtx<'a>, class: &Class) -> Option<Option<&'a Class>> {
    let id = lexical_class_id(ctx, class);
    let named = class.extends_name.as_deref();
    let named_id = named.and_then(|n| ctx.class_ids.get(n).copied());
    let fact = match ctx.wpfacts.super_unrelinked.get(&id) {
        Some(parent) => *parent,
        // Unit tests prove heritage from a synthetic census, which names
        // no parent: the named chain is the one it proves.
        None if crate::proto_constants::heritage_is_unrelinked(ctx, id) => named_id,
        None => return None,
    };
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::Super,
        || serde_json::json!({"class":id,"parent":fact}),
    );
    match (fact, named_id) {
        // A proven parent codegen has no class for constructs statically only
        // through its named (imported) constructor; an `extends <expression>`
        // edge has none and would construct through the dynamic value.
        (Some(p), Some(q)) if p == q => match named.and_then(|n| ctx.classes.get(n).copied()) {
            Some(c) => Some(Some(c)),
            None if class.extends_expr.is_some() => None,
            None => Some(None),
        },
        (None, None) => Some(None),
        _ => None,
    }
}

/// `class`'s `extends` edge is proven to be the local class it names
/// ([`static_heritage`]): an `extends <expression>` edge then constructs
/// statically, not through the registered dynamic parent value.
pub(crate) fn static_parent_edge(ctx: &FnCtx<'_>, class: &Class) -> bool {
    matches!(static_heritage(ctx, class), Some(Some(_)))
}

/// A direct super body may skip default constructors only while every skipped
/// constructor has a whole-program no-relink proof. An own body handles its
/// next edge itself, so it terminates this walk.
pub(crate) fn requires_live(ctx: &FnCtx<'_>, class: &Class) -> bool {
    // A class with no heritage has no super constructor, so nothing about a
    // live-changing parent applies. The lookups below are keyed on a bare
    // class name, and a type-only import cycle can register an entry under
    // the name of a class this module DECLARES (#12889), which made an
    // undeclared parent look live and emitted a super-construct that throws
    // `Super constructor is not a constructor` at run time.
    if class.extends_name.is_none()
        && class.extends_expr.is_none()
        && class.extends.is_none()
        && class.native_extends.is_none()
    {
        return false;
    }
    if ctx
        .imported_class_ctors
        .get(&class.name)
        .is_some_and(|c| !c.has_own_constructor)
    {
        return true;
    }
    if class.extends_name.as_deref().is_some_and(|parent| {
        ctx.imported_class_ctors
            .get(parent)
            .is_some_and(|c| !c.has_own_constructor)
    }) {
        return true;
    }
    if ancestor_reads_captures(ctx, class) {
        return true;
    }
    let mut owner = class;
    for _ in 0..64 {
        let derived = owner.extends_name.is_some()
            || owner.extends_expr.is_some()
            || owner.extends.is_some()
            || owner.native_extends.is_some();
        if !derived {
            return false;
        }
        // A WHATWG stream base has no constructible parent VALUE: its state is
        // installed on `this` by the dedicated `super(...)` init
        // (`lower_stream_super_init`), and that edge is the construction.
        if owner.web_stream_base().is_some() {
            return false;
        }
        let Some(parent) = static_heritage(ctx, owner) else {
            return true;
        };
        let Some(parent) = parent else {
            return false;
        };
        if parent.constructor.is_some()
            || ctx
                .imported_class_ctors
                .get(&parent.name)
                .is_some_and(|ctor| ctor.has_own_constructor)
        {
            return false;
        }
        owner = parent;
    }
    true
}

/// A class that `class` extends reads variables of the function it is declared
/// in, in a field initializer or in its written constructor. Those values belong
/// to one evaluation of that class, and only its own constructor binds them:
/// a construction that runs its initializers or its body in place reads them
/// unbound, or from another evaluation.
fn ancestor_reads_captures(ctx: &FnCtx<'_>, class: &Class) -> bool {
    let mut owner = class;
    for _ in 0..64 {
        let Some(parent) = owner
            .extends_name
            .as_deref()
            .and_then(|name| ctx.classes.get(name).copied())
        else {
            return false;
        };
        if construction_reads_captures(ctx, parent) {
            return true;
        }
        owner = parent;
    }
    false
}

fn construction_reads_captures(ctx: &FnCtx<'_>, class: &Class) -> bool {
    let Some(ctor) = class.constructor.as_ref() else {
        return false;
    };
    let captured: std::collections::HashSet<_> = (ctor.params.iter())
        .filter(|param| perry_hir::cap_fields::is_cap_field_name(&param.name))
        .map(|param| param.id)
        .collect();
    if captured.is_empty() {
        return false;
    }
    let mut refs = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for init in class.fields.iter().filter_map(|field| field.init.as_ref()) {
        perry_hir::analysis::collect_local_refs_expr(init, &mut refs, &mut visited);
    }
    // The body, but not a field, finds the variables of a class that is evaluated
    // at most once in that class's environment.
    let once = super::class_env::class_env_state_global(ctx, &class.name).is_none()
        && super::class_env::class_env_global(ctx, &class.name, 0).is_some();
    for stmt in ctor.body.iter().filter(|_| !once) {
        if !binds_capture(stmt, &captured) {
            perry_hir::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut visited);
        }
    }
    refs.iter().any(|id| captured.contains(id))
}

/// A statement lowering adds to a constructor for its captures: binding the
/// parameter, or storing it on the instance or in the class environment.
fn binds_capture(
    stmt: &perry_hir::Stmt,
    captured: &std::collections::HashSet<perry_hir::types::LocalId>,
) -> bool {
    let is_capture = |value: &Expr| matches!(value, Expr::LocalGet(id) if captured.contains(id));
    match stmt {
        perry_hir::Stmt::Expr(Expr::LocalSet(id, value)) => {
            captured.contains(id) && matches!(**value, Expr::ClassCaptureValue { .. })
        }
        perry_hir::Stmt::Expr(Expr::PropertySet {
            property, value, ..
        }) => perry_hir::cap_fields::is_cap_field_name(property) && is_capture(value),
        perry_hir::Stmt::Expr(Expr::ClassEnvSet { value, .. }) => is_capture(value),
        _ => false,
    }
}

/// A construction that inlines `class`'s whole chain (scalar replacement
/// stores every ancestor's fields and runs every ancestor body in place)
/// performs each `super()` through the named parent. GetSuperConstructor
/// (ECMA-262 13.3.7.2) reads the active function's [[GetPrototypeOf]] at call
/// time, so that is the construction only while every edge from `class` to
/// its root is proven unrelinked and is the class it names
/// ([`static_heritage`]); otherwise the construction follows the live edges.
pub(crate) fn chain_is_static(ctx: &FnCtx<'_>, class: &Class) -> bool {
    if ancestor_reads_captures(ctx, class) {
        return false;
    }
    let mut owner = class;
    for _ in 0..64 {
        let derived = owner.extends_name.is_some()
            || owner.extends_expr.is_some()
            || owner.extends.is_some()
            || owner.native_extends.is_some();
        if !derived {
            return true;
        }
        match static_heritage(ctx, owner) {
            Some(Some(parent)) => owner = parent,
            _ => return false,
        }
    }
    false
}

/// A default descendant must not inline an ancestor body already being lowered.
/// The ancestor has temporarily replaced the leaf on class_stack.
pub(crate) fn default_body_is_active(ctx: &FnCtx<'_>, class: &Class) -> bool {
    let mut owner = class;
    for _ in 0..ctx.classes.len() {
        if owner.constructor.is_some() {
            let id = lexical_class_id(ctx, owner);
            return ctx.class_stack.iter().any(|name| {
                ctx.classes
                    .get(name)
                    .is_some_and(|c| lexical_class_id(ctx, c) == id)
            });
        }
        let Some(parent) = owner
            .extends_name
            .as_deref()
            .and_then(|n| ctx.classes.get(n).copied())
        else {
            break;
        };
        owner = parent;
    }
    false
}

/// `byte_offset` is the `super(...)` call's source position (`0` when
/// synthesized); the checked arm marks it where an Error-family base captures
/// its stack.
pub(crate) fn call(
    ctx: &mut FnCtx<'_>,
    class: &Class,
    args: &[Expr],
    byte_offset: u32,
) -> Result<String> {
    if let Some(plan) = super::checked_super::plan(ctx, class) {
        return super::checked_super::call(ctx, class, args, &plan, byte_offset);
    }
    call_live(ctx, class, args, byte_offset)
}

/// `byte_offset` is the source `super(...)`'s position (`0` when synthesized):
/// a parent that builds an Error captures its stack inside this construct, so
/// the construct call carries the `super(...)` line (ERRLINE1).
pub(crate) fn call_live(
    ctx: &mut FnCtx<'_>,
    class: &Class,
    args: &[Expr],
    byte_offset: u32,
) -> Result<String> {
    crate::rooting::with_rooted_group(ctx, args.len() + 1, |ctx, group| {
        let mut ids = Vec::new();
        for arg in args {
            ids.push(group.lower(ctx, arg, true)?);
        }
        // GetSuperConstructor observes prototype writes performed by arguments.
        let lexical_id = lexical_class_id(ctx, class);
        let parent = ctx.block().call(
            DOUBLE,
            "js_class_super_parent",
            &[(I32, &lexical_id.to_string())],
        );
        let parent = group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &parent, true);
        // Preparation can collect: only now reread and pack rooted arguments.
        let values = ids
            .into_iter()
            .map(|id| group.reread(ctx, id))
            .collect::<Result<Vec<_>>>()?;
        let (ptr, mut len) = crate::lower_call::emit_method_args_buffer(ctx, &values);
        if class.constructor.is_none() {
            len = passed_count(ctx, &values);
        }
        let save = crate::rooting::new_target_save_for_super(ctx);
        let site = super::new_dynamic::construct_site(ctx);
        let this = ctx
            .this_stack
            .last()
            .cloned()
            .map(|slot| ctx.block().load(DOUBLE, &slot))
            .unwrap_or_else(|| {
                crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
            });
        let parent = group.reread_emitted(ctx, parent);
        crate::expr::calls::emit_call_location_at(ctx, byte_offset);
        let result = ctx.block().call(
            DOUBLE,
            "js_class_value_super_construct_site",
            &[
                (DOUBLE, &parent),
                (DOUBLE, &this),
                (PTR, &ptr),
                (I64, &len),
                (PTR, &site),
            ],
        );
        if let Some(save) = save.as_ref() {
            crate::rooting::new_target_restore(ctx, save);
        }
        bind(ctx, &result)?;
        crate::lower_call::apply_field_initializers_recursive(
            ctx,
            &class.name,
            crate::lower_call::FieldInitMode::SelfOnly,
        )?;
        Ok(ctx
            .this_stack
            .last()
            .cloned()
            .map(|slot| ctx.block().load(DOUBLE, &slot))
            .unwrap_or(result))
    })
}

/// How many of a default constructor's parameters its `super(...args)` passes
/// on: callers pad the fixed band with `undefined`, which a parent that counts
/// its arguments (`Array`) must not see. An `undefined` the program passed last
/// looks like the padding and is dropped too.
fn passed_count(ctx: &mut FnCtx<'_>, values: &[String]) -> String {
    let mut count = "0".to_string();
    for (index, value) in values.iter().enumerate() {
        let bits = ctx.block().bitcast_double_to_i64(value);
        let passed = ctx
            .block()
            .icmp_ne(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
        count = ctx
            .block()
            .select(I1, &passed, I64, &(index + 1).to_string(), &count);
    }
    count
}

/// The arguments a default constructor passes on when the constructor it
/// reaches takes a packed list (`...rest`, `arguments`). `params` adopt that
/// constructor's by position and hold the list already packed, so it is spread
/// again. `None` where every parameter is passed on as it is.
pub(crate) fn forwarded_list(
    ctx: &FnCtx<'_>,
    class: &Class,
    params: &[perry_hir::Param],
) -> Option<Vec<perry_hir::CallArg>> {
    use perry_hir::CallArg;
    if let Some((_, ctor)) =
        crate::codegen::imported_parent_ctor(class, ctx.classes, ctx.imported_class_ctors)
    {
        let fixed = ctor.fixed_params()?;
        if ctor.param_count != params.len() {
            return None;
        }
        if ctor.has_synthetic_arguments {
            let all = params.last()?;
            return Some(vec![CallArg::Spread(Expr::LocalGet(all.id))]);
        }
        let mut args: Vec<_> = params[..fixed]
            .iter()
            .map(|p| CallArg::Expr(Expr::LocalGet(p.id)))
            .collect();
        args.push(CallArg::Spread(Expr::LocalGet(params[fixed].id)));
        return Some(args);
    }
    let mut owner = class;
    for _ in 0..64 {
        if owner.extends_expr.is_some() || owner.native_extends.is_some() {
            return None;
        }
        owner = ctx.classes.get(owner.extends_name.as_deref()?).copied()?;
        if owner.is_imported_stub() {
            return None;
        }
        if owner.constructor.is_some() {
            break;
        }
    }
    let target = &owner.constructor.as_ref()?.params;
    let captures = |p: &perry_hir::Param| perry_hir::cap_fields::is_cap_field_name(&p.name);
    if target.len() != params.len() || target.iter().any(captures) {
        return None;
    }
    let pairs = || target.iter().zip(params);
    // `arguments` holds every argument, the named ones included.
    if let Some((_, all)) = pairs().find(|(p, _)| p.arguments_object.is_some()) {
        return Some(vec![CallArg::Spread(Expr::LocalGet(all.id))]);
    }
    target.iter().any(|p| p.is_rest).then(|| {
        pairs()
            .map(|(p, slot)| {
                let value = Expr::LocalGet(slot.id);
                if p.is_rest {
                    CallArg::Spread(value)
                } else {
                    CallArg::Expr(value)
                }
            })
            .collect()
    })
}

/// Bind `this` to what the parent constructor returned: `result` when it is an
/// object, the instance otherwise.
pub(crate) fn bind(ctx: &mut FnCtx<'_>, result: &str) -> Result<()> {
    let Some(slot) = ctx.this_stack.last().cloned() else {
        return super::this_super_call::bind_derived_this_after_super(ctx);
    };
    let this = ctx.block().load(DOUBLE, &slot);
    let bound = crate::lower_call::emit_ctor_return_override(ctx, &this, result, false);
    super::this_super_call::bind_derived_this_to(ctx, &bound)
}

/// Route a mutable default-ctor chain through its own registered constructor;
/// it must not be collapsed to the definition-time ancestor at the new site.
pub(crate) fn new(ctx: &mut FnCtx<'_>, name: &str, args: &[Expr]) -> Result<String> {
    // Imported stubs all have id 0. Preserve the requested binding (including
    // namespace qualification), following only explicit specialization names.
    let mut lexical_name = name;
    for _ in 0..ctx.classes.len() {
        let Some(origin) = ctx
            .classes
            .get(lexical_name)
            .and_then(|class| class.specialized_from.as_deref())
        else {
            break;
        };
        lexical_name = origin;
    }
    let callee = Expr::ClassRef(lexical_name.to_owned());
    crate::rooting::with_rooted_group(ctx, args.len() + 1, |ctx, group| {
        let f = lower_expr(ctx, &callee)?;
        let f = group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &f, true);
        let mut ids = Vec::new();
        for arg in args {
            ids.push(group.lower(ctx, arg, true)?);
        }
        let values = ids
            .into_iter()
            .map(|id| group.reread(ctx, id))
            .collect::<Result<Vec<_>>>()?;
        let (ptr, len) = crate::lower_call::emit_method_args_buffer(ctx, &values);
        let site = super::new_dynamic::construct_site(ctx);
        let f = group.reread_emitted(ctx, f);
        Ok(ctx.block().call(
            DOUBLE,
            "js_new_function_construct_site",
            &[(DOUBLE, &f), (PTR, &ptr), (I64, &len), (PTR, &site)],
        ))
    })
}
