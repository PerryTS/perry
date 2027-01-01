//! Expression evaluator for #6559.
//!
//! Classes and `super` are in `class`, assignment targets in `target`,
//! iterables in `iterate`. What none of them runs throws the #6559 diagnostic
//! naming the construct.

use perry_parser::{Spanned, swc_ecma_ast as ast};

use super::bridge::{self, throw_unsupported};
use super::interp::{
    Ctx, arrow_expr, bind_array, bind_object, function_expr, method_closure, name_function,
    text_range,
};
use super::target::{self, Target};
use super::{class, env, iterate, root_get, root_push, roots_len, roots_truncate};

pub(crate) fn eval_expr(ctx: &Ctx, expr: &ast::Expr, env_idx: usize) -> f64 {
    // #7803: the interpreter's cooperative GC safepoint. Inert unless
    // `PERRY_GC_INTERP_SAFEPOINTS=1` — see `super::interp_safepoint`.
    super::interp_safepoint();
    use ast::Expr::*;
    match expr {
        Paren(p) => eval_expr(ctx, &p.expr, env_idx),
        Ident(i) => eval_ident(ctx, &i.sym, env_idx),
        This(_) => class::this_value(ctx, env_idx),
        Lit(l) => eval_lit(l),
        Tpl(t) => eval_template(ctx, t, env_idx),
        Array(a) => eval_array_lit(ctx, a, env_idx),
        Object(o) => eval_object_lit(ctx, o, env_idx),
        Fn(f) => function_expr(ctx, f, env_idx),
        Arrow(a) => arrow_expr(ctx, a, env_idx),
        Unary(u) => eval_unary(ctx, u, env_idx),
        Update(u) => eval_update(ctx, u, env_idx),
        Bin(b) => eval_binary(ctx, b, env_idx),
        Assign(a) => eval_assign(ctx, a, env_idx),
        Cond(c) => {
            let test = eval_expr(ctx, &c.test, env_idx);
            if bridge::truthy(test) {
                eval_expr(ctx, &c.cons, env_idx)
            } else {
                eval_expr(ctx, &c.alt, env_idx)
            }
        }
        Member(m) => eval_member(ctx, m, env_idx),
        Call(c) => eval_call(ctx, c, env_idx),
        New(n) => eval_new(ctx, n, env_idx),
        Seq(s) => {
            let mut last = bridge::undefined();
            for e in &s.exprs {
                last = eval_expr(ctx, e, env_idx);
            }
            last
        }
        OptChain(o) => {
            eval_chain(ctx, o, env_idx).map_or_else(bridge::undefined, |(value, _)| value)
        }
        Await(_) => throw_unsupported("await (async interpreted code)"),
        Yield(_) => throw_unsupported("yield (generator interpreted code)"),
        Class(c) => {
            let name = c.ident.as_ref().map(|name| &*name.sym);
            class::eval_class(ctx, &c.class, name, name.unwrap_or_default(), env_idx)
        }
        TaggedTpl(_) => throw_unsupported("tagged template literal"),
        SuperProp(p) => {
            let key = class::super_key(ctx, p, env_idx);
            class::super_get(ctx, key, env_idx)
        }
        // Only the text of an `eval` in compiled code finds none.
        MetaProp(_) => env::hidden(root_get(env_idx), env::NEW_TARGET)
            .unwrap_or_else(|| throw_unsupported("new.target of a compiled function")),
        Invalid(_) => throw_unsupported("invalid expression"),
        _ => throw_unsupported("expression form outside the interpreter subset"),
    }
}

/// [`eval_expr`] of a value that takes the name of what it is assigned to.
pub(super) fn eval_named(ctx: &Ctx, expr: &ast::Expr, name: &str, env_idx: usize) -> f64 {
    match expr {
        ast::Expr::Class(c) if c.ident.is_none() => {
            class::eval_class(ctx, &c.class, None, name, env_idx)
        }
        ast::Expr::Paren(p) => eval_named(ctx, &p.expr, name, env_idx),
        ast::Expr::Arrow(_) | ast::Expr::Fn(ast::FnExpr { ident: None, .. })
            if !name.is_empty() =>
        {
            name_function(eval_expr(ctx, expr, env_idx), name)
        }
        _ => eval_expr(ctx, expr, env_idx),
    }
}

/// Assign to an identifier.
pub(super) fn assign_name(ctx: &Ctx, name: &str, value: f64, env_idx: usize) {
    env::assign(root_get(env_idx), name, value, ctx.strict, ctx.global_idx);
}

// ── identifiers ────────────────────────────────────────────────────────────

pub(super) fn eval_ident(ctx: &Ctx, name: &str, env_idx: usize) -> f64 {
    let _ = ctx;
    if let Some(v) = env::lookup(root_get(env_idx), name) {
        return v;
    }
    match name {
        "undefined" => return bridge::undefined(),
        "NaN" => return bridge::make_number(f64::NAN),
        "Infinity" => return bridge::make_number(f64::INFINITY),
        "globalThis" => return root_get(ctx.global_idx),
        _ => {}
    }
    let global =
        bridge::global_lookup(root_get(ctx.global_idx), root_get(ctx.intrinsics_idx), name);
    if !bridge::is_undefined(global) {
        return global;
    }
    if global_has_own(ctx, name) {
        return global;
    }
    bridge::throw_reference_error(&format!("{name} is not defined"))
}

fn global_has_own(ctx: &Ctx, name: &str) -> bool {
    let global = root_get(ctx.global_idx);
    bridge::global_has_property(global, name)
        || !bridge::is_undefined(bridge::global_lookup(
            global,
            root_get(ctx.intrinsics_idx),
            name,
        ))
}

// ── literals ───────────────────────────────────────────────────────────────

fn eval_lit(lit: &ast::Lit) -> f64 {
    match lit {
        ast::Lit::Str(s) => match s.value.as_str() {
            Some(text) => bridge::make_string(text),
            None => bridge::make_string(&String::from_utf8_lossy(s.value.as_bytes())),
        },
        ast::Lit::Num(n) => bridge::make_number(n.value),
        ast::Lit::Bool(b) => bridge::boolean(b.value),
        ast::Lit::Null(_) => bridge::null(),
        ast::Lit::Regex(r) => bridge::make_regex(&r.exp, &r.flags),
        ast::Lit::BigInt(_) => throw_unsupported("bigint literal"),
        ast::Lit::JSXText(_) => throw_unsupported("JSX"),
    }
}

