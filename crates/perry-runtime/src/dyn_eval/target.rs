//! What an assignment, an update or a destructuring pattern writes to. The
//! object and the key are evaluated once, before the value.

use perry_parser::swc_ecma_ast as ast;

use super::bridge::{self, throw_unsupported};
use super::class::{self, private_get, private_set};
use super::expr::{assign_name, eval_expr, eval_ident};
use super::interp::Ctx;
use super::{root_get, root_push, roots_truncate};

pub(super) enum Target<'a> {
    Name(&'a str),
    /// Root indices of the object and the key.
    Member(usize, usize),
    /// Root index of the object, and the name.
    Private(usize, &'a ast::PrivateName),
    /// Root index of the key of `super[key]`.
    Super(usize),
}

pub(super) fn of_simple<'a>(
    ctx: &Ctx,
    target: &'a ast::SimpleAssignTarget,
    env_idx: usize,
) -> Target<'a> {
    match target {
        ast::SimpleAssignTarget::Ident(name) => Target::Name(&name.id.sym),
        ast::SimpleAssignTarget::Member(member) => of_member(ctx, member, env_idx),
        ast::SimpleAssignTarget::SuperProp(prop) => {
            Target::Super(root_push(class::super_key(ctx, prop, env_idx)))
        }
        ast::SimpleAssignTarget::Paren(paren) => of_expr(ctx, &paren.expr, env_idx),
        _ => throw_unsupported("assignment to this target form"),
    }
}

pub(super) fn of_expr<'a>(ctx: &Ctx, expr: &'a ast::Expr, env_idx: usize) -> Target<'a> {
    match expr {
        ast::Expr::Ident(name) => Target::Name(&name.sym),
        ast::Expr::Member(member) => of_member(ctx, member, env_idx),
        ast::Expr::SuperProp(prop) => {
            Target::Super(root_push(class::super_key(ctx, prop, env_idx)))
        }
        ast::Expr::Paren(paren) => of_expr(ctx, &paren.expr, env_idx),
        _ => throw_unsupported("assignment to this expression form"),
    }
}

pub(super) fn of_member<'a>(ctx: &Ctx, member: &'a ast::MemberExpr, env_idx: usize) -> Target<'a> {
    let object_idx = root_push(eval_expr(ctx, &member.obj, env_idx));
    let key = match &member.prop {
        ast::MemberProp::Ident(name) => bridge::make_string(&name.sym),
        ast::MemberProp::Computed(key) => eval_expr(ctx, &key.expr, env_idx),
        ast::MemberProp::PrivateName(name) => return Target::Private(object_idx, name),
    };
    Target::Member(object_idx, root_push(key))
}

impl Target<'_> {
    /// Read the target before it is written: its key becomes a property key
    /// here, so an object key runs its `toString` once.
    pub(super) fn read(&self, ctx: &Ctx, env_idx: usize) -> f64 {
        match *self {
            Target::Name(name) => eval_ident(ctx, name, env_idx),
            Target::Member(object_idx, key_idx) => {
                if crate::value::JSValue::from_bits(root_get(key_idx).to_bits()).is_pointer()
                    && !bridge::is_nullish(root_get(object_idx))
                {
                    let key = unsafe { crate::object::js_to_property_key(root_get(key_idx)) };
                    super::root_set(key_idx, key);
                }
                bridge::get_index(root_get(object_idx), root_get(key_idx))
            }
            Target::Private(object_idx, name) => {
                private_get(root_get(object_idx), &name.name, env_idx)
            }
            Target::Super(key_idx) => class::super_get(ctx, root_get(key_idx), env_idx),
        }
    }

    pub(super) fn write(&self, ctx: &Ctx, value: f64, env_idx: usize) {
        match *self {
            Target::Name(name) => assign_name(ctx, name, value, env_idx),
            Target::Member(object_idx, key_idx) => {
                bridge::set_index(root_get(object_idx), root_get(key_idx), value, ctx.strict)
            }
            Target::Private(object_idx, name) => {
                private_set(root_get(object_idx), &name.name, value, env_idx);
            }
            Target::Super(key_idx) => class::super_set(ctx, root_get(key_idx), value, env_idx),
        }
    }
}

/// Assignment to an expression target of a destructuring pattern.
pub(super) fn assign_to_expr(ctx: &Ctx, expr: &ast::Expr, value: f64, env_idx: usize) {
    let value_idx = root_push(value);
    let target = of_expr(ctx, expr, env_idx);
    target.write(ctx, root_get(value_idx), env_idx);
    roots_truncate(value_idx);
}
