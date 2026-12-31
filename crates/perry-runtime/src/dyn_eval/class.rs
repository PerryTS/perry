//! Classes: fields, accessors, private members, `super` and construction.
//!
//! A class is its constructor closure plus an ordinary prototype object; an
//! instance is what the runtime's own construct path makes for that closure.
//! What the class body names privately lives in the class's own scope, under
//! names no identifier can spell (`env`): `#x` holds the WeakMap from an object
//! to its private `x` (`true` for a method or an accessor, whose functions are
//! beside it), and each computed field name waits there for the constructor.

use perry_parser::run_time_text::lexical_names;
use perry_parser::{Spanned, swc_ecma_ast as ast};

use super::bridge::{self, throw_unsupported};
use super::expr::{eval_args, eval_expr, eval_named, key_name, property_key};
use super::interp::{
    Captures, Ctx, FnKind, InterpFnParts, alloc_interp_closure, build_interp_fn, exec_body,
    fn_id_for_node, invoke, method_closure, name_closure, text_range,
};
use super::{InterpBody, InterpFn, env, root_get, root_push, roots_len, roots_truncate};

/// What a class constructor does for each instance besides running its body.
pub(crate) struct ClassParts {
    /// No constructor is written.
    default_constructor: bool,
    /// The private instance methods and accessors.
    private_methods: Vec<String>,
    fields: Vec<Field>,
}

struct Field {
    key: FieldKey,
    value: Option<Box<ast::Expr>>,
}

enum FieldKey {
    Private(String),
    Public(ast::PropName),
    /// The name of the class scope that holds the evaluated key.
    Computed(String),
}

/// The class scope's name for its error messages.
const CLASS_NAME: &str = "perry dyn class";

fn private_key(name: &str) -> String {
    format!("#{name}")
}

/// Bound when `#name` is a static method or accessor.
fn static_key(name: &str) -> String {
    format!("#{name} static")
}

fn computed_key(index: usize) -> String {
    format!("perry dyn key {index}")
}

fn field_key(key: &ast::PropName, index: usize) -> FieldKey {
    match key {
        ast::PropName::Computed(_) => FieldKey::Computed(computed_key(index)),
        key => FieldKey::Public(key.clone()),
    }
}

fn class_function(class: &ast::Class) -> InterpFn {
    let mut parts = ClassParts {
        default_constructor: true,
        private_methods: Vec::new(),
        fields: Vec::new(),
    };
    let mut params = Vec::new();
    let mut body = Vec::new();
    for (index, member) in class.body.iter().enumerate() {
        match member {
            ast::ClassMember::Constructor(constructor) => {
                parts.default_constructor = false;
                params = constructor
                    .params
                    .iter()
                    .map(|param| match param {
                        ast::ParamOrTsParamProp::Param(param) => param.pat.clone(),
                        ast::ParamOrTsParamProp::TsParamProp(_) => {
                            throw_unsupported("TypeScript parameter property")
                        }
                    })
                    .collect();
                body = constructor
                    .body
                    .as_ref()
                    .map(|body| body.stmts.clone())
                    .unwrap_or_default();
            }
            ast::ClassMember::PrivateMethod(method) if !method.is_static => {
                let name = method.key.name.to_string();
                if !parts.private_methods.contains(&name) {
                    parts.private_methods.push(name);
                }
            }
            ast::ClassMember::ClassProp(field) if !field.is_static => parts.fields.push(Field {
                key: field_key(&field.key, index),
                value: field.value.clone(),
            }),
            ast::ClassMember::PrivateProp(field) if !field.is_static => parts.fields.push(Field {
                key: FieldKey::Private(field.key.name.to_string()),
                value: field.value.clone(),
            }),
            _ => {}
        }
    }
    let kind = match class.super_class {
        Some(_) => FnKind::DerivedClass,
        None => FnKind::BaseClass,
    };
    build_interp_fn(InterpFnParts {
        params,
        body: InterpBody::Block(body),
        inherited_strict: true,
        kind,
        class: Some(parts),
        range: text_range(class, class),
    })
}