fn eval_template(ctx: &Ctx, tpl: &ast::Tpl, env_idx: usize) -> f64 {
    // quasi0 expr0 quasi1 expr1 … quasiN — build via the runtime's dynamic
    // string concat so ToString semantics match compiled code exactly.
    let acc_idx = root_push(bridge::make_string(cooked_str(&tpl.quasis[0]).as_ref()));
    for (i, e) in tpl.exprs.iter().enumerate() {
        let v = eval_expr(ctx, e, env_idx);
        let v_idx = root_push(v);
        let s = bridge::to_string_value(root_get(v_idx));
        let joined = unsafe { crate::value::js_dynamic_string_or_number_add(root_get(acc_idx), s) };
        super::root_set(acc_idx, joined);
        roots_truncate(v_idx);
        let quasi = bridge::make_string(cooked_str(&tpl.quasis[i + 1]).as_ref());
        let joined =
            unsafe { crate::value::js_dynamic_string_or_number_add(root_get(acc_idx), quasi) };
        super::root_set(acc_idx, joined);
    }
    let result = root_get(acc_idx);
    roots_truncate(acc_idx);
    result
}

fn cooked_str(q: &ast::TplElement) -> String {
    match &q.cooked {
        Some(c) => String::from_utf8_lossy(c.as_bytes()).into_owned(),
        None => q.raw.to_string(),
    }
}

fn eval_array_lit(ctx: &Ctx, a: &ast::ArrayLit, env_idx: usize) -> f64 {
    let arr_idx = root_push(bridge::array_new());
    for elem in &a.elems {
        match elem {
            None => bridge::array_push_rooted(arr_idx, f64::from_bits(crate::value::TAG_HOLE)),
            Some(e) if e.spread.is_some() => {
                let src = eval_expr(ctx, &e.expr, env_idx);
                let src_idx = root_push(iterate::values(src));
                let len = bridge::array_length(root_get(src_idx));
                for i in 0..len {
                    let v = bridge::array_get(root_get(src_idx), i);
                    bridge::array_push_rooted(arr_idx, v);
                }
                roots_truncate(src_idx);
            }
            Some(e) => {
                let v = eval_expr(ctx, &e.expr, env_idx);
                bridge::array_push_rooted(arr_idx, v);
            }
        }
    }
    let arr = bridge::attach_intrinsic_prototype(
        root_get(arr_idx),
        root_get(ctx.intrinsics_idx),
        "Array",
    );
    roots_truncate(arr_idx);
    arr
}

/// The literals [`born_literal`] takes: more names are rare, and each is
/// compared with every other.
const BORN_NAMES: usize = 16;

/// The name and the value of a property that a literal can be born with.
fn born_property(prop: &ast::PropOrSpread) -> Option<(&str, Option<&ast::Expr>)> {
    let ast::PropOrSpread::Prop(prop) = prop else {
        return None;
    };
    let (name, value) = match prop.as_ref() {
        ast::Prop::Shorthand(name) => (&*name.sym, None),
        ast::Prop::KeyValue(kv) => match &kv.key {
            ast::PropName::Ident(name) => (&*name.sym, Some(&*kv.value)),
            ast::PropName::Str(name) => (name.value.as_str()?, Some(&*kv.value)),
            _ => return None,
        },
        _ => return None,
    };
    let index = name.as_bytes().first().is_none_or(u8::is_ascii_digit);
    (!index && name != "__proto__").then_some((name, value))
}

/// A literal whose properties are all plain and have distinct names gets them
/// in one step, after their values.
fn born_literal(ctx: &Ctx, o: &ast::ObjectLit, env_idx: usize) -> Option<f64> {
    if o.props.is_empty() || o.props.len() > BORN_NAMES {
        return None;
    }
    let mut entries: Vec<(&str, f64)> = Vec::with_capacity(o.props.len());
    let mut values = [None; BORN_NAMES];
    for (prop, slot) in o.props.iter().zip(&mut values) {
        let (name, value) = born_property(prop)?;
        *slot = value;
        if entries.iter().any(|(other, _)| *other == name) {
            return None;
        }
        entries.push((name, bridge::undefined()));
    }
    let base = roots_len();
    for (index, ((name, _), value)) in entries.iter().zip(values).enumerate() {
        let value = match value {
            Some(value) => eval_named(ctx, value, name, env_idx),
            None => eval_ident(ctx, name, env_idx),
        };
        roots_truncate(base + index);
        root_push(value);
    }
    for (index, entry) in entries.iter_mut().enumerate() {
        entry.1 = root_get(base + index);
    }
    let object = bridge::object_born(&entries);
    roots_truncate(base);
    let intrinsics = root_get(ctx.intrinsics_idx);
    Some(bridge::attach_intrinsic_prototype(
        object, intrinsics, "Object",
    ))
}

