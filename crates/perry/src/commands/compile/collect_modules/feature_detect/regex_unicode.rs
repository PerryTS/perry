//! Retain Unicode property membership wherever a pattern that may need it
//! can reach the RegExp compiler. `docs/src/internals/regex-unicode-selection.md`
//! carries the proof.
use std::collections::HashSet;

use perry_hir::types::LocalId;
use perry_hir::walker::walk_expr_children;
use perry_hir::{Expr, Module, Stmt};

struct Cx<'a> {
    module: &'a Module,
    /// Locals whose every definition is a fresh non-RegExp value.
    closed_locals: HashSet<LocalId>,
    /// Locals with a definition holding a run-time-key read, directly or
    /// through another such local.
    key_read_locals: HashSet<LocalId>,
    /// Locals with a definition holding a run-time-key `prototype` read,
    /// directly or through another such local.
    prototype_read_locals: HashSet<LocalId>,
}

fn pattern_needs_properties(pattern: &str, flags: &str) -> bool {
    flags.contains(['u', 'v'])
        || !pattern.is_ascii()
        || pattern.contains("(?<")
        || pattern.contains(r"\u")
        || pattern.contains(r"\p")
        || pattern.contains(r"\P")
}

/// Members whose value compiles a caller's pattern or flags, the
/// namespaces whose aliases bypass the dedicated reflective lowerings, and
/// the accessors that reach a prototype (`__proto__` and its legacy
/// lookup/define forms).
fn producer_key(key: &str) -> bool {
    matches!(
        key,
        "RegExp"
            | "constructor"
            | "compile"
            | "URLPattern"
            | "Function"
            | "Object"
            | "Reflect"
            | "search"
            | "match"
            | "matchAll"
            | "__proto__"
            | "__lookupGetter__"
            | "__lookupSetter__"
            | "__defineGetter__"
            | "__defineSetter__"
    )
}

/// A `super` member that compiles a pattern or copies one with new flags.
fn super_producer_key(key: &str) -> bool {
    producer_key(key) || matches!(key, "split" | "replace")
}

/// RegExp.prototype's protocol methods take source and flags from their
/// receiver, so their value turns any object into a pattern producer.
fn protocol_symbol(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::WellKnownSymbol("split" | "matchAll" | "match" | "replace" | "search")
    )
}

/// A member key that may name a producer at run time.
fn open_key(key: &Expr) -> bool {
    match key {
        Expr::String(key) => producer_key(key),
        Expr::Number(_) | Expr::Integer(_) => false,
        // Array destructuring reads elements by an integer counter.
        Expr::NativeMethodCall { module, method, .. }
            if module == "__perry_runtime" && method == "arrayRecordIndex" =>
        {
            false
        }
        Expr::WellKnownSymbol(_) => protocol_symbol(key),
        _ => true,
    }
}

fn coercion_needs_properties(module: &Module, pattern: &Expr) -> bool {
    let conversion_key = |key: &str| matches!(key, "toString" | "valueOf" | "__proto__");
    match pattern {
        Expr::String(pattern) => pattern_needs_properties(pattern, ""),
        // A RegExp argument is used as is, never recompiled from a string.
        Expr::RegExp { pattern, flags } => pattern_needs_properties(pattern, flags),
        Expr::Number(_) | Expr::Integer(_) | Expr::Bool(_) | Expr::Null | Expr::Undefined => false,
        // A fresh ordinary object's default conversion is "[object Object]".
        // Field values do not participate. Spreads and computed keys cannot
        // use this proof.
        Expr::Object(fields) => fields.iter().any(|(key, _)| conversion_key(key)),
        Expr::New { class_name, .. } => !module.classes.iter().any(|class| {
            class.name == *class_name
                && class.is_literal_shape()
                && class.computed_members.is_empty()
                && class
                    .fields
                    .iter()
                    .all(|field| !conversion_key(&field.name))
        }),
        _ => true,
    }
}

fn declared_class<'a>(module: &'a Module, name: &str) -> Option<&'a perry_hir::Class> {
    module.classes.iter().find(|class| class.name == name)
}

/// Whether `new` of a declared class yields its own instance: its whole
/// parent chain is declared classes, ending at a root, and no constructor on
/// it returns a value, which could be a RegExp. A dynamic, native or
/// shadowed parent can construct anything.
fn constructs_own_instance<'a>(module: &'a Module, mut name: &'a str) -> bool {
    // A chain longer than the class list is a cycle, which never constructs.
    for _ in 0..=module.classes.len() {
        let Some(class) = declared_class(module, name) else {
            return false;
        };
        let mut returns = false;
        if let Some(ctor) = &class.constructor {
            perry_hir::tdz_check::for_each_stmt_shallow(&ctor.body, &mut |stmt| {
                returns |= matches!(stmt, Stmt::Return(Some(_), _));
            });
        }
        if returns
            || class.extends_expr.is_some()
            || class.native_extends.is_some()
            || class.heritage_lexically_shadowed
        {
            return false;
        }
        match class.extends_name.as_deref() {
            Some(parent) => name = parent,
            None => return class.extends.is_none(),
        }
    }
    false
}