impl ClassParts {
    /// The initializers belong to the text of the constructor.
    pub(super) fn initializers(&self) -> impl Iterator<Item = &ast::Expr> {
        self.fields
            .iter()
            .filter_map(|field| field.value.as_deref())
    }
}

/// Evaluate a class. `ident` is the name its body sees, `name` the one it has.
pub(super) fn eval_class(
    ctx: &Ctx,
    class: &ast::Class,
    ident: Option<&str>,
    name: &str,
    env_idx: usize,
) -> f64 {
    if !class.decorators.is_empty() {
        throw_unsupported("class decorator");
    }
    let ctx = &Ctx {
        strict: true,
        ..*ctx
    };
    let base = roots_len();
    let scope_idx = root_push(env::env_new(root_get(env_idx)));
    if let Some(ident) = ident {
        env::define_uninitialized(root_get(scope_idx), ident);
        env::make_immutable(root_get(scope_idx));
    }
    for member in &class.body {
        let key = match member {
            ast::ClassMember::PrivateProp(field) => &field.key,
            ast::ClassMember::PrivateMethod(method) => &method.key,
            _ => continue,
        };
        let key = private_key(&key.name);
        if env::own(root_get(scope_idx), &key).is_none() {
            let map = crate::value::js_nanbox_pointer(crate::weakref::js_weakmap_new() as i64);
            env::define(root_get(scope_idx), &key, map);
        }
    }
    let label = bridge::make_string(if name.is_empty() { "anonymous" } else { name });
    env::define(root_get(scope_idx), CLASS_NAME, label);

    let parent_idx = class
        .super_class
        .as_ref()
        .map(|heritage| root_push(eval_heritage(ctx, heritage, scope_idx)));

    let fn_id = fn_id_for_node(ctx, class as *const ast::Class as usize, || {
        class_function(class)
    });
    let function = super::function_owner::pin_function(fn_id).expect("registered class");
    let ctor_env_idx = root_push(env::env_new(root_get(scope_idx)));
    let ctor_idx = root_push(alloc_interp_closure(
        fn_id,
        root_get(ctor_env_idx),
        None,
        ctx,
    ));
    name_closure(ctor_idx, name, function.length());

    let proto_idx = match parent_idx {
        Some(parent_idx) if root_get(parent_idx).to_bits() == crate::value::TAG_NULL => {
            root_push(crate::object::js_object_create(bridge::null()))
        }
        Some(parent_idx) => {
            // Static members inherit: `MyUint8Array.BYTES_PER_ELEMENT`.
            crate::object::js_object_set_prototype_of(root_get(ctor_idx), root_get(parent_idx));
            let parent_proto = bridge::get_member(root_get(parent_idx), "prototype");
            let bits = parent_proto.to_bits();
            if bits != crate::value::TAG_NULL
                && !crate::value::JSValue::from_bits(bits).is_pointer()
            {
                bridge::throw_type_error(&format!(
                    "Class extends value does not have valid prototype property {}",
                    crate::object::property_ops::value_display_string(parent_proto)
                ));
            }
            root_push(crate::object::js_object_create(parent_proto))
        }
        None => root_push(bridge::attach_intrinsic_prototype(
            bridge::object_new(),
            root_get(ctx.intrinsics_idx),
            "Object",
        )),
    };
    env::define(root_get(ctor_env_idx), env::HOME, root_get(proto_idx));
    // The own property the construct path links an instance's prototype to.
    let key = bridge::make_string("prototype");
    bridge::define_hidden(root_get(ctor_idx), key, root_get(proto_idx), false);
    let key = bridge::make_string("constructor");
    bridge::define_hidden(root_get(proto_idx), key, root_get(ctor_idx), true);

    for (index, member) in class.body.iter().enumerate() {
        match member {
            ast::ClassMember::Method(method) => {
                let home_idx = if method.is_static {
                    ctor_idx
                } else {
                    proto_idx
                };
                let key_idx = root_push(property_key(ctx, &method.key, scope_idx));
                let function = method.function.as_ref();
                let range = member_range(method.kind, method, &method.key);
                let value_idx =
                    root_push(method_closure(ctx, function, range, scope_idx, home_idx));
                define_method(home_idx, key_idx, value_idx, method.kind, false);
                roots_truncate(key_idx);
            }
            ast::ClassMember::PrivateMethod(method) => {
                let home_idx = if method.is_static {
                    ctor_idx
                } else {
                    proto_idx
                };
                let function = method.function.as_ref();
                let range = member_range(method.kind, method, &method.key);
                let value_idx =
                    root_push(method_closure(ctx, function, range, scope_idx, home_idx));
                let key = private_key(&method.key.name);
                let (prefix, half) = accessor_half(method.kind);
                name_method(value_idx, &format!("{prefix}{key}"));
                env::define(
                    root_get(scope_idx),
                    &format!("{key} {half}"),
                    root_get(value_idx),
                );
                roots_truncate(value_idx);
            }
            ast::ClassMember::ClassProp(field) => {
                if let FieldKey::Computed(name) = field_key(&field.key, index) {
                    let key = property_key(ctx, &field.key, scope_idx);
                    env::define(root_get(scope_idx), &name, key);
                }
            }
            ast::ClassMember::TsIndexSignature(_) => {
                throw_unsupported("TypeScript index signature")
            }
            ast::ClassMember::AutoAccessor(_) => throw_unsupported("auto-accessor class member"),
            ast::ClassMember::Constructor(_)
            | ast::ClassMember::PrivateProp(_)
            | ast::ClassMember::StaticBlock(_)
            | ast::ClassMember::Empty(_) => {}
        }
    }
    if let Some(ident) = ident {
        env::define(root_get(scope_idx), ident, root_get(ctor_idx));
    }
    init_static(ctx, class, scope_idx, ctor_idx);

    let result = root_get(ctor_idx);
    roots_truncate(base);
    result
}