fn eval_object_lit(ctx: &Ctx, o: &ast::ObjectLit, env_idx: usize) -> f64 {
    if let Some(object) = born_literal(ctx, o, env_idx) {
        return object;
    }
    let object = bridge::attach_intrinsic_prototype(
        bridge::object_new(),
        root_get(ctx.intrinsics_idx),
        "Object",
    );
    let obj_idx = root_push(object);
    // Until the literal has an accessor, assigning a property is defining it.
    let mut has_accessor = false;
    for prop in &o.props {
        let base = roots_len();
        match prop {
            ast::PropOrSpread::Spread(s) => {
                // `{ ...src }` — copy own enumerable props (zod's issue-path
                // rewriting relies on this).
                let src = eval_expr(ctx, &s.expr, env_idx);
                if bridge::is_nullish(src) {
                    continue;
                }
                let src_idx = root_push(src);
                let keys = bridge::own_keys(root_get(src_idx));
                let keys_idx = root_push(keys);
                let len = bridge::array_length(root_get(keys_idx));
                for i in 0..len {
                    let key = bridge::array_get(root_get(keys_idx), i);
                    let key_idx = root_push(key);
                    let value = bridge::get_index(root_get(src_idx), root_get(key_idx));
                    put_own(obj_idx, key_idx, value, has_accessor);
                    roots_truncate(key_idx);
                }
            }
            ast::PropOrSpread::Prop(p) => match p.as_ref() {
                ast::Prop::Shorthand(ident) => {
                    let value = eval_ident(ctx, &ident.sym, env_idx);
                    let define = has_accessor || ident.sym == "__proto__";
                    put_named(obj_idx, &ident.sym, value, define);
                }
                ast::Prop::KeyValue(kv) => match &kv.key {
                    ast::PropName::Ident(name) if name.sym == "__proto__" => {
                        let value = eval_expr(ctx, &kv.value, env_idx);
                        put_named(obj_idx, "__proto__", value, false);
                    }
                    ast::PropName::Str(name) if name.value == *"__proto__" => {
                        let value = eval_expr(ctx, &kv.value, env_idx);
                        put_named(obj_idx, "__proto__", value, false);
                    }
                    ast::PropName::Ident(name) => {
                        let value = eval_named(ctx, &kv.value, &name.sym, env_idx);
                        put_named(obj_idx, &name.sym, value, has_accessor);
                    }
                    key => {
                        let key_idx = root_push(property_key(ctx, key, env_idx));
                        let value = match kv.value.as_ref() {
                            ast::Expr::Lit(_) | ast::Expr::Ident(_) => {
                                eval_expr(ctx, &kv.value, env_idx)
                            }
                            value => eval_named(ctx, value, &key_name(root_get(key_idx)), env_idx),
                        };
                        put_own(obj_idx, key_idx, value, has_accessor);
                    }
                },
                ast::Prop::Method(m) => {
                    let range = text_range(&m.key, &m.function.span());
                    let kind = ast::MethodKind::Method;
                    define_literal_method(ctx, obj_idx, &m.key, &m.function, range, kind, env_idx);
                }
                ast::Prop::Getter(g) => {
                    has_accessor = true;
                    let range = text_range(g, g);
                    let kind = ast::MethodKind::Getter;
                    define_literal_method(ctx, obj_idx, &g.key, &g.function, range, kind, env_idx);
                }
                ast::Prop::Setter(s) => {
                    has_accessor = true;
                    let range = text_range(s, s);
                    let kind = ast::MethodKind::Setter;
                    define_literal_method(ctx, obj_idx, &s.key, &s.function, range, kind, env_idx);
                }
                ast::Prop::Assign(_) => throw_unsupported("invalid object literal property"),
            },
        }
        roots_truncate(base);
    }
    let obj = root_get(obj_idx);
    roots_truncate(obj_idx);
    obj
}

fn define_literal_method(
    ctx: &Ctx,
    obj_idx: usize,
    key: &ast::PropName,
    function: &ast::Function,
    range: std::ops::Range<usize>,
    kind: ast::MethodKind,
    env_idx: usize,
) {
    let key_idx = root_push(property_key(ctx, key, env_idx));
    let value = method_closure(ctx, function, range, env_idx, obj_idx);
    let value_idx = root_push(value);
    class::define_method(obj_idx, key_idx, value_idx, kind, true);
}

fn put_named(obj_idx: usize, name: &str, value: f64, define: bool) {
    let value_idx = root_push(value);
    let key = bridge::make_string(name);
    let (object, value) = (root_get(obj_idx), root_get(value_idx));
    if define {
        bridge::define_data(object, key, value);
    } else {
        bridge::set_index(object, key, value, false);
    }
}

fn put_own(obj_idx: usize, key_idx: usize, value: f64, define: bool) {
    let (object, key) = (root_get(obj_idx), root_get(key_idx));
    if define || crate::proto_key_guard::key_is_proto(key) {
        bridge::define_data(object, key, value);
    } else {
        bridge::set_index(object, key, value, false);
    }
}

/// The property key a `PropName` spells: a string or a symbol.
pub(super) fn property_key(ctx: &Ctx, key: &ast::PropName, env_idx: usize) -> f64 {
    match key {
        ast::PropName::Ident(name) => bridge::make_string(&name.sym),
        ast::PropName::Str(text) => {
            bridge::make_string(&String::from_utf8_lossy(text.value.as_bytes()))
        }
        ast::PropName::Num(number) => bridge::to_string_value(bridge::make_number(number.value)),
        ast::PropName::Computed(computed) => {
            let key = eval_expr(ctx, &computed.expr, env_idx);
            // SAFETY: a live value.
            unsafe { crate::object::js_to_property_key(key) }
        }
        ast::PropName::BigInt(number) => bridge::make_string(&number.value.to_string()),
    }
}

/// The name a function gets from its property key.
pub(super) fn key_name(key: f64) -> String {
    if let Some(text) = bridge::read_string(key) {
        return text;
    }
    // SAFETY: a property key that is no string is a symbol.
    unsafe {
        crate::symbol::symbol_function_name(crate::value::js_nanbox_get_pointer(key) as usize)
    }
}

// ── unary / update ─────────────────────────────────────────────────────────