/// A value that can be neither a RegExp nor inherit from one. An instance of
/// a declared class is one: a class with a RegExp ancestor is selected where
/// it is declared.
fn fresh_non_regex(module: &Module, expr: &Expr) -> bool {
    match expr {
        Expr::Number(_)
        | Expr::Integer(_)
        | Expr::BigInt(_)
        | Expr::String(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined
        | Expr::Binary { .. }
        | Expr::Unary { .. }
        | Expr::Compare { .. }
        | Expr::Closure { .. }
        | Expr::FuncRef(_)
        | Expr::Object(_)
        | Expr::ObjectSpread { .. }
        | Expr::Array(..) => true,
        Expr::New { class_name, .. } => constructs_own_instance(module, class_name),
        _ => false,
    }
}

/// The global binding of an error constructor (`const E = TypeError`): calling
/// it makes an Error and compiles nothing.
fn error_constructor(expr: &Expr) -> bool {
    matches!(expr, Expr::PropertyGet { object, property, .. }
        if matches!(object.as_ref(), Expr::GlobalGet(_))
            && perry_hir::is_error_builtin_name(property))
}

/// A Proxy whose `get` cannot answer with a RegExp's members: a fresh
/// target and a literal handler without `get` or `getPrototypeOf` traps.
fn closed_proxy(module: &Module, target: &Expr, handler: &Expr) -> bool {
    let trap = |key: &str| matches!(key, "get" | "getPrototypeOf" | "getOwnPropertyDescriptor");
    fresh_non_regex(module, target)
        && match handler {
            Expr::Object(fields) => !fields.iter().any(|(key, _)| trap(key)),
            Expr::New { class_name, .. } => {
                declared_class(module, class_name).is_some_and(|class| {
                    class.is_literal_shape() && !class.fields.iter().any(|field| trap(&field.name))
                })
            }
            _ => false,
        }
}

/// An `Object.assign` source that cannot carry an own `__proto__` data
/// property, whose copy would set the target's prototype.
fn assign_source_closed(module: &Module, source: &Expr) -> bool {
    match source {
        Expr::Object(fields) => !fields.iter().any(|(key, _)| key == "__proto__"),
        Expr::New { class_name, .. } => declared_class(module, class_name).is_some_and(|class| {
            class.is_literal_shape() && !class.fields.iter().any(|field| field.name == "__proto__")
        }),
        _ => matches!(
            source,
            Expr::Number(_)
                | Expr::Integer(_)
                | Expr::String(_)
                | Expr::Bool(_)
                | Expr::Null
                | Expr::Undefined
        ),
    }
}

/// A member write that may install a prototype: `__proto__` or `prototype`
/// by literal or run-time key, unless the value cannot be a RegExp.
fn prototype_write(module: &Module, key: &Expr, value: &Expr) -> bool {
    let key_open = match key {
        Expr::String(key) => matches!(key.as_str(), "__proto__" | "prototype"),
        Expr::Number(_) | Expr::Integer(_) | Expr::WellKnownSymbol(_) => false,
        _ => true,
    };
    key_open && !fresh_non_regex(module, value)
}

/// A well-known symbol as a definition key, bare or converted by
/// ToPropertyKey.
fn symbol_key(key: &Expr) -> bool {
    match key {
        Expr::WellKnownSymbol(_) => true,
        Expr::Call { callee, args, .. } => {
            matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. }
                if matches!(name.as_str(), "js_to_property_key" | "js_object_literal_to_property_key"))
                && matches!(args.as_slice(), [Expr::WellKnownSymbol(_)])
        }
        _ => false,
    }
}

/// The binding an object-literal IIFE gives a computed key before defining
/// it: a definition, not a read of the symbol's protocol method.
fn literal_key_binding(stmt: &perry_hir::Stmt) -> bool {
    matches!(stmt, perry_hir::Stmt::Let { name, init: Some(Expr::WellKnownSymbol(_)), .. }
        if name.starts_with("__perry_obj_iife_key_"))
}

/// A callee that cannot be a producer read through a run-time key: a
/// function, a method dispatched by name (checked by its name), or a local
/// whose every definition is fresh.
fn closed_callable(cx: &Cx, callee: &Expr) -> bool {
    match callee {
        Expr::FuncRef(_)
        | Expr::ExternFuncRef { .. }
        | Expr::Closure { .. }
        | Expr::PropertyGet { .. } => true,
        Expr::IndexGet { index, .. } => !open_key(index),
        Expr::LocalGet(id) => cx.closed_locals.contains(id),
        // `(0, ns.f)(x)`, a transpiled call of an import.
        Expr::Sequence(items) => items.last().is_some_and(|f| closed_callable(cx, f)),
        // A fresh object may define its own `bind`.
        Expr::Call { callee, .. } => {
            matches!(callee.as_ref(), Expr::PropertyGet { object, property, .. }
            if property == "bind"
                && matches!(object.as_ref(), Expr::FuncRef(_) | Expr::ExternFuncRef { .. } | Expr::Closure { .. }))
        }
        _ => false,
    }
}

/// A read through a key that may name a producer.
fn runtime_key_read(expr: &Expr) -> bool {
    matches!(expr, Expr::IndexGet { index, .. } | Expr::ReflectGet { key: index, .. } if open_key(index))
}