/// The text `toString` shows. Of an accessor it starts at `static`, which
/// `InterpFn::text` leaves out.
fn member_range(
    kind: ast::MethodKind,
    member: &impl Spanned,
    key: &impl Spanned,
) -> std::ops::Range<usize> {
    match kind {
        ast::MethodKind::Method => text_range(key, member),
        _ => text_range(member, member),
    }
}

/// The word before an accessor's name, and the half of a pair it is.
fn accessor_half(kind: ast::MethodKind) -> (&'static str, &'static str) {
    match kind {
        ast::MethodKind::Method => ("", "method"),
        ast::MethodKind::Getter => ("get ", "get"),
        ast::MethodKind::Setter => ("set ", "set"),
    }
}

fn name_method(closure_idx: usize, name: &str) {
    let captures = Captures::of(root_get(closure_idx));
    let length = super::lookup_fn(captures.fn_id).map_or(0, |function| function.length());
    name_closure(closure_idx, name, length);
}

/// Define a method or half of an accessor pair on a class or an object literal.
pub(super) fn define_method(
    target_idx: usize,
    key_idx: usize,
    value_idx: usize,
    kind: ast::MethodKind,
    enumerable: bool,
) {
    let (prefix, half) = accessor_half(kind);
    name_method(
        value_idx,
        &format!("{prefix}{}", key_name(root_get(key_idx))),
    );
    let (target, key) = (root_get(target_idx), root_get(key_idx));
    let enumerable = bridge::boolean(enumerable);
    let yes = bridge::boolean(true);
    let field = if kind == ast::MethodKind::Method {
        "value"
    } else {
        half
    };
    let mut descriptor = vec![
        (field, root_get(value_idx)),
        ("enumerable", enumerable),
        ("configurable", yes),
    ];
    if kind == ast::MethodKind::Method {
        descriptor.push(("writable", yes));
    }
    bridge::define_own(target, key, &descriptor);
}

/// The parent constructor, or `null`.
fn eval_heritage(ctx: &Ctx, heritage: &ast::Expr, env_idx: usize) -> f64 {
    let parent = eval_expr(ctx, heritage, env_idx);
    if parent.to_bits() != crate::value::TAG_NULL
        && !crate::object::property_ops::is_constructor_function(parent)
    {
        bridge::throw_type_error(&format!(
            "Class extends value {} is not a constructor or null",
            crate::object::property_ops::value_display_string(parent)
        ));
    }
    parent
}