fn eval_unary(ctx: &Ctx, u: &ast::UnaryExpr, env_idx: usize) -> f64 {
    use ast::UnaryOp::*;
    match u.op {
        TypeOf => {
            // `typeof missingIdent` must not throw.
            if let ast::Expr::Ident(i) = u.arg.as_ref()
                && !env::is_bound(root_get(env_idx), &i.sym)
                && !global_has_own(ctx, &i.sym)
            {
                let special = matches!(&*i.sym, "undefined" | "NaN" | "Infinity" | "globalThis");
                if !special {
                    return bridge::make_string("undefined");
                }
            }
            let v = eval_expr(ctx, &u.arg, env_idx);
            bridge::typeof_value(v)
        }
        Bang => {
            let v = eval_expr(ctx, &u.arg, env_idx);
            bridge::boolean(!bridge::truthy(v))
        }
        Minus => {
            let v = eval_expr(ctx, &u.arg, env_idx);
            let n = bridge::to_number(v);
            bridge::make_number(-n)
        }
        Plus => {
            let v = eval_expr(ctx, &u.arg, env_idx);
            bridge::make_number(bridge::to_number(v))
        }
        Tilde => {
            let v = eval_expr(ctx, &u.arg, env_idx);
            bridge::make_number(!bridge::to_int32(v) as f64)
        }
        Void => {
            let _ = eval_expr(ctx, &u.arg, env_idx);
            bridge::undefined()
        }
        Delete => match u.arg.as_ref() {
            ast::Expr::Member(m) => {
                let base = roots_len();
                let Target::Member(obj_idx, key_idx) = target::of_member(ctx, m, env_idx) else {
                    unreachable!("deleting a private member is a SyntaxError");
                };
                let deleted = bridge::delete_index(root_get(obj_idx), root_get(key_idx));
                roots_truncate(base);
                bridge::boolean(deleted)
            }
            ast::Expr::SuperProp(_) => {
                bridge::throw_reference_error("Unsupported reference to 'super'")
            }
            _ => {
                let _ = eval_expr(ctx, &u.arg, env_idx);
                bridge::boolean(true)
            }
        },
    }
}

fn eval_update(ctx: &Ctx, u: &ast::UpdateExpr, env_idx: usize) -> f64 {
    let base = roots_len();
    let target = target::of_expr(ctx, &u.arg, env_idx);
    let old_num = bridge::to_number(target.read(ctx, env_idx));
    let delta = if u.op == ast::UpdateOp::PlusPlus {
        1.0
    } else {
        -1.0
    };
    let new_value = bridge::make_number(old_num + delta);
    target.write(ctx, new_value, env_idx);
    if !matches!(target, Target::Name(_)) {
        roots_truncate(base);
    }
    if u.prefix {
        new_value
    } else {
        bridge::make_number(old_num)
    }
}

// ── binary ─────────────────────────────────────────────────────────────────

fn eval_binary(ctx: &Ctx, b: &ast::BinExpr, env_idx: usize) -> f64 {
    use ast::BinaryOp::*;
    // Short-circuit forms first.
    match b.op {
        LogicalAnd => {
            let l = eval_expr(ctx, &b.left, env_idx);
            if !bridge::truthy(l) {
                return l;
            }
            return eval_expr(ctx, &b.right, env_idx);
        }
        LogicalOr => {
            let l = eval_expr(ctx, &b.left, env_idx);
            if bridge::truthy(l) {
                return l;
            }
            return eval_expr(ctx, &b.right, env_idx);
        }
        NullishCoalescing => {
            let l = eval_expr(ctx, &b.left, env_idx);
            if !bridge::is_nullish(l) {
                return l;
            }
            return eval_expr(ctx, &b.right, env_idx);
        }
        _ => {}
    }
    if let (In, ast::Expr::PrivateName(name)) = (b.op, b.left.as_ref()) {
        let object = eval_expr(ctx, &b.right, env_idx);
        return bridge::boolean(class::private_in(&name.name, object, env_idx));
    }
    let l = eval_expr(ctx, &b.left, env_idx);
    let l_idx = root_push(l);
    let r = eval_expr(ctx, &b.right, env_idx);
    let r_idx = root_push(r);
    let result = binary(b.op, root_get(l_idx), root_get(r_idx));
    roots_truncate(l_idx);
    result
}

/// A binary operator that evaluates both operands.
fn binary(op: ast::BinaryOp, l: f64, r: f64) -> f64 {
    use ast::BinaryOp::*;
    match op {
        Add => unsafe { crate::value::js_dynamic_string_or_number_add(l, r) },
        Sub => unsafe { crate::value::js_dynamic_sub(l, r) },
        Mul => unsafe { crate::value::js_dynamic_mul(l, r) },
        Div => unsafe { crate::value::js_dynamic_div(l, r) },
        Mod => unsafe { crate::value::js_dynamic_mod(l, r) },
        Exp => unsafe { crate::value::js_dynamic_pow(l, r) },
        BitAnd => unsafe { crate::value::js_dynamic_bitand(l, r) },
        BitOr => unsafe { crate::value::js_dynamic_bitor(l, r) },
        BitXor => unsafe { crate::value::js_dynamic_bitxor(l, r) },
        LShift => unsafe { crate::value::js_dynamic_shl(l, r) },
        RShift => unsafe { crate::value::js_dynamic_shr(l, r) },
        ZeroFillRShift => unsafe { crate::value::js_dynamic_ushr(l, r) },
        EqEq => bridge::boolean(bridge::loose_equals(l, r)),
        NotEq => bridge::boolean(!bridge::loose_equals(l, r)),
        EqEqEq => bridge::boolean(bridge::strict_equals(l, r)),
        NotEqEq => bridge::boolean(!bridge::strict_equals(l, r)),
        Lt => bridge::boolean(bridge::compare(l, r) == -1),
        LtEq => bridge::boolean(matches!(bridge::compare(l, r), -1 | 0)),
        Gt => bridge::boolean(bridge::compare(l, r) == 1),
        GtEq => bridge::boolean(matches!(bridge::compare(l, r), 0 | 1)),
        In => bridge::boolean(bridge::in_operator(l, r)),
        InstanceOf => bridge::boolean(bridge::instanceof(l, r)),
        LogicalAnd | LogicalOr | NullishCoalescing => unreachable!("evaluated by the caller"),
    }
}

// ── member access ──────────────────────────────────────────────────────────

fn eval_member(ctx: &Ctx, m: &ast::MemberExpr, env_idx: usize) -> f64 {
    let obj = eval_expr(ctx, &m.obj, env_idx);
    member_of(ctx, obj, &m.prop, env_idx)
}

/// `obj.prop`, `obj[prop]` or `obj.#prop`.
fn member_of(ctx: &Ctx, obj: f64, prop: &ast::MemberProp, env_idx: usize) -> f64 {
    match prop {
        ast::MemberProp::Ident(i) => bridge::get_member(obj, &i.sym),
        ast::MemberProp::Computed(c) => {
            let obj_idx = root_push(obj);
            let key = eval_expr(ctx, &c.expr, env_idx);
            let value = bridge::get_index(root_get(obj_idx), key);
            roots_truncate(obj_idx);
            value
        }
        ast::MemberProp::PrivateName(name) => class::private_get(obj, &name.name, env_idx),
    }
}