/// A `prototype` member read through a key that may name a producer.
fn prototype_key_read(expr: &Expr) -> bool {
    let prototype = |object: &Expr| match object {
        Expr::PropertyGet { property, .. } => property == "prototype",
        Expr::IndexGet { index, .. } => {
            matches!(index.as_ref(), Expr::String(k) if k == "prototype")
        }
        _ => false,
    };
    matches!(expr, Expr::IndexGet { object, index, .. } | Expr::ReflectGet { target: object, key: index, .. }
        if open_key(index) && prototype(object))
}

/// The value an assignment chain (`f = g = value`) evaluates to.
fn assigned_value(mut expr: &Expr) -> &Expr {
    while let Expr::LocalSet(_, value) = expr {
        expr = value;
    }
    expr
}

/// A run-time-key `prototype` read, or a local that may hold one.
fn prototype_read(cx: &Cx, expr: &Expr) -> bool {
    let expr = assigned_value(expr);
    prototype_key_read(expr)
        || matches!(expr, Expr::LocalGet(id) if cx.prototype_read_locals.contains(id))
}

/// A run-time-key read, or a local that may hold one.
fn derived_read(cx: &Cx, expr: &Expr) -> bool {
    runtime_key_read(expr) || matches!(expr, Expr::LocalGet(id) if cx.key_read_locals.contains(id))
}

/// A getter returning a run-time-key read hands it to whatever reads the
/// property, `call` and `apply` included.
fn getter_returns_runtime_read(cx: &Cx, body: &[Stmt]) -> bool {
    let mut found = false;
    perry_hir::tdz_check::for_each_stmt_shallow(body, &mut |stmt| {
        found |= matches!(stmt, Stmt::Return(Some(e), _) if derived_read(cx, e));
    });
    found
}

struct LocalFacts {
    closed: HashSet<LocalId>,
    key_reads: HashSet<LocalId>,
    prototype_reads: HashSet<LocalId>,
    /// Some function returns a run-time-key `prototype` read directly.
    returns_prototype_read: bool,
    /// Locals some function returns.
    returned: HashSet<LocalId>,
}

/// A definition worth following: a copy of a local, or a run-time-key read
/// (`None`) flagged when it reads a `prototype`.
type Defs = Vec<(LocalId, Option<LocalId>, bool)>;

fn local_facts(module: &Module) -> LocalFacts {
    use perry_hir::tdz_check::{for_each_expr_stmt_deep, for_each_stmt_deep};
    fn followed(id: LocalId, value: &Expr, defs: &mut Defs) {
        let value = assigned_value(value);
        match value {
            Expr::LocalGet(source) => defs.push((id, Some(*source), false)),
            _ if runtime_key_read(value) => defs.push((id, None, prototype_key_read(value))),
            _ => {}
        }
    }
    fn writes(expr: &Expr, open: &mut HashSet<LocalId>, defs: &mut Defs) {
        match expr {
            Expr::LocalSet(id, value) => {
                open.insert(*id);
                followed(*id, value, defs);
            }
            Expr::Update { id, .. } => {
                open.insert(*id);
            }
            Expr::Closure { body, .. } => {
                super::stmts_any_expr(body, &mut |e| {
                    writes(e, open, defs);
                    false
                });
            }
            _ => {}
        }
        walk_expr_children(expr, &mut |child| writes(child, open, defs));
    }
    let (mut fresh, mut open, mut defs) = (HashSet::new(), HashSet::new(), Defs::new());
    let (mut returns_prototype_read, mut returned) = (false, HashSet::new());
    let mut visit = |stmt: &Stmt| {
        if let Stmt::Return(Some(e), _) = stmt {
            match assigned_value(e) {
                Expr::LocalGet(id) => {
                    returned.insert(*id);
                }
                e => returns_prototype_read |= prototype_key_read(e),
            }
        }
        if let Stmt::Let { id, init, .. } = stmt {
            if let Some(init) = init {
                followed(*id, init, &mut defs);
            }
            let closed = init.as_ref().is_none_or(|init| {
                fresh_non_regex(module, init)
                    || error_constructor(init)
                    || matches!(init, Expr::ProxyNew { target, handler }
                        if closed_proxy(module, target, handler))
            });
            if closed { &mut fresh } else { &mut open }.insert(*id);
        }
    };
    let bodies = std::iter::once(&module.init)
        .chain(module.functions.iter().map(|f| &f.body))
        .chain(module.classes.iter().flat_map(|class| {
            class
                .constructor
                .iter()
                .chain(&class.methods)
                .chain(&class.static_methods)
                .chain(class.getters.iter().map(|(_, f)| f))
                .chain(class.setters.iter().map(|(_, f)| f))
                .chain(class.computed_members.iter().map(|m| &m.function))
                .map(|f| &f.body)
        }));
    for body in bodies {
        for_each_stmt_deep(body, &mut visit);
    }
    super::module_any_expr(module, &mut |e| {
        for_each_expr_stmt_deep(e, &mut visit);
        false
    });
    super::module_any_expr(module, &mut |e| {
        writes(e, &mut open, &mut defs);
        false
    });
    let mut copies: std::collections::HashMap<LocalId, Vec<LocalId>> = Default::default();
    for (id, source, _) in &defs {
        if let Some(source) = source {
            copies.entry(*source).or_default().push(*id);
        }
    }
    let reach = |seed: &dyn Fn(bool) -> bool| {
        let mut work: Vec<LocalId> = defs
            .iter()
            .filter(|(_, source, proto)| source.is_none() && seed(*proto))
            .map(|(id, ..)| *id)
            .collect();
        let mut reached = HashSet::new();
        while let Some(id) = work.pop() {
            if reached.insert(id) {
                work.extend(copies.get(&id).into_iter().flatten().copied());
            }
        }
        reached
    };
    LocalFacts {
        closed: &fresh - &open,
        key_reads: reach(&|_| true),
        prototype_reads: reach(&|proto| proto),
        returns_prototype_read,
        returned,
    }
}