/// The scope field initializers and static blocks run in.
fn initializer_env(scope: f64, home_idx: usize) -> usize {
    let env_idx = root_push(env::env_new(scope));
    env::define(root_get(env_idx), env::HOME, root_get(home_idx));
    env::define(root_get(env_idx), env::NEW_TARGET, bridge::undefined());
    env_idx
}

fn init_static(ctx: &Ctx, class: &ast::Class, scope_idx: usize, ctor_idx: usize) {
    let base = roots_len();
    let env_idx = initializer_env(root_get(scope_idx), ctor_idx);
    let ctx = &Ctx {
        this_idx: ctor_idx,
        ret_idx: root_push(bridge::undefined()),
        variable_env_idx: env_idx,
        ..*ctx
    };
    for member in &class.body {
        if let ast::ClassMember::PrivateMethod(method) = member
            && method.is_static
        {
            let map = env::own(root_get(scope_idx), &private_key(&method.key.name));
            let map = map.expect("declared private name");
            crate::weakref::js_weakmap_set(map, root_get(ctor_idx), bridge::boolean(true));
            let key = static_key(&method.key.name);
            env::define(root_get(scope_idx), &key, bridge::boolean(true));
        }
    }
    for (index, member) in class.body.iter().enumerate() {
        match member {
            ast::ClassMember::ClassProp(field) if field.is_static => {
                let key = field_key(&field.key, index);
                init_field(ctx, &key, field.value.as_deref(), env_idx);
            }
            ast::ClassMember::PrivateProp(field) if field.is_static => {
                let key = FieldKey::Private(field.key.name.to_string());
                init_field(ctx, &key, field.value.as_deref(), env_idx);
            }
            ast::ClassMember::StaticBlock(block) => {
                let mut names = Vec::new();
                lexical_names(&block.body.stmts, &mut names);
                let block_env_idx = root_push(env::env_new_block(root_get(env_idx), &names));
                let ctx = &Ctx {
                    variable_env_idx: block_env_idx,
                    ..*ctx
                };
                exec_body(ctx, &block.body.stmts, block_env_idx);
                roots_truncate(block_env_idx);
            }
            _ => {}
        }
    }
    roots_truncate(base);
}

/// Define one field of `this`.
fn init_field(ctx: &Ctx, key: &FieldKey, value: Option<&ast::Expr>, env_idx: usize) {
    let base = roots_len();
    let hidden = |name: &str| env::hidden(root_get(env_idx), name).expect("declared class name");
    match key {
        FieldKey::Private(name) => {
            let key = private_key(name);
            let value = value.map_or_else(bridge::undefined, |value| {
                eval_named(ctx, value, &key, env_idx)
            });
            let (map, this) = (hidden(&key), root_get(ctx.this_idx));
            if bridge::truthy(crate::weakref::js_weakmap_has(map, this)) {
                bridge::throw_type_error(&format!(
                    "Cannot initialize {key} twice on the same object"
                ));
            }
            let value_idx = root_push(value);
            let (map, this) = (hidden(&key), root_get(ctx.this_idx));
            crate::weakref::js_weakmap_set(map, this, root_get(value_idx));
        }
        FieldKey::Public(_) | FieldKey::Computed(_) => {
            let key_idx = root_push(match key {
                FieldKey::Public(key) => property_key(ctx, key, env_idx),
                FieldKey::Computed(name) => hidden(name),
                FieldKey::Private(_) => unreachable!("handled above"),
            });
            let value = value.map_or_else(bridge::undefined, |value| {
                eval_named(ctx, value, &key_name(root_get(key_idx)), env_idx)
            });
            bridge::define_data(root_get(ctx.this_idx), root_get(key_idx), value);
        }
    }
    roots_truncate(base);
}