/// One link of an optional chain: its value and the `this` a call of it gets.
/// `None` once a `?.` of the chain met a nullish value.
fn eval_chain(ctx: &Ctx, link: &ast::OptChainExpr, env_idx: usize) -> Option<(f64, f64)> {
    let base = roots_len();
    let result = match link.base.as_ref() {
        ast::OptChainBase::Member(m) => {
            let obj = match m.obj.as_ref() {
                ast::Expr::OptChain(inner) => eval_chain(ctx, inner, env_idx)?.0,
                obj => eval_expr(ctx, obj, env_idx),
            };
            if link.optional && bridge::is_nullish(obj) {
                return None;
            }
            let obj_idx = root_push(obj);
            let value = member_of(ctx, obj, &m.prop, env_idx);
            (value, root_get(obj_idx))
        }
        ast::OptChainBase::Call(call) => {
            let (callee, this) = match call.callee.as_ref() {
                ast::Expr::OptChain(inner) => eval_chain(ctx, inner, env_idx)?,
                callee => eval_call_callee(ctx, callee, env_idx),
            };
            if link.optional && bridge::is_nullish(callee) {
                return None;
            }
            let value = call_value(ctx, &call.callee, callee, this, &call.args, env_idx);
            (value, bridge::undefined())
        }
    };
    roots_truncate(base);
    Some(result)
}

// ── assignment ─────────────────────────────────────────────────────────────

fn eval_assign(ctx: &Ctx, a: &ast::AssignExpr, env_idx: usize) -> f64 {
    let base = roots_len();
    let simple = match &a.left {
        ast::AssignTarget::Simple(simple) => simple,
        ast::AssignTarget::Pat(pat) => {
            let rhs_idx = root_push(eval_expr(ctx, &a.right, env_idx));
            match pat {
                ast::AssignTargetPat::Array(array) => {
                    bind_array(ctx, array, root_get(rhs_idx), env_idx, false);
                }
                ast::AssignTargetPat::Object(object) => {
                    bind_object(ctx, object, root_get(rhs_idx), env_idx, false);
                }
                ast::AssignTargetPat::Invalid(_) => throw_unsupported("invalid assignment pattern"),
            }
            let rhs = root_get(rhs_idx);
            roots_truncate(base);
            return rhs;
        }
    };
    let target = target::of_simple(ctx, simple, env_idx);
    // A parenthesized name gives none.
    let name = match (&target, simple) {
        (Target::Name(name), ast::SimpleAssignTarget::Ident(_)) => *name,
        _ => "",
    };
    let value = match a.op.to_update() {
        None => eval_named(ctx, &a.right, name, env_idx),
        Some(op) => {
            let current = target.read(ctx, env_idx);
            // A logical assignment evaluates its right side only to write it.
            let keeps = match op {
                ast::BinaryOp::LogicalAnd => Some(!bridge::truthy(current)),
                ast::BinaryOp::LogicalOr => Some(bridge::truthy(current)),
                ast::BinaryOp::NullishCoalescing => Some(!bridge::is_nullish(current)),
                _ => None,
            };
            match keeps {
                Some(true) => {
                    roots_truncate(base);
                    return current;
                }
                Some(false) => eval_named(ctx, &a.right, name, env_idx),
                None => {
                    let current_idx = root_push(current);
                    let rhs = eval_expr(ctx, &a.right, env_idx);
                    binary(op, root_get(current_idx), rhs)
                }
            }
        }
    };
    let value_idx = root_push(value);
    target.write(ctx, value, env_idx);
    let value = root_get(value_idx);
    roots_truncate(base);
    value
}

// ── calls ──────────────────────────────────────────────────────────────────

pub(super) fn eval_args(
    ctx: &Ctx,
    args: &[ast::ExprOrSpread],
    env_idx: usize,
) -> crate::gc::HeldValues {
    // Evaluate every argument into rooted slots, then snapshot right before
    // the call (no allocation between the snapshot reads and the dispatch).
    let mut idxs = Vec::with_capacity(args.len());
    for a in args {
        if a.spread.is_some() {
            let src = eval_expr(ctx, &a.expr, env_idx);
            let src_idx = root_push(iterate::values(src));
            let len = bridge::array_length(root_get(src_idx));
            for i in 0..len {
                let v = bridge::array_get(root_get(src_idx), i);
                idxs.push(root_push(v));
            }
        } else {
            let v = eval_expr(ctx, &a.expr, env_idx);
            idxs.push(root_push(v));
        }
    }
    idxs.iter().map(|&i| root_get(i)).collect()
}

/// Call the value that `expr` gave.
fn call_with_args(expr: &ast::Expr, callee: f64, this: f64, args: &[f64]) -> f64 {
    if !crate::object::value_is_callable(callee) && !crate::collection_iter::is_entry_object(callee)
    {
        bridge::throw_type_error(&format!("{} is not a function", callee_text(expr)));
    }
    bridge::call_function(callee, this, args)
}

/// How an error message spells a callee.
fn callee_text(expr: &ast::Expr) -> String {
    let member = |object: &ast::Expr, prop: &ast::MemberProp| {
        let object = callee_text(object);
        match prop {
            ast::MemberProp::Ident(name) => format!("{object}.{}", name.sym),
            ast::MemberProp::PrivateName(name) => format!("{object}.#{}", name.name),
            ast::MemberProp::Computed(key) => match key.expr.as_ref() {
                ast::Expr::Lit(ast::Lit::Str(text)) => {
                    format!(
                        "{object}.{}",
                        String::from_utf8_lossy(text.value.as_bytes())
                    )
                }
                ast::Expr::Lit(ast::Lit::Num(number)) => format!("{object}[{}]", number.value),
                key => format!("{object}[{}]", callee_text(key)),
            },
        }
    };
    match expr {
        ast::Expr::Ident(name) => name.sym.to_string(),
        ast::Expr::This(_) => "this".to_string(),
        ast::Expr::Paren(paren) => callee_text(&paren.expr),
        ast::Expr::Member(m) => member(&m.obj, &m.prop),
        ast::Expr::SuperProp(prop) => match &prop.prop {
            ast::SuperProp::Ident(name) => format!("(intermediate value).{}", name.sym),
            ast::SuperProp::Computed(_) => "(intermediate value)[...]".to_string(),
        },
        _ => "(intermediate value)".to_string(),
    }
}