fn expression(cx: &Cx, expr: &Expr) -> bool {
    let module = cx.module;
    // A run-time-key `prototype` read can only be a String.prototype
    // producer once its value leaves a member read or a followed binding:
    // a built-in handed it as a callback (`map(f, thisArg)`) calls it with a
    // receiver and no call site names it (#16420).
    if !matches!(
        expr,
        Expr::PropertyGet { .. }
            | Expr::IndexGet { .. }
            | Expr::ReflectGet { .. }
            | Expr::LocalSet(..)
    ) {
        let mut found = false;
        walk_expr_children(expr, &mut |child| found |= prototype_read(cx, child));
        if found {
            return true;
        }
    }
    match expr {
        Expr::RegExp { pattern, flags } => return pattern_needs_properties(pattern, flags),
        // The walker does not enter function bodies.
        Expr::Closure { body, .. }
            if body.iter().any(|stmt| {
                !literal_key_binding(stmt)
                    && super::stmts_any_expr(std::slice::from_ref(stmt), &mut |e| expression(cx, e))
            }) =>
        {
            return true
        }
        // A run-time-key read stored in a container can be called by name.
        Expr::Call { callee, args, .. }
            if matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. } if name == "js_object_define_accessor")
                && args.iter().any(|a| matches!(a, Expr::Closure { body, .. } if getter_returns_runtime_read(cx, body))) =>
        {
            return true
        }
        Expr::Object(fields) if fields.iter().any(|(_, v)| derived_read(cx, v)) => return true,
        Expr::Array(items, _) if items.iter().any(|v| derived_read(cx, v)) => return true,
        Expr::New {
            class_name, args, ..
        } if args.iter().any(|v| derived_read(cx, v))
            && declared_class(module, class_name).is_some_and(|c| c.is_literal_shape()) =>
        {
            return true
        }
        Expr::PropertySet { value, .. }
        | Expr::IndexSet { value, .. }
        | Expr::PutValueSet { value, .. }
            if derived_read(cx, value) =>
        {
            return true
        }
        // A protocol symbol used as a value can read the method from a
        // RegExp through any binding. Definition keys are exempt.
        Expr::WellKnownSymbol(_) if protocol_symbol(expr) => return true,
        // A computed class member key defines that member; a computed field
        // keeps its converted key in a hidden static slot.
        Expr::StaticFieldSet {
            field_name, value, ..
        } if field_name.starts_with("__perry_computed_field_key_") && symbol_key(value) => {
            return false
        }
        Expr::RegisterClassComputedMethod { key_expr, .. }
        | Expr::RegisterClassComputedAccessor { key_expr, .. } => {
            return !symbol_key(key_expr) && expression(cx, key_expr);
        }
        Expr::ObjectSpread { parts } => {
            return parts.iter().any(|part| match part {
                perry_hir::ObjectPart::Spread(value) | perry_hir::ObjectPart::Define(_, value) => {
                    expression(cx, value)
                }
                perry_hir::ObjectPart::Computed { key, value } => {
                    (!symbol_key(key) && expression(cx, key)) || expression(cx, value)
                }
            });
        }
        // A symbol key of a write defines a member; only its value is read.
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } if matches!(key.as_ref(), Expr::WellKnownSymbol(_)) => {
            return expression(cx, target) || expression(cx, value) || expression(cx, receiver);
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } if matches!(index.as_ref(), Expr::WellKnownSymbol(_)) => {
            return expression(cx, object) || expression(cx, value);
        }
        Expr::StringMatch { string, regex } | Expr::StringMatchAll { string, regex } => {
            return coercion_needs_properties(module, regex)
                || expression(cx, string)
                || expression(cx, regex);
        }
        // A glob's POSIX classes (`[[:alpha:]]`) compile to Unicode property classes.
        Expr::PathMatchesGlob(..)
        | Expr::PathWin32 {
            method: perry_hir::PathWin32Method::MatchesGlob,
            ..
        } => return true,
        // A literal key naming a producer or a protocol method.
        Expr::IndexGet { index, .. }
        | Expr::ReflectGet { key: index, .. }
        | Expr::ReflectGetOwnPropertyDescriptor { key: index, .. }
        | Expr::ObjectGetOwnPropertyDescriptor(_, index)
            if matches!(index.as_ref(), Expr::String(_) | Expr::WellKnownSymbol(_))
                && open_key(index) =>
        {
            return true
        }
        // A call through a key that may name a producer.
        Expr::Call { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::CallSpread { callee, .. }
        | Expr::NewDynamic { callee, .. }
        | Expr::NewDynamicSpread { callee, .. }
            if matches!(callee.as_ref(), Expr::IndexGet { index, .. }
                | Expr::ReflectGet { key: index, .. } if open_key(index)) =>
        {
            return true
        }
        // A callable from a binding, parameter or call result may be a
        // producer read through a run-time key elsewhere.
        Expr::Call { callee, .. }
        | Expr::CallSpread { callee, .. }
        | Expr::NewDynamic { callee, .. }
        | Expr::NewDynamicSpread { callee, .. }
            if !closed_callable(cx, callee)
                || matches!(callee.as_ref(), Expr::PropertyGet { object, property, .. }
                    if matches!(property.as_str(), "call" | "apply" | "bind")
                        && !closed_callable(cx, object)) =>
        {
            return true
        }
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                if matches!(property.as_str(), "search" | "match" | "matchAll") {
                    return args
                        .first()
                        .is_some_and(|pattern| coercion_needs_properties(module, pattern))
                        || expression(cx, object)
                        || args.iter().any(|e| expression(cx, e));
                }
            }
        }
        Expr::PropertyGet { property, .. } if producer_key(property) => return true,
        // A RegExp's flags, source and constructor are read by protocol
        // methods through ordinary property access: an object that inherits
        // from a RegExp, or redefines those members, supplies both.
        Expr::PropertySet { property: key, .. } if key == "__proto__" => return true,
        Expr::PropertySet {
            property, value, ..
        } if property == "prototype" && !fresh_non_regex(module, value) => return true,
        Expr::SetFunctionPrototype { proto, .. } if !fresh_non_regex(module, proto) => return true,
        Expr::PutValueSet { key, value, .. }
        | Expr::IndexSet {
            index: key, value, ..
        } if prototype_write(module, key, value) => return true,
        Expr::ObjectAssign { sources, .. }
            if !sources
                .iter()
                .all(|source| assign_source_closed(module, source)) =>
        {
            return true
        }
        Expr::SuperMethodCall { method: key, .. }
        | Expr::SuperMethodCallSpread { method: key, .. }
        | Expr::SuperPropertyGet { property: key }
            if super_producer_key(key) =>
        {
            return true
        }
        Expr::ObjectSuperPropertyGet { key, .. } | Expr::ObjectSuperMethodCall { key, .. } if !matches!(key.as_ref(), Expr::String(key) if !super_producer_key(key)) => {
            return true
        }
        Expr::ExternFuncRef { name, .. } if name == "js_object_literal_set_prototype" => {
            return true
        }
        Expr::ProxyNew { target, handler } if !closed_proxy(module, target, handler) => {
            return true
        }
        // The mark of a transpiled CommonJS module: no protocol method reads it.
        Expr::ObjectDefineProperty(_, key, _)
            if matches!(key.as_ref(), Expr::String(key) if key == "__esModule") => {}
        Expr::ObjectGetPrototypeOf(_)
        | Expr::ReflectGetPrototypeOf(_)
        | Expr::ObjectSetPrototypeOf(_, _)
        | Expr::ReflectSetPrototypeOf { .. }
        | Expr::ObjectDefineProperty(_, _, _)
        | Expr::ObjectDefineProperties(_, _)
        | Expr::ReflectDefineProperty { .. }
        | Expr::ReflectSet { .. }
        | Expr::ObjectCreate(_, _)
        | Expr::ReflectApply { .. }
        | Expr::ReflectConstruct { .. }
        | Expr::RegExpDynamic { .. } => return true,
        _ => {}
    }
    let mut found = false;
    walk_expr_children(expr, &mut |child| found |= expression(cx, child));
    found
}