/// InitializeInstanceElements: the private methods and the fields that
/// `constructor` gives to `instance`.
pub(super) fn init_instance(constructor: f64, instance: f64) {
    let captures = Captures::of(constructor);
    let Some(function) = super::function_owner::pin_function(captures.fn_id) else {
        return;
    };
    let Some(parts) = &function.class else { return };
    if parts.private_methods.is_empty() && parts.fields.is_empty() {
        return;
    }
    let base = roots_len();
    let this_idx = root_push(instance);
    let scope_idx = root_push(captures.env);
    let global_idx = root_push(captures.global);
    let intrinsics_idx = root_push(captures.intrinsics);
    let ret_idx = root_push(bridge::undefined());
    let env_idx = root_push(env::env_new(root_get(scope_idx)));
    env::define(root_get(env_idx), env::NEW_TARGET, bridge::undefined());
    let ctx = Ctx {
        this_idx,
        ret_idx,
        global_idx,
        intrinsics_idx,
        variable_env_idx: env_idx,
        strict: true,
        strings_allowed: captures.strings_allowed,
        wasm_allowed: captures.wasm_allowed,
        owner_fn: captures.fn_id,
        may_eval: function.prologue.mentions.eval,
        makes_closures: function.prologue.mentions.closures,
    };
    for name in &parts.private_methods {
        let map = || env::hidden(root_get(env_idx), &private_key(name)).expect("private name");
        if bridge::truthy(crate::weakref::js_weakmap_has(map(), root_get(this_idx))) {
            bridge::throw_type_error("Cannot initialize private methods twice on the same object");
        }
        crate::weakref::js_weakmap_set(map(), root_get(this_idx), bridge::boolean(true));
    }
    for field in &parts.fields {
        init_field(&ctx, &field.key, field.value.as_deref(), env_idx);
    }
    roots_truncate(base);
}

// ── private members ────────────────────────────────────────────────────────

/// The root index of the class scope that declares `#name`.
fn private_scope(name: &str, env_idx: usize) -> usize {
    match env::hidden_scope(root_get(env_idx), &private_key(name)) {
        Some(scope) => root_push(scope),
        // Only the text of a direct `eval` gets here.
        None => bridge::throw_syntax_error(&format!(
            "Private field '#{name}' must be declared in an enclosing class"
        )),
    }
}

fn private_function(scope_idx: usize, name: &str, half: &str) -> Option<f64> {
    env::own(root_get(scope_idx), &format!("#{name} {half}"))
}

/// Does the object at `object_idx` have the private member of that scope?
fn has_private(scope_idx: usize, name: &str, object_idx: usize) -> bool {
    let map = env::own(root_get(scope_idx), &private_key(name)).expect("declared private name");
    let object = root_get(object_idx);
    crate::collection_iter::is_entry_object(object)
        && bridge::truthy(crate::weakref::js_weakmap_has(map, object))
}

/// Is `#name` a method or an accessor, not a field? Throws when the object does
/// not have it.
fn is_private_method(scope_idx: usize, name: &str, object_idx: usize, access: &str) -> bool {
    let method = ["method", "get", "set"]
        .into_iter()
        .any(|half| private_function(scope_idx, name, half).is_some());
    if !has_private(scope_idx, name, object_idx) {
        if !method {
            bridge::throw_type_error(&format!(
                "Cannot {access} an object whose class did not declare it"
            ));
        }
        let class = env::own(root_get(scope_idx), CLASS_NAME).map(bridge::to_rust_string);
        let is_static = env::own(root_get(scope_idx), &static_key(name)).is_some();
        bridge::throw_type_error(&format!(
            "Receiver must be {}class {}",
            if is_static { "" } else { "an instance of " },
            class.unwrap_or_default()
        ));
    }
    method
}

pub(super) fn private_get(object: f64, name: &str, env_idx: usize) -> f64 {
    let object_idx = root_push(object);
    let scope_idx = private_scope(name, env_idx);
    let access = format!("read private member #{name} from");
    let value = if is_private_method(scope_idx, name, object_idx, &access) {
        if let Some(method) = private_function(scope_idx, name, "method") {
            method
        } else if let Some(getter) = private_function(scope_idx, name, "get") {
            bridge::call_function(getter, root_get(object_idx), &[])
        } else {
            bridge::throw_type_error(&format!("'#{name}' was defined without a getter"))
        }
    } else {
        let map = env::own(root_get(scope_idx), &private_key(name)).expect("declared private name");
        crate::weakref::js_weakmap_get(map, root_get(object_idx))
    };
    roots_truncate(object_idx);
    value
}