/// R-INTERP-NS: a method call on a function or a protected holder
/// (`Object.defineProperty(..)`, `Reflect.set(..)`, `Math.__defineGetter__(..)`)
/// reads its callee first and calls it as a value, so the callee word names
/// the built-in the interpreter calls (`bridge::call_function`).
fn resolves_callee_first(base: f64) -> bool {
    crate::object::value_is_callable(base)
        // SAFETY: a live operand.
        || unsafe { crate::object::builtin_proto::interp_protected_holder(base) } != 0
}

fn is_string_codegen_callee(ctx: &Ctx, callee: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callee = scope.root_nanbox_f64(callee);
    ["eval", "Function"].into_iter().any(|name| {
        bridge::get_member(root_get(ctx.intrinsics_idx), name).to_bits()
            == callee.get_nanbox_f64().to_bits()
    })
}

/// Is this a call by the name `Function` in a text that runs? It may run what a
/// marked call may (`crate::text_rule`). Asked before the arguments are
/// evaluated: they are no roots, and the scope chain can call hooks.
fn calls_by_name(ctx: &Ctx, callee: &ast::Expr, env_idx: usize) -> bool {
    crate::text_rule::is_set()
        && matches!(callee, ast::Expr::Ident(name) if name.sym == "Function")
        && env::is_global(root_get(env_idx), "Function", root_get(ctx.global_idx))
}

fn mark_by_name(by_name: bool, callee: f64, args: &[f64]) {
    if by_name && let Some(text) = args.last() {
        crate::text_rule::js_text_mark(callee, *text);
    }
}

fn is_wasm_namespace(ctx: &Ctx, value: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    bridge::get_member(root_get(ctx.intrinsics_idx), "WebAssembly").to_bits()
        == value.get_nanbox_f64().to_bits()
}

fn is_wasm_module_constructor(ctx: &Ctx, callee: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callee = scope.root_nanbox_f64(callee);
    let namespace = scope.root_nanbox_f64(bridge::get_member(
        root_get(ctx.intrinsics_idx),
        "WebAssembly",
    ));
    bridge::get_member(namespace.get_nanbox_f64(), "Module").to_bits()
        == callee.get_nanbox_f64().to_bits()
}