pub(super) fn needed(module: &Module) -> bool {
    // A RegExp subclass constructs from its arguments without a
    // RegExpDynamic site. Any other parent is a user class (checked where it
    // is declared) or a builtin that never compiles a pattern.
    let regexp = |name: &str| name == "RegExp" || name.ends_with(".RegExp");
    module.classes.iter().any(|class| {
        class.extends_name.as_deref().is_some_and(regexp)
            || class
                .native_extends
                .as_ref()
                .is_some_and(|(_, name)| regexp(name))
    }) || super::global_object::may_escape(module)
        || {
            let facts = local_facts(module);
            let cx = Cx {
                module,
                closed_locals: facts.closed,
                key_read_locals: facts.key_reads,
                prototype_read_locals: facts.prototype_reads,
            };
            // A returned `prototype` read reaches whatever the caller does
            // with it, callback positions included.
            if facts.returns_prototype_read
                || !facts.returned.is_disjoint(&cx.prototype_read_locals)
            {
                return true;
            }
            // A class's computed member or field key defines that member.
            let member_keys: HashSet<*const Expr> = module
                .classes
                .iter()
                .flat_map(|class| {
                    class.computed_members.iter().map(|m| &m.key_expr).chain(
                        class
                            .fields
                            .iter()
                            .chain(&class.static_fields)
                            .filter_map(|f| f.key_expr.as_ref()),
                    )
                })
                .map(|k| k as *const Expr)
                .collect();
            let field_inits: HashSet<*const Expr> = module
                .classes
                .iter()
                .flat_map(|class| class.fields.iter().chain(&class.static_fields))
                .filter_map(|f| f.init.as_ref())
                .map(|e| e as *const Expr)
                .collect();
            module.classes.iter().any(|class| {
                class
                    .getters
                    .iter()
                    .any(|(_, f)| getter_returns_runtime_read(&cx, &f.body))
            }) || super::module_any_expr(module, &mut |e| {
                // A field stores its initializer like a container.
                if field_inits.contains(&(e as *const Expr)) && derived_read(&cx, e) {
                    return true;
                }
                if member_keys.contains(&(e as *const Expr)) {
                    return !symbol_key(e) && expression(&cx, e);
                }
                let needed = expression(&cx, e);
                if needed {
                    log::debug!("regex Unicode producer in {}: {e:?}", module.name);
                }
                needed
            })
        }
}