pub(super) fn private_set(object: f64, name: &str, value: f64, env_idx: usize) {
    let object_idx = root_push(object);
    let value_idx = root_push(value);
    let scope_idx = private_scope(name, env_idx);
    let access = format!("write private member #{name} to");
    if is_private_method(scope_idx, name, object_idx, &access) {
        if let Some(setter) = private_function(scope_idx, name, "set") {
            bridge::call_function(setter, root_get(object_idx), &[root_get(value_idx)]);
        } else if private_function(scope_idx, name, "method").is_some() {
            bridge::throw_type_error(&format!("Private method '#{name}' is not writable"));
        } else {
            bridge::throw_type_error(&format!("'#{name}' was defined without a setter"));
        }
    } else {
        let map = env::own(root_get(scope_idx), &private_key(name)).expect("declared private name");
        crate::weakref::js_weakmap_set(map, root_get(object_idx), root_get(value_idx));
    }
    roots_truncate(object_idx);
}

/// `#name in object`.
pub(super) fn private_in(name: &str, object: f64, env_idx: usize) -> bool {
    if !crate::collection_iter::is_entry_object(object) {
        bridge::throw_type_error(&format!(
            "Cannot use 'in' operator to search for '#{name}' in {}",
            bridge::to_rust_string(object)
        ));
    }
    let object_idx = root_push(object);
    let scope_idx = private_scope(name, env_idx);
    let found = has_private(scope_idx, name, object_idx);
    roots_truncate(object_idx);
    found
}

// ── this and super ─────────────────────────────────────────────────────────

/// `this`. In a derived constructor and its arrows the frame has none, and the
/// scope says whether `super()` has returned.
#[inline]
pub(super) fn this_value(ctx: &Ctx, env_idx: usize) -> f64 {
    let this = root_get(ctx.this_idx);
    if this.to_bits() != crate::value::TAG_HOLE {
        return this;
    }
    derived_this(root_get(env_idx))
}

fn derived_this(env: f64) -> f64 {
    match env::hidden(env, env::DERIVED_THIS) {
        Some(this) if this.to_bits() != crate::value::TAG_HOLE => this,
        _ => bridge::throw_reference_error(
            "Must call super constructor in derived class before accessing 'this' or returning \
             from derived constructor",
        ),
    }
}

fn no_super() -> ! {
    bridge::throw_syntax_error("'super' keyword unexpected here")
}

pub(super) fn super_key(ctx: &Ctx, prop: &ast::SuperPropExpr, env_idx: usize) -> f64 {
    let _ = this_value(ctx, env_idx);
    match &prop.prop {
        ast::SuperProp::Ident(name) => bridge::make_string(&name.sym),
        ast::SuperProp::Computed(key) => eval_expr(ctx, &key.expr, env_idx),
    }
}

/// The prototype of the home object.
fn super_base(env_idx: usize, key_idx: usize, verb: &str) -> f64 {
    let home = env::hidden(root_get(env_idx), env::HOME).unwrap_or_else(|| no_super());
    let base = crate::object::js_object_get_prototype_of(home);
    if bridge::is_nullish(base) {
        bridge::throw_type_error(&format!("Cannot {verb} '{}')", key_name(root_get(key_idx))));
    }
    base
}

pub(super) fn super_get(ctx: &Ctx, key: f64, env_idx: usize) -> f64 {
    let key_idx = root_push(key);
    let base = super_base(env_idx, key_idx, "read properties of null (reading");
    let value = crate::proxy::js_reflect_get(base, root_get(key_idx), this_value(ctx, env_idx));
    roots_truncate(key_idx);
    value
}

pub(super) fn super_set(ctx: &Ctx, key: f64, value: f64, env_idx: usize) {
    let key_idx = root_push(key);
    let value_idx = root_push(value);
    let base = super_base(env_idx, key_idx, "set properties of null (setting");
    let this = this_value(ctx, env_idx);
    bridge::set_super(base, root_get(key_idx), root_get(value_idx), this);
    roots_truncate(key_idx);
}