fn attach_realm_static_result(ctx: &Ctx, receiver: f64, method: &str, result: f64) -> f64 {
    if bridge::is_base_realm(root_get(ctx.intrinsics_idx)) {
        return result;
    }
    // The realm's constructors are read by name only for a result they can own.
    let is_promise = crate::promise::js_value_is_promise(result) != 0;
    let is_descriptor = method == "getOwnPropertyDescriptor" && !bridge::is_undefined(result);
    if !is_promise && !is_descriptor {
        return result;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let result = scope.root_nanbox_f64(result);
    let promise_ctor = bridge::get_member(root_get(ctx.intrinsics_idx), "Promise");
    if receiver.get_nanbox_f64().to_bits() == promise_ctor.to_bits() && is_promise {
        return bridge::attach_intrinsic_prototype(
            result.get_nanbox_f64(),
            root_get(ctx.intrinsics_idx),
            "Promise",
        );
    }
    let object_ctor = bridge::get_member(root_get(ctx.intrinsics_idx), "Object");
    if receiver.get_nanbox_f64().to_bits() == object_ctor.to_bits() && is_descriptor {
        return bridge::attach_intrinsic_prototype(
            result.get_nanbox_f64(),
            root_get(ctx.intrinsics_idx),
            "Object",
        );
    }
    result.get_nanbox_f64()
}

fn eval_call(ctx: &Ctx, c: &ast::CallExpr, env_idx: usize) -> f64 {
    let callee = match &c.callee {
        ast::Callee::Expr(e) => e,
        ast::Callee::Super(_) => return class::super_call(ctx, &c.args, env_idx),
        ast::Callee::Import(_) => throw_unsupported("dynamic import in interpreted code"),
    };
    if let ast::Expr::Ident(ident) = callee.as_ref()
        && ident.sym.as_ref() == "eval"
    {
        let resolved = eval_ident(ctx, "eval", env_idx);
        let resolved_idx = root_push(resolved);
        let intrinsic_eval = bridge::get_member(root_get(ctx.intrinsics_idx), "eval");
        if root_get(resolved_idx).to_bits() != intrinsic_eval.to_bits() {
            roots_truncate(resolved_idx);
        } else {
            let args = eval_args(ctx, &c.args, env_idx);
            let source = args.first().copied().unwrap_or_else(bridge::undefined);
            let Some(source) = bridge::read_string(source) else {
                roots_truncate(resolved_idx);
                return source;
            };
            if !ctx.strings_allowed {
                bridge::throw_eval_error(
                    "Code generation from strings disallowed for this context",
                );
            }
            if crate::text_rule::is_set()
                && !env::is_global(root_get(env_idx), "eval", root_get(ctx.global_idx))
            {
                crate::text_rule::enter().check_eval(&source);
            }
            let result = super::eval_direct_in(ctx, &source, env_idx);
            roots_truncate(resolved_idx);
            return result;
        }
    }
    match callee.as_ref() {
        // `obj.m(args)` / `obj[k](args)`: route through the runtime's method
        // dispatch so builtin prototypes work and `this` binds to the
        // receiver — for host closures AND interpreted closures alike.
        ast::Expr::Member(m) => {
            let obj = eval_expr(ctx, &m.obj, env_idx);
            let obj_idx = root_push(obj);
            match &m.prop {
                ast::MemberProp::Ident(i) => {
                    let name: &str = &i.sym;
                    if bridge::is_nullish(root_get(obj_idx)) {
                        bridge::throw_type_error(&format!(
                            "Cannot read properties of {} (reading '{name}')",
                            if bridge::is_undefined(root_get(obj_idx)) {
                                "undefined"
                            } else {
                                "null"
                            }
                        ));
                    }
                    let callee_idx = ((!ctx.strings_allowed
                        && (crate::object::js_value_is_heap_object(root_get(obj_idx))
                            || crate::object::class_value::class_ref_word(
                                root_get(obj_idx).to_bits(),
                            )
                            .is_some()))
                        || resolves_callee_first(root_get(obj_idx)))
                    .then(|| root_push(bridge::get_member(root_get(obj_idx), name)));
                    let codegen_blocked = !ctx.strings_allowed
                        && ((name == "constructor"
                            && crate::object::value_is_callable(root_get(obj_idx)))
                            || callee_idx
                                .is_some_and(|idx| is_string_codegen_callee(ctx, root_get(idx))));
                    let wasm_codegen_blocked = !ctx.wasm_allowed
                        && matches!(
                            name,
                            "compile" | "compileStreaming" | "instantiate" | "instantiateStreaming"
                        )
                        && is_wasm_namespace(ctx, root_get(obj_idx));
                    let args = eval_args(ctx, &c.args, env_idx);
                    if codegen_blocked {
                        bridge::throw_eval_error(
                            "Code generation from strings disallowed for this context",
                        );
                    }
                    if wasm_codegen_blocked
                        && !(name == "instantiate"
                            && args.first().is_some_and(|value| {
                                crate::object::is_registered_wasm_module(*value)
                            }))
                    {
                        let result = bridge::wasm_codegen_rejection(&format!("WebAssembly.{name}"));
                        roots_truncate(obj_idx);
                        return result;
                    }
                    let receiver = root_get(obj_idx);
                    let result = callee_idx.map_or_else(
                        || bridge::call_method(receiver, name, &args),
                        |idx| call_with_args(callee, root_get(idx), receiver, &args),
                    );
                    let result = attach_realm_static_result(ctx, receiver, name, result);
                    roots_truncate(obj_idx);
                    result
                }
                ast::MemberProp::Computed(comp) => {
                    let key = eval_expr(ctx, &comp.expr, env_idx);
                    let key_idx = root_push(key);
                    let callee_idx = ((!ctx.strings_allowed
                        && (crate::object::js_value_is_heap_object(root_get(obj_idx))
                            || crate::object::class_value::class_ref_word(
                                root_get(obj_idx).to_bits(),
                            )
                            .is_some()))
                        || resolves_callee_first(root_get(obj_idx)))
                    .then(|| root_push(bridge::get_index(root_get(obj_idx), root_get(key_idx))));
                    let codegen_blocked = !ctx.strings_allowed
                        && callee_idx
                            .is_some_and(|idx| is_string_codegen_callee(ctx, root_get(idx)));
                    let method = bridge::read_string(root_get(key_idx)).unwrap_or_default();
                    let wasm_codegen_blocked = !ctx.wasm_allowed
                        && matches!(
                            method.as_str(),
                            "compile" | "compileStreaming" | "instantiate" | "instantiateStreaming"
                        )
                        && is_wasm_namespace(ctx, root_get(obj_idx));
                    let args = eval_args(ctx, &c.args, env_idx);
                    if codegen_blocked {
                        bridge::throw_eval_error(
                            "Code generation from strings disallowed for this context",
                        );
                    }
                    if wasm_codegen_blocked
                        && !(method == "instantiate"
                            && args.first().is_some_and(|value| {
                                crate::object::is_registered_wasm_module(*value)
                            }))
                    {
                        let result =
                            bridge::wasm_codegen_rejection(&format!("WebAssembly.{method}"));
                        roots_truncate(obj_idx);
                        return result;
                    }
                    let receiver = root_get(obj_idx);
                    let result = callee_idx.map_or_else(
                        || bridge::call_method_value(receiver, root_get(key_idx), &args),
                        |idx| call_with_args(callee, root_get(idx), receiver, &args),
                    );
                    let result = attach_realm_static_result(ctx, receiver, &method, result);
                    roots_truncate(obj_idx);
                    result
                }
                ast::MemberProp::PrivateName(name) => {
                    let method = class::private_get(root_get(obj_idx), &name.name, env_idx);
                    let this = root_get(obj_idx);
                    let result = call_value(ctx, callee, method, this, &c.args, env_idx);
                    roots_truncate(obj_idx);
                    result
                }
            }
        }
        // Plain call: resolve the callee value, dispatch with this=undefined,
        // or the binding object when a `with` environment resolved it.
        other => {
            let (callee_value, this) = eval_call_callee(ctx, other, env_idx);
            call_value(ctx, other, callee_value, this, &c.args, env_idx)
        }
    }
}

/// Evaluate `args` and call the value `callee` that `expr` gave.
fn call_value(
    ctx: &Ctx,
    expr: &ast::Expr,
    callee: f64,
    this: f64,
    args: &[ast::ExprOrSpread],
    env_idx: usize,
) -> f64 {
    let callee_idx = root_push(callee);
    let this_idx = root_push(this);
    let codegen_blocked =
        !ctx.strings_allowed && is_string_codegen_callee(ctx, root_get(callee_idx));
    let by_name = calls_by_name(ctx, expr, env_idx);
    let args = eval_args(ctx, args, env_idx);
    if codegen_blocked {
        bridge::throw_eval_error("Code generation from strings disallowed for this context");
    }
    mark_by_name(by_name, root_get(callee_idx), &args);
    let result = call_with_args(expr, root_get(callee_idx), root_get(this_idx), &args);
    roots_truncate(callee_idx);
    result
}

/// The callee of a call and its `this`. Identifier callees get targeted fallbacks for
/// a few universal globals in case the compiled binary's `globalThis` bag
/// doesn't carry them as callable values.
fn eval_call_callee(ctx: &Ctx, e: &ast::Expr, env_idx: usize) -> (f64, f64) {
    if let ast::Expr::Ident(i) = e {
        let name: &str = &i.sym;
        if let Some(resolved) = env::lookup_with_this(root_get(env_idx), name) {
            return resolved;
        }
        let global =
            bridge::global_lookup(root_get(ctx.global_idx), root_get(ctx.intrinsics_idx), name);
        if !bridge::is_undefined(global) {
            return (global, bridge::undefined());
        }
        // The generated-code corpus leans on these; if the global bag lacks
        // them as first-class closures, give the interpreter native
        // equivalents rather than failing the whole validator.
        match name {
            "isNaN" | "isFinite" | "String" | "Number" | "Boolean" => {
                bridge::throw_reference_error(&format!(
                    "{name} is not available as a callable global in this binary \
                     (perry runtime interpreter, #6559)"
                ))
            }
            _ => bridge::throw_reference_error(&format!("{name} is not defined")),
        }
    } else if let ast::Expr::Paren(p) = e {
        // `(f)()` keeps the reference, so a `with` binding stays the receiver.
        eval_call_callee(ctx, &p.expr, env_idx)
    } else if let ast::Expr::Member(m) = e {
        let obj_idx = root_push(eval_expr(ctx, &m.obj, env_idx));
        let value = member_of(ctx, root_get(obj_idx), &m.prop, env_idx);
        let this = root_get(obj_idx);
        roots_truncate(obj_idx);
        (value, this)
    } else if let ast::Expr::OptChain(chain) = e {
        let nothing = || (bridge::undefined(), bridge::undefined());
        eval_chain(ctx, chain, env_idx).unwrap_or_else(nothing)
    } else if matches!(e, ast::Expr::SuperProp(_)) {
        let value = eval_expr(ctx, e, env_idx);
        (value, class::this_value(ctx, env_idx))
    } else {
        (eval_expr(ctx, e, env_idx), bridge::undefined())
    }
}

// ── new ────────────────────────────────────────────────────────────────────

fn eval_new(ctx: &Ctx, n: &ast::NewExpr, env_idx: usize) -> f64 {
    let args_ast: &[ast::ExprOrSpread] = n.args.as_deref().unwrap_or(&[]);

    // Builtin error constructors + RegExp get direct runtime paths — the
    // generated code throws `new TypeError(…)` / `new Error(…)` and builds
    // `new RegExp(p, f)`, and these must work even if the compiled binary
    // never referenced the constructors itself.
    if let ast::Expr::Ident(i) = n.callee.as_ref() {
        let name: &str = &i.sym;
        if !env::is_bound(root_get(env_idx), name) {
            let builtin = matches!(
                name,
                "Error" | "TypeError" | "RangeError" | "SyntaxError" | "ReferenceError" | "RegExp"
            ) && bridge::names_builtin(root_get(ctx.intrinsics_idx), name);
            let kind = match name {
                _ if !builtin => None,
                "Error" => Some(crate::error::ERROR_KIND_ERROR),
                "TypeError" => Some(crate::error::ERROR_KIND_TYPE_ERROR),
                "RangeError" => Some(crate::error::ERROR_KIND_RANGE_ERROR),
                "SyntaxError" => Some(crate::error::ERROR_KIND_SYNTAX_ERROR),
                "ReferenceError" => Some(crate::error::ERROR_KIND_REFERENCE_ERROR),
                _ => None,
            };
            if let Some(kind) = kind {
                let args = eval_args(ctx, args_ast, env_idx);
                let msg_value = args.first().copied().unwrap_or(bridge::undefined());
                let msg_idx = root_push(msg_value);
                let msg_str = if bridge::is_undefined(root_get(msg_idx)) {
                    String::new()
                } else {
                    bridge::to_rust_string(root_get(msg_idx))
                };
                let msg =
                    crate::string::js_string_from_bytes(msg_str.as_ptr(), msg_str.len() as u32);
                let err =
                    crate::error::js_error_new_kind_with_options(kind, msg, bridge::undefined());
                roots_truncate(msg_idx);
                let value = crate::value::js_nanbox_pointer(err as i64);
                return bridge::attach_intrinsic_prototype(
                    value,
                    root_get(ctx.intrinsics_idx),
                    name,
                );
            }
            if builtin && name == "RegExp" {
                let args = eval_args(ctx, args_ast, env_idx);
                let pattern = args
                    .first()
                    .map(|v| bridge::to_rust_string(*v))
                    .unwrap_or_default();
                let flags = args
                    .get(1)
                    .filter(|v| !bridge::is_undefined(**v))
                    .map(|v| bridge::to_rust_string(*v))
                    .unwrap_or_default();
                return bridge::make_regex(&pattern, &flags);
            }
        }
    }

    // General case: `new <host value>(…)` — find-my-way's `new NullObject()`
    // (the constructor arrives as a Function parameter) and any other host
    // class the generated code was handed.
    let callee = eval_expr(ctx, &n.callee, env_idx);
    let callee_idx = root_push(callee);
    let codegen_blocked =
        !ctx.strings_allowed && is_string_codegen_callee(ctx, root_get(callee_idx));
    let wasm_codegen_blocked =
        !ctx.wasm_allowed && is_wasm_module_constructor(ctx, root_get(callee_idx));
    let by_name = calls_by_name(ctx, &n.callee, env_idx);
    let args = eval_args(ctx, args_ast, env_idx);
    if codegen_blocked {
        bridge::throw_eval_error("Code generation from strings disallowed for this context");
    }
    if wasm_codegen_blocked {
        bridge::throw_wasm_codegen_error("WebAssembly.Module");
    }
    mark_by_name(by_name, root_get(callee_idx), &args);
    let result = bridge::construct(root_get(callee_idx), &args);
    if bridge::is_base_realm(root_get(ctx.intrinsics_idx)) {
        roots_truncate(callee_idx);
        return result;
    }
    let result_idx = root_push(result);
    let result = [
        "Object",
        "Array",
        "Error",
        "TypeError",
        "RangeError",
        "SyntaxError",
        "ReferenceError",
        "Promise",
    ]
    .into_iter()
    .find(|name| {
        bridge::get_member(root_get(ctx.intrinsics_idx), name).to_bits()
            == root_get(callee_idx).to_bits()
    })
    .map(|name| {
        bridge::attach_intrinsic_prototype(root_get(result_idx), root_get(ctx.intrinsics_idx), name)
    })
    .unwrap_or_else(|| root_get(result_idx));
    roots_truncate(callee_idx);
    result
}