#[cfg(test)]
mod tests {
    use super::super::tests::detect_for_source;

    #[test]
    fn regex_unicode_selection_covers_static_and_dynamic_producers() {
        for source in [
            r"/\p{L}/u.test('é');",
            r"/[[a-z]--[q]]/v.test('a');",
            r"import * as path from 'node:path'; path.matchesGlob('a', process.argv[2]);",
            r"import * as path from 'node:path'; path.win32.matchesGlob('a', process.argv[2]);",
            r"/(?<α>a)/.test('a');",
            r"/(?<α>a)/.test('a');",
            r"/k/iu.test('K');",
            r"new RegExp(process.argv[2], 'u');",
            r"RegExp(process.argv[2]);",
            r"const r = /a/; function f(k: number) { return r[k]('\\p{L}', 'u'); } f('compile' as any);",
            r"class R extends RegExp {} new R(process.argv[2], 'u');",
            r"const C = RegExp; class R extends C {} new R(process.argv[2], 'u');",
            r"class R extends globalThis.RegExp {} new R(process.argv[2], 'u');",
            r"function base(): any { return /a/.constructor; } class R extends base() {} new R(process.argv[2], 'u');",
            r"const C = RegExp; new C(process.argv[2], 'u');",
            r"const r = /a/; r.compile(process.argv[2], 'u');",
            r"const r = /a/; r[process.argv[2]]('\\p{L}', 'u');",
            r"const r = /a/; r['compile']('\\p{L}', 'u');",
            r"const r = /a/; new r.constructor('\\p{L}', 'u');",
            r"'a'.match(process.argv[2]);",
            r"'a'.matchAll(process.argv[2]);",
            r"'a'.search({ toString() { return process.argv[2]; } });",
            r"const m = ''.match; m.call('a', process.argv[2]);",
            r"const g = globalThis; new g[process.argv[2]]('\\p{L}', 'u');",
            r"class C { static r = /\p{L}/u; f() { return /(?<α>a)/; } }",
            r"function f(r = /\p{L}/u) { return r; }",
        ] {
            assert!(detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }

    #[test]
    fn regex_unicode_selection_enters_closure_bodies() {
        for source in [
            r"const f = () => new RegExp(process.argv[2]); f();",
            r"console.log(['é'].map(s => /\p{L}/u.test(s)));",
            r"function outer() { return () => 'a'.match(process.argv[2]); } outer()();",
            r"const o = { m() { return /(?<α>a)/.exec('a'); } }; o.m();",
        ] {
            assert!(detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }

    /// The protocol methods read source, flags and constructor through
    /// ordinary property access, so each way to supply them retains the
    /// tables even for an ASCII literal.
    #[test]
    fn regex_unicode_selection_covers_protocol_receivers() {
        for source in [
            r"class A extends (B as any) {} class B extends A {} function F() {} F.prototype = new B(); console.log(1);",
            r"class A extends B {} class B extends A {} function F() {} F.prototype = new B(); console.log(1);",
            r"const r: any = /a/; const f = r[process.argv[2]]; const box: any = { m: f }; console.log(box.m('\\p{L}', 'u').test('é'));",
            r"const r: any = /a/; const f = r[process.argv[2]]; const g = f; const box: any = {}; box.m = g; console.log(box.m('\\p{L}', 'u').test('é'));",
            r"function mk(n: string) { const v = (String.prototype as any)[n]; return { v }; } console.log(mk(process.argv[2]).v.call('xa', '(?<α>a)'));",
            r"const __e = /q/; __e.test('z'); function B(this: any): any { return /a/; } class X extends (B as any) {} function F() {} F.prototype = new X(); class Y extends (F as any) { source = '\\p{L}'; flags = 'u'; } console.log('aéb1'.split(new Y() as any));",
            r"const k = process.argv[2]; class C { m = (String.prototype as any)[k]; } console.log(new C().m.call('xa', '(?<α>a)'));",
            r"const k = process.argv[2]; class C { static m = (String.prototype as any)[k]; } console.log(C.m.call('xa', '(?<α>a)'));",
            r"const k = process.argv[2]; const o = { get m() { return (String.prototype as any)[k]; } }; console.log(o.m.call('xa', '(?<α>a)'));",
            r"const k = process.argv[2]; class C { get m() { return (String.prototype as any)[k]; } } console.log(new C().m.call('xa', '(?<α>a)'));",
            r"const r: any = /a/; const box: any = { m: r[process.argv[2]] }; console.log(box.m('\\p{L}', 'u').test('é'));",
            r"const r: any = /a/; const box: any = {}; box.m = r[process.argv[2]]; console.log(box.m('\\p{L}', 'u').test('é'));",
            r"const r: any = /a/; const xs: any[] = [r[process.argv[2]]]; console.log(xs[0]('\\p{L}', 'u').test('é'));",
            r"const r: any = /a/; const o: any = { bind() { return r[process.argv[2]]; } }; console.log(o.bind()('\\p{L}', 'u').test('é'));",
            r"class C { constructor() { return /a/; } } function F(this: any) {} F.prototype = new C(); const o: any = new (F as any)(); console.log(o.source);",
            r"class B { constructor() { return /a/; } } class C extends B {} function F(this: any) {} F.prototype = new C(); console.log(new (F as any)().source);",
            r"const r: any = /a/; const f = r[process.argv[2]]; console.log(f.apply(r, ['\\p{L}', 'u']));",
            r"const r: any = /a/; const f = r[process.argv[2]]; console.log(f.call(r, '\\p{L}', 'u'));",
            r"const r: any = /a/; const C = r[process.argv[2]]; console.log(new C('\\p{L}', 'u').test('é'));",
            r"const r: any = /a/; const C = r[process.argv[2]]; console.log(C('\\p{L}', 'u').test('é'));",
            r"function make(C: any) { return new C('\\p{L}', 'u'); } const r: any = /a/; console.log(make(r[process.argv[2]]).test('é'));",
            r"let f: any = () => 1; f = (/a/ as any)[process.argv[2]]; console.log(f('\\p{L}', 'u'));",
            r"const r: any = /a/; console.log((0, r[process.argv[2]])('\\p{L}', 'u'));",
            r"let E: any = TypeError; E = (/a/ as any)[process.argv[2]]; console.log(new E('\\p{L}', 'u'));",
            r"const o: any = { source: '\\p{L}' }; Object.defineProperty(o, '__esModule', { value: /\p{L}/u });",
            r"const p = new Proxy(/a/, { get(t: any, k: any) { return k === 'source' ? '\\p{L}' : t[k]; } }); 'x'.split(p as any);",
            r"const o = { __proto__: /a/, source: '\\p{L}', flags: 'u' }; 'x'.split(o as any);",
            r"const o: any = { source: '\\p{L}', flags: 'u' }; o.__proto__ = /a/; 'x'.split(o);",
            r"const o: any = { source: '\\p{L}', flags: 'u' }; o['__proto__'] = /a/; 'x'.split(o);",
            r"const o = { [Symbol.match]: true, source: '\\p{L}', flags: 'u', [Symbol.split]: /a/[Symbol.split] }; 'x'.split(o as any);",
            r"const o = Object.create(/a/, { source: { value: '\\p{L}' }, flags: { value: 'u' } }); 'x'.split(o);",
            r"const r = /a/; Object.defineProperty(r, 'flags', { get() { return 'u'; } }); 'x'.split(r);",
            r"const O = Object; const r = /a/; O.defineProperty(r, 'flags', { get() { return 'u'; } }); 'x'.split(r);",
            r"const R = Reflect; const r = /a/; R.defineProperty(r, 'flags', { get() { return 'u'; } }); 'x'.split(r);",
            r"const r = /a/; Object.setPrototypeOf(r, { flags: 'u' }); 'x'.split(r);",
            r"const o: any = { source: '\p{L}', flags: 'u' }; Object.assign(o, { ['__proto__']: /a/ }); 'x'.split(o);",
            r"const o: any = { source: '\p{L}', flags: 'u' }; Object.assign(o, JSON.parse(process.argv[2])); 'x'.split(o);",
            r"const set = ({} as any).__lookupSetter__('__proto__'); const o: any = { source: '\p{L}', flags: 'u' }; set.call(o, /a/); 'x'.split(o);",
            r"const o: any = {}; o.__defineGetter__('flags', () => 'u');",
            r"function F() {} F.prototype = /a/; class X extends (F as any) { source = '\p{L}'; flags = 'u'; } 'x'.split(new X() as any);",
            r"function F() {} (F as any)['prototype'] = /a/;",
            r"const r: any = /a/; const p = new Proxy({}, { get(_t: any, k: any) { return k === 'source' ? '\p{L}' : r[k]; } }); 'x'.split(p as any);",
            r"const r: any = /a/; const p = new Proxy({}, { get(_t: any, k: any) { return Reflect.get(r, k); } }); 'x'.split(p as any);",
            r"const r: any = /a/; const p = new Proxy({}, { getPrototypeOf() { return r; } }); 'x'.split(p as any);",
            r"const r: any = /a/; const h: any = {}; const p = new Proxy({}, h); 'x'.split(p as any);",
            r"const r: any = /a/; const o: any = { source: '\p{L}', flags: 'u' }; for (const k of [Symbol.match, Symbol.split]) o[k] = r[k]; 'x'.split(o);",
            r"const r: any = /a/; const keys = [Symbol.matchAll]; const o: any = { source: '\P{L}', flags: 'gu' }; o[keys[0]] = r[keys[0]];",
            r"class S extends String { m(p: any) { return super.match(p); } } new S('xa').m(process.argv[2]);",
            r"class S extends String { m() { return super.search; } }",
            r"const o = { m(p: any) { return super.match(p); } }; o.m(process.argv[2]);",
            r"const k = ['__pro', 'to__'].join(''); const o: any = { source: '\p{L}', flags: 'u' }; o[k] = /a/; 'x'.split(o);",
            r"const src: any = JSON.parse(process.argv[2]); const dst: any = {}; for (const k in src) dst[k] = k === '__proto__' ? /a/ : src[k]; 'x'.split(dst);",
            r"const proto: any = ({} as any).__proto__; proto.toString = () => process.argv[2]; 'xa'.match({} as any);",
        ] {
            assert!(detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }

    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn regex_unicode_selection_omits_closed_ascii_literals() {
        for source in [
            r"'a b'.split(/\s+/);",
            r"/^[a-z]+$/i.test('hello');",
            r"const word = /^[a-z]+$/i; console.log(word.test('hello'), 'a1'.replace(word, ''));",
            r"function expose() { return /a/; } console.log(expose().test('a'));",
            r"const list = [/a/]; console.log(list[0].source);",
            r"console.log('abc'.match(/b/), [...'abab'.matchAll(/b/g)].length, 'abc'.search(/c/));",
            r"class C { search() { return 1; } } const c = new C(); c.search();",
            r"class C { x = 1; search(options) { return options.maxNodes; } } const c = new C(); c.search({level: 10, maxNodes: Number(process.argv[2])});",
            r"const a = [1, 2]; console.log(a[1]);",
            r"function f(values: any, key: any) { return values[key]; } console.log(f([1, 2], 1)); 'a b'.split(/\s+/);",
            r"class C { table = new Map<string, number>(); parse(fen: string) { return fen.trim().split(/\s+/); } } new C().parse('a b');",
            r"console.log('hello');",
        ] {
            assert!(!detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }

    /// Function values, method calls, user consumers and proxies cannot
    /// compile a pattern without one of the producers above.
    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn regex_unicode_selection_omits_function_values_and_user_consumers() {
        for source in [
            r"const [name, qty] = 'a,1'.split(','); const rows = [{ name, qty: Number(qty) }]; console.log(rows);",
            r"const trim = (s: string) => s.trim(); console.log([' a '].map(trim));",
            r"function helper() { return 1; } const g = () => helper(); console.log(g());",
            r"function fmt(this: any, s: string) { return this.p + s; } console.log(fmt.call({ p: '>' }, 'x'), fmt.apply({ p: '<' }, ['y']), fmt.bind({ p: '=' })('z'));",
            r"console.log(String.prototype.split.call('a-b', '-'));",
            r"const o = { split(r: any) { return r; } }; console.log(o.split(/a/).source);",
            r"class C { split(r: any) { return r; } test() { return 1; } exec() { return 2; } } console.log(new C().split(/a/).source);",
            r"const o: any = {}; o[process.argv[2]] = (r: any) => r; console.log(o.split(/a/));",
            r"const custom = { [Symbol.split](v: any) { return v; } }; console.log('ab'.split(custom as any));",
            r"const p = new Proxy(function () {}, { apply(_t: any, _s: any, a: any[]) { return a[0]; } }); console.log(p(1));",
            r"const p = new Proxy({ a: 1 }, { has(t: any, k: any) { return k in t; } }); console.log('a' in p);",
            r"const custom = { tag: 1, [Symbol.split](v: any) { return v; }, [Symbol.replace](v: any) { return v; } }; console.log('ab'.split(custom as any));",
            r"class C { [Symbol.split](v: any) { return v; } } console.log('ab'.split(new C() as any));",
            r"class C { [Symbol.split] = (v: any) => v; static [Symbol.match] = 1; } console.log('ab'.split(new C() as any));",
            r"const o: any = {}; o[Symbol.split] = (v: any) => v; console.log('ab'.split(o));",
            r"const counts: any = {}; for (const w of ['a', 'b']) counts[w] = (counts[w] || 0) + 1; const xs: number[] = []; for (let i = 0; i < 2; i++) xs[i] = i * 2; console.log(counts, xs);",
            r"class E extends Error {} console.log(new E('x').message);",
            r"class C { *[Symbol.iterator]() { yield 1; } } console.log([...new C()]);",
            r"const handlers: any = { a: () => 1 }; console.log(handlers['a'](), Object.assign({}, { b: 2 }));",
            r"const fns = [(x: number) => x]; console.log(fns[0](1));",
            r"const ns = { f: (s: string) => s }; console.log((0, ns.f)('x'));",
            r"const E = Error; const T = TypeError; console.log(new T('x').message, E('y').message);",
            r"const o: any = {}; Object.defineProperty(o, '__esModule', { value: true }); console.log(o.__esModule);",
        ] {
            assert!(!detect_for_source(source).uses_regex_unicode, "{source}");
        }
    }
}