/// `super(args…)`.
pub(super) fn super_call(ctx: &Ctx, args: &[ast::ExprOrSpread], env_idx: usize) -> f64 {
    let base = roots_len();
    let constructor = env::hidden(root_get(env_idx), env::DERIVED_CONSTRUCTOR);
    let constructor_idx = root_push(constructor.unwrap_or_else(|| no_super()));
    let parent_idx = root_push(crate::object::js_object_get_prototype_of(root_get(
        constructor_idx,
    )));
    let args = eval_args(ctx, args, env_idx);
    let new_target =
        env::hidden(root_get(env_idx), env::NEW_TARGET).unwrap_or_else(bridge::undefined);
    let this_idx = root_push(construct_parent(
        root_get(constructor_idx),
        root_get(parent_idx),
        &args,
        new_target,
    ));
    let scope = env::hidden_scope(root_get(env_idx), env::DERIVED_THIS);
    let scope = scope.unwrap_or_else(|| no_super());
    let bound = env::own(scope, env::DERIVED_THIS).map(f64::to_bits);
    if bound != Some(crate::value::TAG_HOLE) {
        bridge::throw_reference_error("Super constructor may only be called once");
    }
    env::define(scope, env::DERIVED_THIS, root_get(this_idx));
    init_instance(root_get(constructor_idx), root_get(this_idx));
    let this = root_get(this_idx);
    roots_truncate(base);
    this
}

fn construct_parent(constructor: f64, parent: f64, args: &[f64], new_target: f64) -> f64 {
    if !crate::object::property_ops::is_constructor_function(parent) {
        let parent = if crate::object::global_this::is_function_prototype_object_value(parent) {
            "null".to_string()
        } else {
            crate::object::property_ops::value_display_string(parent)
        };
        let name = bridge::to_rust_string(bridge::get_member(constructor, "name"));
        bridge::throw_type_error(&format!(
            "Super constructor {parent} of {} is not a constructor",
            if name.is_empty() {
                "anonymous class"
            } else {
                &name
            }
        ));
    }
    bridge::construct_for(parent, args, new_target)
}

// ── construction ───────────────────────────────────────────────────────────

/// `[[Construct]]` of a derived class: it has no receiver of its own, so the
/// runtime's construct paths call this before allocating one (which would read
/// `newTarget.prototype` a second time). `None` for every other callee.
pub(crate) fn construct_derived(constructor: f64, args: &[f64], new_target: f64) -> Option<f64> {
    super::interp::is_derived_constructor(constructor)
        .then(|| super::interp_entry(|| run_derived(constructor, args, new_target)))
}

pub(super) fn run_derived(constructor: f64, args: &[f64], new_target: f64) -> f64 {
    let captures = Captures::of(constructor);
    let default = super::lookup_fn(captures.fn_id).and_then(|function| {
        function
            .class
            .as_ref()
            .map(|class| class.default_constructor)
    });
    if default != Some(true) {
        let no_this = f64::from_bits(crate::value::TAG_HOLE);
        return invoke(constructor, no_this, Some(new_target), args);
    }
    let base = roots_len();
    let constructor_idx = root_push(constructor);
    let new_target_idx = root_push(new_target);
    let arg_idxs: Vec<usize> = args.iter().copied().map(root_push).collect();
    let parent = crate::object::js_object_get_prototype_of(root_get(constructor_idx));
    let args: crate::gc::HeldValues = arg_idxs.into_iter().map(root_get).collect();
    let this = construct_parent(
        root_get(constructor_idx),
        parent,
        &args,
        root_get(new_target_idx),
    );
    let this_idx = root_push(this);
    init_instance(root_get(constructor_idx), root_get(this_idx));
    let this = root_get(this_idx);
    roots_truncate(base);
    this
}

/// What `new` gives after the body of a derived constructor returned `result`.
pub(super) fn derived_result(result: f64, env: f64) -> f64 {
    if crate::collection_iter::is_entry_object(result) {
        return result;
    }
    if !bridge::is_undefined(result) {
        bridge::throw_type_error("Derived constructors may only return object or undefined");
    }
    derived_this(env)
}

pub(super) fn throw_called_without_new(constructor: f64) -> ! {
    let name = bridge::to_rust_string(bridge::get_member(constructor, "name"));
    let class = if name.is_empty() {
        "Class constructors".to_string()
    } else {
        format!("Class constructor {name}")
    };
    bridge::throw_type_error(&format!("{class} cannot be invoked without 'new'"))
}
