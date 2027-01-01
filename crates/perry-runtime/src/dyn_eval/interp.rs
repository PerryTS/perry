//! Statement interpreter + call machinery for #6559.
//!
//! Supported statement subset (everything the ajv / fast-json-stringify /
//! find-my-way / zod code generators emit):
//! var/let/const (incl. destructuring + defaults), expression statements,
//! if/else, for / for-of / for-in, while, do-while, switch, break/continue
//! (with labels), labeled statements, return, throw, try/catch/finally,
//! blocks, function and class declarations, empty statements.
//! Unsupported statements throw the #6559 diagnostic TypeError naming the
//! construct (see `bridge::throw_unsupported`).

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use perry_parser::run_time_text::{
    LexicalName, has_use_strict, let_names, lexical_names, pattern_names, var_names,
};
use perry_parser::{Spanned, swc_ecma_ast as ast};
use swc_ecma_visit::{Visit, VisitWith};

use super::bridge::{self, throw_unsupported};
use super::class::{self, ClassParts};
use super::expr::{assign_name, eval_expr, eval_named, property_key};
use super::iterate;
use super::{
    InterpBody, InterpFn, Prologue, call_depth_enter, call_depth_leave, env, root_get, root_push,
    root_set, roots_len, roots_truncate,
};

/// Per-invocation context threaded through the walkers. Values live in the
/// rooted stack; the context only carries indices (GC-move-proof).
#[derive(Clone, Copy)]
pub(crate) struct Ctx {
    /// Root index of the frame's `this`, the hole in a derived constructor
    /// ([`class::this_value`]).
    pub this_idx: usize,
    /// Root index the frame's return value is written to.
    pub ret_idx: usize,
    /// Root index of the global object used for identifier/globalThis lookup.
    pub global_idx: usize,
    /// Root index of the realm global that owns intrinsic constructors.
    pub intrinsics_idx: usize,
    pub variable_env_idx: usize,
    /// Current ECMAScript strict-mode state.
    pub strict: bool,
    pub strings_allowed: bool,
    pub wasm_allowed: bool,
    /// Collecting cell whose AST holds the statements being executed; the
    /// nested-function cache is scoped to it. Pinned for the frame's life.
    pub owner_fn: f64,
    /// The text of the frame may hold a direct `eval`.
    pub may_eval: bool,
    /// The text of the frame makes functions or classes, or may do so.
    pub makes_closures: bool,
}

/// Statement completion. Thrown exceptions never appear here — they longjmp
/// through the runtime's exception machinery.
pub(crate) enum Flow {
    Normal,
    Return,
    Break(Option<String>),
    Continue(Option<String>),
}

// ── nested-function registration cache ────────────────────────────────────

/// AST-node address → prepared native function, owned by the parent AST.
/// A node belongs to the AST that contains the
/// node (`ctx.owner_fn`). Nested function/arrow expressions evaluate many
/// times (ajv validators run per request); registering the node once per
/// parent keeps its memo bounded by the number of syntactic functions of
/// live parents. The entry lives exactly as long as the parent AST: the GC
/// collection drops the parent cell and its AST together, so a recycled
/// address never reaches a stale entry.
pub(super) fn fn_id_for_node(ctx: &Ctx, addr: usize, build: impl FnOnce() -> InterpFn) -> f64 {
    super::function_owner::node_fn_id(ctx.owner_fn, addr, build)
}

// ── construction ───────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FnKind {
    #[default]
    Function,
    Arrow,
    /// A method or an accessor: no constructor.
    Method,
    BaseClass,
    DerivedClass,
}

pub(crate) struct InterpFnParts {
    pub params: Vec<ast::Pat>,
    pub body: InterpBody,
    pub inherited_strict: bool,
    pub kind: FnKind,
    pub class: Option<ClassParts>,
    pub range: Range<usize>,
}

/// Where a node lies in the text it was parsed from.
pub(super) fn text_range(first: &impl Spanned, last: &impl Spanned) -> Range<usize> {
    // A text is the only file of its source map, which starts at 1.
    let offset = |position: u32| position.saturating_sub(1) as usize;
    offset(first.span().lo.0)..offset(last.span().hi.0)
}

pub(crate) fn build_interp_fn(parts: InterpFnParts) -> InterpFn {
    let InterpFnParts {
        params,
        body,
        inherited_strict,
        kind,
        class,
        range,
    } = parts;
    let mut hoisted_vars = Vec::new();
    if let InterpBody::Block(stmts) = &body {
        var_names(stmts, &mut hoisted_vars);
    }
    let strict =
        inherited_strict || matches!(&body, InterpBody::Block(stmts) if has_use_strict(stmts));
    let prologue = prepare_prologue(&params, &body, class.as_ref(), &hoisted_vars);
    InterpFn {
        params,
        body,
        hoisted_vars,
        strict,
        prologue,
        kind,
        class,
        range,
        ..Default::default()
    }
}

impl InterpFn {
    /// ECMAScript `length`.
    pub(super) fn length(&self) -> u32 {
        self.params
            .iter()
            .take_while(|param| !matches!(param, ast::Pat::Assign(_) | ast::Pat::Rest(_)))
            .count() as u32
    }

    /// What `toString` shows.
    pub(super) fn text(&self) -> &str {
        let text = self.source.get(self.range.clone()).unwrap_or_default();
        match text.strip_prefix("static").map(str::trim_start) {
            Some(accessor) if accessor.starts_with("get") || accessor.starts_with("set") => {
                accessor
            }
            _ => text,
        }
    }
}

/// What the mere presence of a word decides a call must set up. Nested
/// functions count.
#[derive(Clone, Copy, Default)]
pub(crate) struct Mentions {
    pub arguments: bool,
    pub eval: bool,
    pub new_target: bool,
    pub super_: bool,
    /// Functions, methods and classes.
    pub closures: bool,
}

impl Visit for Mentions {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.arguments |= ident.sym == "arguments";
        self.eval |= ident.sym == "eval";
    }

    fn visit_meta_prop_expr(&mut self, _: &ast::MetaPropExpr) {
        self.new_target = true;
    }

    fn visit_super(&mut self, _: &ast::Super) {
        self.super_ = true;
    }

    fn visit_function(&mut self, function: &ast::Function) {
        self.closures = true;
        function.visit_children_with(self);
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        self.closures = true;
        arrow.visit_children_with(self);
    }

    fn visit_class(&mut self, class: &ast::Class) {
        self.closures = true;
        class.visit_children_with(self);
    }
}

fn prepare_prologue(
    params: &[ast::Pat],
    body: &InterpBody,
    class: Option<&ClassParts>,
    vars: &[String],
) -> Prologue {
    let mut mentions = Mentions::default();
    params.visit_with(&mut mentions);
    match body {
        InterpBody::Block(stmts) => stmts.visit_with(&mut mentions),
        InterpBody::Expr(expr) => expr.visit_with(&mut mentions),
    }
    for value in class.into_iter().flat_map(ClassParts::initializers) {
        value.visit_with(&mut mentions);
    }
    let plain: Option<Vec<String>> = params
        .iter()
        .map(|param| match param {
            ast::Pat::Ident(name) => Some(name.id.sym.to_string()),
            _ => None,
        })
        .collect();
    let mut hidden = false;
    let names = plain.map(|params| {
        // Of two parameters with one name, the last gives the value.
        let last: HashMap<String, usize> = params.iter().cloned().zip(0..).collect();
        // A parameter of that name hides the object; a `var` of it does not.
        hidden = last.contains_key("arguments");
        let mut names: Vec<(String, Option<usize>)> = Vec::new();
        let mut known = HashSet::new();
        for name in params.iter().chain(vars) {
            if known.insert(name) {
                names.push((name.clone(), last.get(name).copied()));
            }
        }
        names
    });
    let mut by_pattern = Vec::new();
    if names.is_none() {
        for param in params {
            pattern_names(param, &mut by_pattern);
        }
    }
    let mut lexical: Vec<LexicalName<'_>> = Vec::new();
    if let InterpBody::Block(stmts) = body {
        lexical_names(stmts, &mut lexical);
    }
    // So does a lexical name of the body, unless the parameters run code.
    hidden |= names.is_some() && lexical.iter().any(|name| name.name == "arguments");
    Prologue {
        pattern_names: by_pattern,
        lexical: lexical
            .iter()
            .map(|name| (name.name.to_string(), name.constant))
            .collect(),
        reads_arguments: !hidden && (mentions.arguments || mentions.eval),
        mentions,
        names,
    }
}

/// Eager construction-time rejection of constructs that can never run.
/// Deep rejection stays lazy (interpretation-time) so this scan does not need
/// a full AST visitor; the wrapper-level checks here are the ones
/// feature-probing callers depend on failing fast.
pub(crate) fn scan_function_supported(func: &ast::Function) {
    if func.is_generator {
        throw_unsupported("generator function");
    }
    if func.is_async {
        throw_unsupported("async function (no async codegen target needs it yet)");
    }
}

// ── closures & the native thunk ────────────────────────────────────────────

/// Sentinel capture value for "no lexical this — read the dynamic receiver".
const NO_LEXICAL_THIS: u64 = crate::value::TAG_HOLE;

/// Allocate the first-class runtime closure for an interpreted function.
/// Captures: [0] collecting parsed-function cell, [1] defining environment (traced pointer),
/// [2] lexical `this` of an arrow (the hole in a derived constructor), [3] target global,
/// [4] intrinsic-global fallback, [5] string code generation policy,
/// [6] WebAssembly code generation policy.
pub(crate) fn alloc_interp_closure(
    fn_id: f64,
    def_env: f64,
    lexical_this: Option<f64>,
    ctx: &Ctx,
) -> f64 {
    // Root the prepared cell across environment and closure allocations.
    let prepared =
        super::function_owner::pin_function(fn_id).expect("registered interpreted function");
    let env_idx = root_push(def_env);
    let this_idx = root_push(lexical_this.unwrap_or(f64::from_bits(NO_LEXICAL_THIS)));
    let info = match prepared.kind {
        FnKind::Function | FnKind::BaseClass => {
            crate::fn_info!(unwind_in_tests interp_thunk, 1; with_rest(0))
        }
        FnKind::Arrow => {
            crate::fn_info!(unwind_in_tests interp_thunk, 1; with_rest(0), with_flags(crate::closure::FN_ARROW))
        }
        FnKind::Method => {
            crate::fn_info!(unwind_in_tests interp_thunk, 1; with_rest(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR))
        }
        FnKind::DerivedClass => {
            crate::dyn_eval_hooks::install_construct_derived();
            crate::fn_info!(unwind_in_tests derived_constructor_thunk, 1; with_rest(0))
        }
    };
    let closure = crate::closure::js_closure_alloc(info, 7);
    if closure.is_null() {
        roots_truncate(env_idx);
        bridge::throw_range_error("out of memory allocating dynamic function");
    }
    let global = root_get(ctx.global_idx);
    let intrinsics = root_get(ctx.intrinsics_idx);
    crate::closure::js_closure_set_capture_f64(closure, 0, fn_id);
    crate::closure::js_closure_set_capture_bits(closure, 1, root_get(env_idx).to_bits());
    crate::closure::js_closure_set_capture_bits(closure, 2, root_get(this_idx).to_bits());
    crate::closure::js_closure_set_capture_bits(closure, 3, global.to_bits());
    crate::closure::js_closure_set_capture_bits(closure, 4, intrinsics.to_bits());
    crate::closure::js_closure_set_capture_f64(closure, 5, ctx.strings_allowed as u8 as f64);
    crate::closure::js_closure_set_capture_f64(closure, 6, ctx.wasm_allowed as u8 as f64);
    // Record the capture layout + fire write barriers so the GC traces the
    // environment / lexical-this slots (they are heap pointers).
    unsafe {
        crate::closure::rebuild_closure_layout_and_barriers(closure, 7);
    }
    roots_truncate(env_idx);
    crate::value::js_nanbox_pointer(closure as i64)
}

/// What [`alloc_interp_closure`] put in a closure.
pub(super) struct Captures {
    pub fn_id: f64,
    pub env: f64,
    this: f64,
    pub global: f64,
    pub intrinsics: f64,
    pub strings_allowed: bool,
    pub wasm_allowed: bool,
}

impl Captures {
    pub(super) fn of(closure: f64) -> Self {
        let closure = closure_ptr(closure);
        let value =
            |index| f64::from_bits(crate::closure::js_closure_get_capture_bits(closure, index));
        Captures {
            fn_id: value(0),
            env: value(1),
            this: value(2),
            global: value(3),
            intrinsics: value(4),
            strings_allowed: value(5) != 0.0,
            wasm_allowed: value(6) != 0.0,
        }
    }
}

fn closure_ptr(closure: f64) -> *mut crate::closure::ClosureHeader {
    crate::value::js_nanbox_get_pointer(closure) as *mut crate::closure::ClosureHeader
}

/// `#[inline]` keeps the code pointer of a `closure` that is one.
fn code_of(value: f64) -> *const u8 {
    let value = crate::value::JSValue::from_bits(value.to_bits());
    if value.is_pointer() && crate::closure::is_closure_ptr(value.as_pointer::<u8>() as usize) {
        crate::closure::get_valid_func_ptr(value.as_pointer())
    } else {
        std::ptr::null()
    }
}

pub(super) fn is_derived_constructor(value: f64) -> bool {
    std::ptr::eq(code_of(value), derived_constructor_thunk as *const u8)
}

/// The text of the interpreted function at `closure`; `None` for any other.
pub(crate) fn function_text(closure: usize) -> Option<String> {
    let closure = crate::value::js_nanbox_pointer(closure as i64);
    let code = code_of(closure);
    if !std::ptr::eq(code, interp_thunk as *const u8) && !is_derived_constructor(closure) {
        return None;
    }
    let function = super::lookup_fn(Captures::of(closure).fn_id)?;
    Some(function.text().to_string())
}

/// Give the closure at `closure_idx` its own `name` and `length`.
pub(super) fn name_closure(closure_idx: usize, name: &str, length: u32) {
    let closure = closure_ptr(root_get(closure_idx));
    crate::object::set_bound_native_closure_metadata(closure, name, length);
}

/// `closure`, an anonymous function, with the name of what it is assigned to.
pub(super) fn name_function(closure: f64, name: &str) -> f64 {
    let closure_idx = root_push(closure);
    let prepared = super::lookup_fn(Captures::of(closure).fn_id).expect("interpreted function");
    name_closure(closure_idx, name, prepared.length());
    let closure = root_get(closure_idx);
    roots_truncate(closure_idx);
    closure
}

/// The single native entry every interpreted closure but a derived constructor
/// shares. Reads its identity + environment from capture slots and runs the
/// tree-walker.
// Like the generic closure dispatchers, this frame can pass a Perry exception
// from interpreted code to a generated caller. Debug/test runtimes need the
// unwind-capable spelling so Rust does not install an RFC-2945 guard. Shipped
// panic-abort runtimes deliberately use plain C so the raw exception crosses
// without the inverse panic-abort C-unwind guard (#8479, #9207).
#[cfg(not(panic = "abort"))]
extern "C-unwind" fn interp_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    raw_args: f64,
) -> f64 {
    interp_thunk_impl(this, closure, raw_args)
}

#[cfg(panic = "abort")]
extern "C" fn interp_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    raw_args: f64,
) -> f64 {
    interp_thunk_impl(this, closure, raw_args)
}

fn interp_thunk_impl(
    this: crate::closure::JsThis,
    closure: *const crate::closure::ClosureHeader,
    raw_args: f64,
) -> f64 {
    let closure = crate::value::js_nanbox_pointer(closure as i64);
    let args = rest_values(raw_args);
    super::interp_entry(|| invoke(closure, this.as_f64(), None, &args))
}

fn rest_values(raw_args: f64) -> crate::gc::HeldValues {
    let raw_args =
        (raw_args.to_bits() & crate::value::POINTER_MASK) as *const crate::array::ArrayHeader;
    if raw_args.is_null() {
        return crate::gc::HeldValues::new();
    }
    (0..crate::array::js_array_length(raw_args))
        .map(|index| crate::array::js_array_get_f64(raw_args, index))
        .collect()
}

#[cfg(not(panic = "abort"))]
extern "C-unwind" fn derived_constructor_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    raw_args: f64,
) -> f64 {
    derived_constructor_impl(closure, raw_args)
}

#[cfg(panic = "abort")]
extern "C" fn derived_constructor_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    raw_args: f64,
) -> f64 {
    derived_constructor_impl(closure, raw_args)
}

/// A call of the class: only a `[[Construct]]` path that did not go through
/// [`class::construct_derived`] gives it a `new.target`.
fn derived_constructor_impl(closure: *const crate::closure::ClosureHeader, raw_args: f64) -> f64 {
    let new_target = crate::object::own_new_target(closure);
    let closure = crate::value::js_nanbox_pointer(closure as i64);
    if bridge::is_undefined(new_target) {
        class::throw_called_without_new(closure);
    }
    let args = rest_values(raw_args);
    super::interp_entry(|| class::run_derived(closure, &args, new_target))
}

/// Run one interpreted call: fresh scope chained to the defining env, params
/// bound (destructuring + defaults), vars hoisted, function declarations
/// hoisted, body executed. Runs inside [`super::interp_entry`]. `constructed`
/// is the `new.target` of a derived constructor; every other function finds
/// out for itself whether it is one that runs.
pub(super) fn invoke(closure: f64, this: f64, constructed: Option<f64>, args: &[f64]) -> f64 {
    let captures = Captures::of(closure);
    let fn_id = captures.fn_id;
    let fun = match super::function_owner::pin_function(fn_id) {
        Some(f) => f,
        None => bridge::throw_type_error(
            "perry runtime interpreter (#6559): interpreted function is not available on this \
             thread",
        ),
    };
    if call_depth_enter().is_err() {
        bridge::throw_range_error("Maximum call stack size exceeded (interpreted)");
    }
    let is_arrow = fun.kind == FnKind::Arrow;
    let is_derived = fun.kind == FnKind::DerivedClass;
    let mentions = &fun.prologue.mentions;
    let reads_new_target = !is_arrow && (mentions.new_target || mentions.eval || is_derived);
    let new_target = match constructed {
        Some(new_target) => new_target,
        None if reads_new_target || fun.kind == FnKind::BaseClass => {
            crate::object::own_new_target(closure_ptr(closure))
        }
        None => bridge::undefined(),
    };
    if fun.kind == FnKind::BaseClass && bridge::is_undefined(new_target) {
        class::throw_called_without_new(closure);
    }
    let this = if is_arrow {
        captures.this
    } else if !fun.strict && bridge::is_nullish(this) {
        captures.global
    } else {
        this
    };
    let base = roots_len();
    // Root the incoming this + every argument: default-value evaluation and
    // destructuring allocate, which can move any of them.
    let this_idx = root_push(this);
    let ret_idx = root_push(bridge::undefined());
    let global_idx = root_push(captures.global);
    let intrinsics_idx = root_push(captures.intrinsics);
    let def_env_idx = root_push(captures.env);
    let closure_idx = root_push(closure);
    let new_target_idx = reads_new_target.then(|| root_push(new_target));
    let arg_idxs = args.iter().copied().map(root_push).collect::<Vec<_>>();
    let nargs = fun.params.len().min(arg_idxs.len());
    if fun.kind == FnKind::BaseClass {
        class::init_instance(closure, this);
    }
    let call_env = match &fun.prologue.names {
        Some(names) => env::env_new_call(
            root_get(def_env_idx),
            names.iter().map(|(name, from)| {
                let value = from.and_then(|index| arg_idxs.get(index));
                let value = value.map_or_else(bridge::undefined, |&idx| root_get(idx));
                (name.as_str(), value)
            }),
            fun.prologue.lexical_names(),
        ),
        None => env::env_new_parameters(root_get(def_env_idx), &fun.prologue.pattern_names),
    };
    let env_idx = root_push(call_env);

    if !is_arrow && fun.prologue.reads_arguments {
        let scope = crate::gc::RuntimeHandleScope::new();
        let values: crate::gc::RootedSlice<'_> = arg_idxs
            .iter()
            .map(|&idx| scope.root_nanbox_f64(root_get(idx)))
            .collect();
        let restricted = fun.strict || fun.prologue.names.is_none();
        let arguments = crate::object::arguments_object_alloc_rooted(
            &values,
            root_get(closure_idx),
            restricted,
            0,
        );
        let arguments = crate::value::js_nanbox_pointer(arguments as i64);
        env::define(root_get(env_idx), "arguments", arguments);
    }
    if let Some(new_target_idx) = new_target_idx {
        env::define(root_get(env_idx), env::NEW_TARGET, root_get(new_target_idx));
    }
    if is_derived {
        env::define(
            root_get(env_idx),
            env::DERIVED_CONSTRUCTOR,
            root_get(closure_idx),
        );
        env::define_uninitialized(root_get(env_idx), env::DERIVED_THIS);
    }

    let ctx = Ctx {
        this_idx,
        ret_idx,
        global_idx,
        intrinsics_idx,
        variable_env_idx: env_idx,
        strict: fun.strict,
        strings_allowed: captures.strings_allowed,
        wasm_allowed: captures.wasm_allowed,
        owner_fn: fn_id,
        may_eval: mentions.eval,
        makes_closures: mentions.closures || mentions.eval,
    };

    // Parameters. Plain names and `var`s are in the scope since its birth.
    let by_pattern = fun.prologue.names.is_none();
    let patterns = fun.params.iter().enumerate();
    for (i, pat) in patterns.filter(|_| by_pattern) {
        // `...rest` (always the last parameter) collects every argument from
        // its position on.
        if let ast::Pat::Rest(rest) = pat {
            let rest_idx = root_push(bridge::array_new());
            for &arg_idx in arg_idxs.iter().skip(i) {
                bridge::array_push_rooted(rest_idx, root_get(arg_idx));
            }
            bind_pattern(&ctx, &rest.arg, root_get(rest_idx), env_idx, true);
            break;
        }
        let value = if i < nargs {
            root_get(arg_idxs[i])
        } else {
            bridge::undefined()
        };
        bind_pattern(&ctx, pat, value, env_idx, true);
    }
    // `var` hoisting (params win over the undefined pre-binding). Only the
    // call scope counts: an outer binding of the same name is shadowed.
    if by_pattern {
        for name in &fun.hoisted_vars {
            env::ensure_var_binding(root_get(env_idx), name);
        }
    }
    // The code of the parameters does not see the lexical names of the body.
    let names: Vec<_> = if by_pattern {
        fun.prologue.lexical_names().collect()
    } else {
        Vec::new()
    };
    let body_env_idx = if names.is_empty() {
        env_idx
    } else {
        root_push(env::env_new_block(root_get(env_idx), &names))
    };

    match &fun.body {
        InterpBody::Expr(e) => {
            let v = eval_expr(&ctx, e, env_idx);
            root_set(ret_idx, v);
        }
        InterpBody::Block(stmts) => {
            hoist_declarations(&ctx, stmts, body_env_idx, true);
            let _ = exec_stmts(&ctx, stmts, body_env_idx);
        }
    }

    let mut result = root_get(ret_idx);
    if is_derived {
        result = class::derived_result(result, root_get(env_idx));
    }
    roots_truncate(base);
    call_depth_leave();
    result
}

/// Run a static block: a body of its own with no parameters, whose lexical
/// names are in its scope.
pub(super) fn exec_body(ctx: &Ctx, stmts: &[ast::Stmt], env_idx: usize) {
    let mut vars = Vec::new();
    var_names(stmts, &mut vars);
    for name in &vars {
        env::ensure_var_binding(root_get(env_idx), name);
    }
    hoist_declarations(ctx, stmts, env_idx, true);
    let _ = exec_stmts(ctx, stmts, env_idx);
}

/// The prepared function of a `function` expression, declaration or method.
fn function_id(ctx: &Ctx, function: &ast::Function, kind: FnKind, range: Range<usize>) -> f64 {
    if function.is_generator || function.is_async {
        throw_unsupported("generator/async function");
    }
    fn_id_for_node(ctx, function as *const ast::Function as usize, || {
        build_interp_fn(InterpFnParts {
            params: perry_parser::function_parameter_patterns(function)
                .map(std::borrow::Cow::into_owned)
                .collect(),
            body: InterpBody::Block(
                function
                    .body
                    .as_ref()
                    .map(|body| body.stmts.clone())
                    .unwrap_or_default(),
            ),
            inherited_strict: ctx.strict,
            kind,
            class: None,
            range,
        })
    })
}

/// The closure of a function expression, whose body sees its own name.
pub(super) fn function_expr(ctx: &Ctx, expr: &ast::FnExpr, env_idx: usize) -> f64 {
    let fn_id = function_id(
        ctx,
        &expr.function,
        FnKind::Function,
        text_range(expr, expr),
    );
    let prepared = super::function_owner::pin_function(fn_id).expect("registered nested function");
    let Some(name) = &expr.ident else {
        return alloc_interp_closure(fn_id, root_get(env_idx), None, ctx);
    };
    let name_env_idx = root_push(env::env_new(root_get(env_idx)));
    let closure_idx = root_push(alloc_interp_closure(
        fn_id,
        root_get(name_env_idx),
        None,
        ctx,
    ));
    name_closure(closure_idx, &name.sym, prepared.length());
    env::define(root_get(name_env_idx), &name.sym, root_get(closure_idx));
    env::make_immutable(root_get(name_env_idx));
    let closure = root_get(closure_idx);
    roots_truncate(name_env_idx);
    closure
}

pub(super) fn arrow_expr(ctx: &Ctx, arrow: &ast::ArrowExpr, env_idx: usize) -> f64 {
    if arrow.is_generator || arrow.is_async {
        throw_unsupported("generator/async arrow function");
    }
    let fn_id = fn_id_for_node(ctx, arrow as *const ast::ArrowExpr as usize, || {
        build_interp_fn(InterpFnParts {
            params: arrow.params.clone(),
            body: match arrow.body.as_ref() {
                ast::ArrowFunctionBody::FunctionBody(b) => InterpBody::Block(b.stmts.clone()),
                ast::ArrowFunctionBody::Expr(e) => InterpBody::Expr(e.clone()),
            },
            inherited_strict: ctx.strict,
            kind: FnKind::Arrow,
            class: None,
            range: text_range(arrow, arrow),
        })
    });
    let this = root_get(ctx.this_idx);
    alloc_interp_closure(fn_id, root_get(env_idx), Some(this), ctx)
}

/// The closure of a method or accessor of the object at `home_idx`.
pub(super) fn method_closure(
    ctx: &Ctx,
    function: &ast::Function,
    range: Range<usize>,
    env_idx: usize,
    home_idx: usize,
) -> f64 {
    let fn_id = function_id(ctx, function, FnKind::Method, range);
    let prepared = super::function_owner::pin_function(fn_id).expect("registered method");
    let mentions = prepared.prologue.mentions;
    let mut env = root_get(env_idx);
    if mentions.super_ || mentions.eval {
        let home_env_idx = root_push(env::env_new(env));
        env::define(root_get(home_env_idx), env::HOME, root_get(home_idx));
        env = root_get(home_env_idx);
    }
    alloc_interp_closure(fn_id, env, None, ctx)
}

/// Bring the declarations of a statement list into the current scope before any
/// statement runs: a function with its value (ajv's serializers call
/// later-declared helpers). `declare` is false for the functions of a script,
/// which belong to its variable environment.
pub(super) fn hoist_declarations(ctx: &Ctx, stmts: &[ast::Stmt], env_idx: usize, declare: bool) {
    for stmt in stmts {
        if let ast::Stmt::Decl(ast::Decl::Fn(f)) = stmt {
            let fn_id = function_id(ctx, &f.function, FnKind::Function, text_range(f, f));
            let length = super::lookup_fn(fn_id).map_or(0, |function| function.length());
            let value_idx = root_push(alloc_interp_closure(fn_id, root_get(env_idx), None, ctx));
            name_closure(value_idx, &f.ident.sym, length);
            if declare {
                env::define(root_get(env_idx), &f.ident.sym, root_get(value_idx));
            } else {
                assign_name(ctx, &f.ident.sym, root_get(value_idx), env_idx);
            }
            roots_truncate(value_idx);
        }
    }
}

// ── statements ─────────────────────────────────────────────────────────────

pub(crate) fn exec_stmts(ctx: &Ctx, stmts: &[ast::Stmt], env_idx: usize) -> Flow {
    for stmt in stmts {
        match exec_stmt(ctx, stmt, env_idx) {
            Flow::Normal => {}
            other => return other,
        }
    }
    Flow::Normal
}

/// Execute script/global code in a persistent lexical environment. Top-level
/// `var` and function declarations route through the object-environment root;
/// `let`/`const` stay on `env_idx`, so repeated VM evaluations share lexicals
/// without exposing them as sandbox properties.
pub(crate) fn exec_script_stmts(ctx: &Ctx, stmts: &[ast::Stmt], env_idx: usize) -> Flow {
    let mut vars = Vec::new();
    var_names(stmts, &mut vars);
    crate::cold_sort::sort_by(&mut vars, |a, b| a.cmp(b));
    vars.dedup();
    for name in vars {
        if !env::is_bound(root_get(env_idx), &name) {
            // Declared even in strict code, which assigns no new global.
            let ctx = &Ctx {
                strict: false,
                ..*ctx
            };
            assign_name(ctx, &name, bridge::undefined(), env_idx);
        }
    }
    let mut names = Vec::new();
    lexical_names(stmts, &mut names);
    env::declare_uninitialized(env_idx, &names);
    hoist_declarations(ctx, stmts, env_idx, false);
    for stmt in stmts {
        let flow = if let ast::Stmt::Expr(expr) = stmt {
            let value = eval_expr(ctx, &expr.expr, env_idx);
            root_set(ctx.ret_idx, value);
            Flow::Normal
        } else {
            exec_stmt(ctx, stmt, env_idx)
        };
        if !matches!(flow, Flow::Normal) {
            return flow;
        }
    }
    Flow::Normal
}

/// Run the text of a direct eval, whose lexical names are in the scope at
/// `lexical_env_idx`.
pub(crate) fn exec_direct_eval_stmts(
    ctx: &Ctx,
    stmts: &[ast::Stmt],
    lexical_env_idx: usize,
    variable_env_idx: usize,
) -> Flow {
    let mut vars = Vec::new();
    var_names(stmts, &mut vars);
    // A function is declared beside the `var`s, not in the scope of an outer
    // binding of its name.
    vars.extend(stmts.iter().filter_map(|stmt| match stmt {
        ast::Stmt::Decl(ast::Decl::Fn(f)) => Some(f.ident.sym.to_string()),
        _ => None,
    }));
    crate::cold_sort::sort_by(&mut vars, |a, b| a.cmp(b));
    vars.dedup();
    for name in vars {
        env::ensure_var_binding(root_get(variable_env_idx), &name);
    }
    hoist_declarations(ctx, stmts, lexical_env_idx, ctx.strict);
    for stmt in stmts {
        let flow = if let ast::Stmt::Expr(expr) = stmt {
            let value = eval_expr(ctx, &expr.expr, lexical_env_idx);
            root_set(ctx.ret_idx, value);
            Flow::Normal
        } else {
            exec_stmt(ctx, stmt, lexical_env_idx)
        };
        if !matches!(flow, Flow::Normal) {
            return flow;
        }
    }
    Flow::Normal
}

/// A block owns its lexical declarations and block-level functions, including
/// sloppy-mode Annex B functions. A binding-free block can execute in its
/// parent's already-rooted environment. Decide directly from the borrowed AST;
/// nothing is prepared or retained between executions.
fn block_needs_environment(ctx: &Ctx, block: &ast::BlockStmt) -> bool {
    if block.stmts.iter().any(|stmt| {
        matches!(stmt, ast::Stmt::Decl(decl)
            if !matches!(decl, ast::Decl::Var(var) if var.kind == ast::VarDeclKind::Var))
    }) {
        return true;
    }

    if !ctx.may_eval {
        return false;
    }

    // Conservatively keep the current environment for potentially direct
    // eval. Eval's own let/const have a separate lexical environment, so this
    // could later be relaxed after a focused semantic proof.
    struct DirectEval(bool);
    impl Visit for DirectEval {
        fn visit_expr(&mut self, expr: &ast::Expr) {
            if !self.0 {
                expr.visit_children_with(self);
            }
        }

        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            fn is_eval(expr: &ast::Expr) -> bool {
                match expr {
                    ast::Expr::Ident(ident) => ident.sym == "eval",
                    ast::Expr::Paren(paren) => is_eval(&paren.expr),
                    _ => false,
                }
            }
            if matches!(&call.callee, ast::Callee::Expr(expr) if is_eval(expr)) {
                self.0 = true;
            } else if !self.0 {
                call.visit_children_with(self);
            }
        }

        // These calls execute in their own function environment. Their eval
        // cannot introduce a binding into the block being considered here.
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
    }
    let mut direct_eval = DirectEval(false);
    block.visit_with(&mut direct_eval);
    direct_eval.0
}

fn exec_block_scope(ctx: &Ctx, block: &ast::BlockStmt, env_idx: usize) -> Flow {
    if !block_needs_environment(ctx, block) {
        return exec_stmts(ctx, &block.stmts, env_idx);
    }
    let mut names = Vec::new();
    lexical_names(&block.stmts, &mut names);
    let child = env::env_new_block(root_get(env_idx), &names);
    let child_idx = root_push(child);
    hoist_declarations(ctx, &block.stmts, child_idx, true);
    let flow = exec_stmts(ctx, &block.stmts, child_idx);
    roots_truncate(child_idx);
    flow
}

pub(crate) fn exec_stmt(ctx: &Ctx, stmt: &ast::Stmt, env_idx: usize) -> Flow {
    // #7803: statement-granularity safepoint, for the same reason `eval_expr`
    // has one. A loop whose body is a single statement with no sub-expression
    // that allocates would otherwise still offer nothing.
    super::interp_safepoint();
    use ast::Stmt::*;
    match stmt {
        Expr(e) => {
            let _ = eval_expr(ctx, &e.expr, env_idx);
            Flow::Normal
        }
        Decl(decl) => exec_decl(ctx, decl, env_idx),
        Block(b) => exec_block_scope(ctx, b, env_idx),
        Empty(_) => Flow::Normal,
        Debugger(_) => Flow::Normal,
        Return(r) => {
            let value = match &r.arg {
                Some(e) => eval_expr(ctx, e, env_idx),
                None => bridge::undefined(),
            };
            root_set(ctx.ret_idx, value);
            Flow::Return
        }
        If(i) => {
            let test = eval_expr(ctx, &i.test, env_idx);
            if bridge::truthy(test) {
                exec_stmt(ctx, &i.cons, env_idx)
            } else if let Some(alt) = &i.alt {
                exec_stmt(ctx, alt, env_idx)
            } else {
                Flow::Normal
            }
        }
        Throw(t) => {
            let value = eval_expr(ctx, &t.arg, env_idx);
            // interpreted program throw: counted with dynamic code
            crate::exception::throw_program_value(value)
        }
        While(w) => exec_while(ctx, w, env_idx, None),
        DoWhile(w) => exec_do_while(ctx, w, env_idx, None),
        For(f) => exec_for(ctx, f, env_idx, None),
        ForIn(f) => exec_for_in(ctx, f, env_idx, None),
        ForOf(f) => exec_for_of(ctx, f, env_idx, None),
        Switch(sw) => exec_switch(ctx, sw, env_idx),
        Break(b) => Flow::Break(b.label.as_ref().map(|l| l.sym.to_string())),
        Continue(c) => Flow::Continue(c.label.as_ref().map(|l| l.sym.to_string())),
        Labeled(l) => exec_labeled(ctx, l, env_idx),
        Try(t) => exec_try(ctx, t, env_idx),
        With(w) => exec_with(ctx, w, env_idx),
    }
}

fn exec_with(ctx: &Ctx, w: &ast::WithStmt, env_idx: usize) -> Flow {
    let object = eval_expr(ctx, &w.obj, env_idx);
    if bridge::is_nullish(object) {
        bridge::throw_type_error("Cannot convert undefined or null to object");
    }
    let object_idx = root_push(crate::object::alloc::js_object_coerce(object));
    let with_env = env::env_new_with(root_get(env_idx), root_get(object_idx));
    let with_idx = root_push(with_env);
    let flow = exec_stmt(ctx, &w.body, with_idx);
    roots_truncate(object_idx);
    flow
}

fn exec_decl(ctx: &Ctx, decl: &ast::Decl, env_idx: usize) -> Flow {
    match decl {
        ast::Decl::Var(v) => {
            exec_var_decl(ctx, v, env_idx);
            Flow::Normal
        }
        // Handled by `hoist_declarations` before the statement list runs.
        ast::Decl::Fn(_) => Flow::Normal,
        ast::Decl::Class(c) => {
            let name: &str = &c.ident.sym;
            let value = class::eval_class(ctx, &c.class, Some(name), name, env_idx);
            env::define(root_get(env_idx), name, value);
            Flow::Normal
        }
        ast::Decl::Using(_) => throw_unsupported("using declaration"),
        // TS-only declaration forms can't appear (`.cjs` parse), but keep the
        // diagnostic for safety.
        _ => throw_unsupported("TypeScript declaration in runtime-generated code"),
    }
}

fn exec_var_decl(ctx: &Ctx, v: &ast::VarDecl, env_idx: usize) {
    let is_var = v.kind == ast::VarDeclKind::Var;
    for d in &v.decls {
        if is_var && d.init.is_none() {
            // `var x;` re-declaration must NOT reset an existing value — the
            // binding already exists undefined via function-entry hoisting.
            continue;
        }
        let value = match &d.init {
            Some(e) => match &d.name {
                ast::Pat::Ident(name) => eval_named(ctx, e, &name.id.sym, env_idx),
                _ => eval_expr(ctx, e, env_idx),
            },
            None => bridge::undefined(),
        };
        // `var` writes the FUNCTION-scope hoisted binding (assign through
        // the chain); let/const declare in the current block scope.
        bind_pattern(ctx, &d.name, value, env_idx, !is_var);
    }
}

fn bind_name(ctx: &Ctx, name: &str, value: f64, env_idx: usize, declare: bool) {
    if declare {
        env::define(root_get(env_idx), name, value);
    } else {
        assign_name(ctx, name, value, env_idx);
    }
}

/// Bind `pat = value` into `env_idx`. `declare` distinguishes declaration
/// (define in this scope) from destructuring assignment (assign through the
/// chain).
pub(crate) fn bind_pattern(ctx: &Ctx, pat: &ast::Pat, value: f64, env_idx: usize, declare: bool) {
    match pat {
        ast::Pat::Ident(b) => bind_name(ctx, &b.id.sym, value, env_idx, declare),
        ast::Pat::Assign(a) => {
            let value = if bridge::is_undefined(value) {
                match a.left.as_ref() {
                    ast::Pat::Ident(name) => eval_named(ctx, &a.right, &name.id.sym, env_idx),
                    _ => eval_expr(ctx, &a.right, env_idx),
                }
            } else {
                value
            };
            bind_pattern(ctx, &a.left, value, env_idx, declare);
        }
        ast::Pat::Object(o) => bind_object(ctx, o, value, env_idx, declare),
        ast::Pat::Array(a) => bind_array(ctx, a, value, env_idx, declare),
        ast::Pat::Rest(_) => throw_unsupported("rest pattern"),
        // Destructuring-assignment member target: `[a.x] = arr`.
        ast::Pat::Expr(e) => super::target::assign_to_expr(ctx, e, value, env_idx),
        ast::Pat::Invalid(_) => throw_unsupported("invalid pattern"),
    }
}

pub(super) fn bind_object(
    ctx: &Ctx,
    pattern: &ast::ObjectPat,
    value: f64,
    env_idx: usize,
    declare: bool,
) {
    if bridge::is_nullish(value) {
        let value = if bridge::is_undefined(value) {
            "undefined"
        } else {
            "null"
        };
        bridge::throw_type_error(&match pattern.props.first() {
            Some(ast::ObjectPatProp::Assign(prop)) => format!(
                "Cannot destructure property '{}' of '{value}' as it is {value}.",
                prop.key.id.sym
            ),
            _ => format!("Cannot destructure '{value}' as it is {value}."),
        });
    }
    let src_idx = root_push(value);
    let has_rest = matches!(pattern.props.last(), Some(ast::ObjectPatProp::Rest(_)));
    let taken_idx = has_rest.then(|| root_push(bridge::array_new()));
    for prop in &pattern.props {
        let base = roots_len();
        match prop {
            ast::ObjectPatProp::KeyValue(kv) => {
                let key_idx = root_push(property_key(ctx, &kv.key, env_idx));
                if let Some(taken_idx) = taken_idx {
                    bridge::array_push_rooted(taken_idx, root_get(key_idx));
                }
                let sub = bridge::get_index(root_get(src_idx), root_get(key_idx));
                bind_pattern(ctx, &kv.value, sub, env_idx, declare);
            }
            ast::ObjectPatProp::Assign(a) => {
                let name: &str = &a.key.id.sym;
                if let Some(taken_idx) = taken_idx {
                    bridge::array_push_rooted(taken_idx, bridge::make_string(name));
                }
                let mut sub = bridge::get_member(root_get(src_idx), name);
                if bridge::is_undefined(sub)
                    && let Some(default) = &a.value
                {
                    sub = eval_named(ctx, default, name, env_idx);
                }
                bind_name(ctx, name, sub, env_idx, declare);
            }
            ast::ObjectPatProp::Rest(rest) => {
                let taken = taken_idx.map_or_else(bridge::undefined, root_get);
                let object = crate::object::js_object_rest(
                    root_get(src_idx),
                    crate::value::js_nanbox_get_pointer(taken) as *const _,
                );
                let object = crate::value::js_nanbox_pointer(object as i64);
                bind_pattern(ctx, &rest.arg, object, env_idx, declare);
            }
        }
        roots_truncate(base);
    }
    roots_truncate(src_idx);
}

pub(super) fn bind_array(
    ctx: &Ctx,
    pattern: &ast::ArrayPat,
    value: f64,
    env_idx: usize,
    declare: bool,
) {
    let has_rest = matches!(pattern.elems.last(), Some(Some(ast::Pat::Rest(_))));
    let values = if has_rest {
        iterate::values(value)
    } else {
        iterate::first_values(value, pattern.elems.len())
    };
    let src_idx = root_push(values);
    for (i, elem) in pattern.elems.iter().enumerate() {
        match elem {
            None => {}
            Some(ast::Pat::Rest(rest)) => {
                let rest_idx = root_push(bridge::array_new());
                for index in i as u32..bridge::array_length(root_get(src_idx)) {
                    let value = bridge::array_get(root_get(src_idx), index);
                    bridge::array_push_rooted(rest_idx, value);
                }
                bind_pattern(ctx, &rest.arg, root_get(rest_idx), env_idx, declare);
            }
            Some(p) => {
                let index = bridge::make_number(i as f64);
                let sub = bridge::get_index(root_get(src_idx), index);
                bind_pattern(ctx, p, sub, env_idx, declare);
            }
        }
    }
    roots_truncate(src_idx);
}

// ── loops ──────────────────────────────────────────────────────────────────

/// Shared break/continue handling. Returns `Some(flow)` when the loop must
/// terminate with `flow`, `None` to continue iterating.
fn loop_flow(flow: Flow, label: Option<&str>) -> Option<Flow> {
    match flow {
        Flow::Normal => None,
        Flow::Continue(None) => None,
        Flow::Continue(Some(l)) if Some(l.as_str()) == label => None,
        Flow::Break(None) => Some(Flow::Normal),
        Flow::Break(Some(l)) if Some(l.as_str()) == label => Some(Flow::Normal),
        other => Some(other),
    }
}

fn exec_while(ctx: &Ctx, w: &ast::WhileStmt, env_idx: usize, label: Option<&str>) -> Flow {
    loop {
        let test = eval_expr(ctx, &w.test, env_idx);
        if !bridge::truthy(test) {
            return Flow::Normal;
        }
        if let Some(flow) = loop_flow(exec_stmt(ctx, &w.body, env_idx), label) {
            return flow;
        }
    }
}

fn exec_do_while(ctx: &Ctx, w: &ast::DoWhileStmt, env_idx: usize, label: Option<&str>) -> Flow {
    loop {
        if let Some(flow) = loop_flow(exec_stmt(ctx, &w.body, env_idx), label) {
            return flow;
        }
        let test = eval_expr(ctx, &w.test, env_idx);
        if !bridge::truthy(test) {
            return Flow::Normal;
        }
    }
}

fn exec_for(ctx: &Ctx, f: &ast::ForStmt, env_idx: usize, label: Option<&str>) -> Flow {
    let mut names = Vec::new();
    let mut copies = false;
    if let Some(ast::VarDeclOrExpr::VarDecl(v)) = &f.init {
        let_names(v, &mut names);
        // Each iteration has its own `let` bindings. One scope for all is the
        // same to a loop that makes nothing that could keep them.
        copies = v.kind == ast::VarDeclKind::Let && ctx.makes_closures && {
            let mut mentions = Mentions::default();
            f.visit_with(&mut mentions);
            mentions.closures || mentions.eval
        };
    }
    let loop_env_idx = root_push(env::env_new_block(root_get(env_idx), &names));
    let next_scope = || {
        if copies {
            let next = env::env_copy(root_get(loop_env_idx), &names);
            root_set(loop_env_idx, next);
        }
    };
    match &f.init {
        Some(ast::VarDeclOrExpr::VarDecl(v)) => exec_var_decl(ctx, v, loop_env_idx),
        Some(ast::VarDeclOrExpr::Expr(e)) => {
            let _ = eval_expr(ctx, e, loop_env_idx);
        }
        None => {}
    }
    next_scope();
    let flow = loop {
        if let Some(test) = &f.test {
            let t = eval_expr(ctx, test, loop_env_idx);
            if !bridge::truthy(t) {
                break Flow::Normal;
            }
        }
        if let Some(flow) = loop_flow(exec_stmt(ctx, &f.body, loop_env_idx), label) {
            break flow;
        }
        next_scope();
        if let Some(update) = &f.update {
            let _ = eval_expr(ctx, update, loop_env_idx);
        }
    };
    roots_truncate(loop_env_idx);
    flow
}

fn bind_for_head(ctx: &Ctx, head: &ast::ForHead, value: f64, env_idx: usize) {
    match head {
        ast::ForHead::VarDecl(v) => {
            let Some(d) = v.decls.first() else {
                return;
            };
            // `var` writes the hoisted binding of the function.
            let declare = v.kind != ast::VarDeclKind::Var;
            bind_pattern(ctx, &d.name, value, env_idx, declare);
        }
        ast::ForHead::Pat(p) => bind_pattern(ctx, p, value, env_idx, false),
        ast::ForHead::UsingDecl(_) => throw_unsupported("using declaration in for head"),
    }
}

/// The names a loop head declares with `let` or `const`.
fn head_names(head: &ast::ForHead) -> Vec<LexicalName<'_>> {
    let mut names = Vec::new();
    if let ast::ForHead::VarDecl(v) = head {
        let_names(v, &mut names);
    }
    names
}

/// What a loop walks. The names of its head are already declared there, and
/// uninitialized.
fn eval_for_right(ctx: &Ctx, right: &ast::Expr, names: &[LexicalName<'_>], env_idx: usize) -> f64 {
    let sees_no_name =
        matches!(right, ast::Expr::Ident(ident) if names.iter().all(|name| ident.sym != name.name));
    if names.is_empty() || sees_no_name {
        return eval_expr(ctx, right, env_idx);
    }
    let head_env_idx = root_push(env::env_new_block(root_get(env_idx), names));
    let value = eval_expr(ctx, right, head_env_idx);
    roots_truncate(head_env_idx);
    value
}

fn exec_for_in(ctx: &Ctx, f: &ast::ForInStmt, env_idx: usize, label: Option<&str>) -> Flow {
    let names = head_names(&f.left);
    let obj = eval_for_right(ctx, &f.right, &names, env_idx);
    if bridge::is_nullish(obj) {
        return Flow::Normal;
    }
    let keys = bridge::for_in_keys(obj);
    let keys_idx = root_push(keys);
    let len = bridge::array_length(root_get(keys_idx));
    let mut flow = Flow::Normal;
    for i in 0..len {
        let key = bridge::array_get(root_get(keys_idx), i);
        let iter_env = env::env_new_block(root_get(env_idx), &names);
        let iter_env_idx = root_push(iter_env);
        bind_for_head(ctx, &f.left, key, iter_env_idx);
        let body_flow = exec_stmt(ctx, &f.body, iter_env_idx);
        roots_truncate(iter_env_idx);
        if let Some(f) = loop_flow(body_flow, label) {
            flow = f;
            break;
        }
    }
    roots_truncate(keys_idx);
    flow
}

fn exec_for_of(ctx: &Ctx, f: &ast::ForOfStmt, env_idx: usize, label: Option<&str>) -> Flow {
    if f.is_await {
        throw_unsupported("for await");
    }
    let names = head_names(&f.left);
    let iterable = eval_for_right(ctx, &f.right, &names, env_idx);
    iterate::for_each(iterable, |value| {
        let value_idx = root_push(value);
        let iter_env_idx = root_push(env::env_new_block(root_get(env_idx), &names));
        bind_for_head(ctx, &f.left, root_get(value_idx), iter_env_idx);
        let body_flow = exec_stmt(ctx, &f.body, iter_env_idx);
        roots_truncate(value_idx);
        loop_flow(body_flow, label)
    })
}

fn exec_labeled(ctx: &Ctx, l: &ast::LabeledStmt, env_idx: usize) -> Flow {
    let label: String = l.label.sym.to_string();
    let flow = match l.body.as_ref() {
        ast::Stmt::While(w) => exec_while(ctx, w, env_idx, Some(&label)),
        ast::Stmt::DoWhile(w) => exec_do_while(ctx, w, env_idx, Some(&label)),
        ast::Stmt::For(f) => exec_for(ctx, f, env_idx, Some(&label)),
        ast::Stmt::ForIn(f) => exec_for_in(ctx, f, env_idx, Some(&label)),
        ast::Stmt::ForOf(f) => exec_for_of(ctx, f, env_idx, Some(&label)),
        other => exec_stmt(ctx, other, env_idx),
    };
    match flow {
        Flow::Break(Some(l2)) if l2 == label => Flow::Normal,
        other => other,
    }
}

fn exec_switch(ctx: &Ctx, sw: &ast::SwitchStmt, env_idx: usize) -> Flow {
    let disc = eval_expr(ctx, &sw.discriminant, env_idx);
    let disc_idx = root_push(disc);
    // The case list shares one block scope (spec: a single lexical env).
    let mut names = Vec::new();
    for case in &sw.cases {
        lexical_names(&case.cons, &mut names);
    }
    let case_env = env::env_new_block(root_get(env_idx), &names);
    let case_env_idx = root_push(case_env);
    for case in &sw.cases {
        hoist_declarations(ctx, &case.cons, case_env_idx, true);
    }

    let mut start: Option<usize> = None;
    for (i, case) in sw.cases.iter().enumerate() {
        if let Some(test) = &case.test {
            let t = eval_expr(ctx, test, case_env_idx);
            if bridge::strict_equals(root_get(disc_idx), t) {
                start = Some(i);
                break;
            }
        }
    }
    if start.is_none() {
        start = sw.cases.iter().position(|c| c.test.is_none());
    }
    let mut flow = Flow::Normal;
    if let Some(start) = start {
        'cases: for case in &sw.cases[start..] {
            match exec_stmts(ctx, &case.cons, case_env_idx) {
                Flow::Normal => {}
                Flow::Break(None) => {
                    flow = Flow::Normal;
                    break 'cases;
                }
                other => {
                    flow = other;
                    break 'cases;
                }
            }
        }
    }
    roots_truncate(disc_idx);
    flow
}

// ── try/catch/finally ──────────────────────────────────────────────────────

/// Interpreted `try`: the protected region runs under a runtime trap (the
/// landing-pad shim), the same idiom as the microtask pump
/// (`promise/microtasks.rs`). When a throw lands, the interpreter's rooted
/// stack and call depth are put back to the `try`'s entry state first.
///
/// Structure: the try+catch pair runs under `exec_try_catch`; when a
/// finalizer exists, a SECOND outer trap wraps that whole pair so `finally`
/// runs on every exit path — including a throw out of the CATCH body, which
/// a single-trap shape would miss.
fn exec_try(ctx: &Ctx, t: &ast::TryStmt, env_idx: usize) -> Flow {
    let Some(finalizer) = &t.finalizer else {
        return exec_try_catch(ctx, t, env_idx);
    };
    // Runs under the trap shim (`exception::trap`). Both continuations below run
    // after the trap returned, so a throw out of the finalizer (or the
    // rethrow) targets the enclosing handler.
    let saved = super::interp_savepoint();
    let outcome = crate::exception::trap(|| exec_try_catch(ctx, t, env_idx));
    if outcome.is_none() {
        super::interp_restore(saved);
    }
    match outcome {
        Some(flow) => match exec_block_scope(ctx, finalizer, env_idx) {
            Flow::Normal => flow,
            // An abrupt finalizer completion replaces the try/catch result.
            abrupt => abrupt,
        },
        None => {
            // try (or catch) threw. Run the finalizer, then rethrow — unless the
            // finalizer itself completes abruptly, which swallows the exception
            // (spec Completion-record semantics).
            let exc = crate::exception::pending_exception();
            crate::exception::js_clear_exception();
            let scope = crate::gc::RuntimeHandleScope::new();
            let caught = exc.root(&scope);
            let exc_idx = root_push(caught.value());
            match exec_block_scope(ctx, finalizer, env_idx) {
                Flow::Normal => {
                    roots_truncate(exc_idx);
                    crate::exception::rethrow_caught(caught.caught())
                }
                abrupt => {
                    roots_truncate(exc_idx);
                    abrupt
                }
            }
        }
    }
}

/// The try-block + catch-handler pair (no finalizer handling).
#[inline(never)]
fn exec_try_catch(ctx: &Ctx, t: &ast::TryStmt, env_idx: usize) -> Flow {
    // Runs under the trap shim (`exception::trap`); the catch handler runs after
    // the trap returned, so its own throws target the enclosing handler.
    let saved = super::interp_savepoint();
    let outcome = crate::exception::trap(|| protected_block(ctx, t, env_idx));
    if let Some(flow) = outcome {
        return flow;
    }
    // A throw from the try block landed in the trampoline. The pending
    // exception is live (in the rooted TLS slot); put the rooted stack + call
    // depth back to this try's entry state.
    super::interp_restore(saved);
    let exc = crate::exception::pending_exception();
    crate::exception::js_clear_exception();

    let Some(handler) = &t.handler else {
        // No catch: let the outer trap (the finalizer wrapper — `try {} finally {}`
        // is the only parse without either) or the caller's trap take it.
        crate::exception::rethrow_caught(exc)
    };
    let exc_idx = root_push(exc.value());
    let mut names = Vec::new();
    if let Some(param) = &handler.param {
        pattern_names(param, &mut names);
    }
    let catch_env = env::env_new_block(root_get(env_idx), &names);
    let catch_env_idx = root_push(catch_env);
    if let Some(param) = &handler.param {
        bind_pattern(ctx, param, root_get(exc_idx), catch_env_idx, true);
    }
    let flow = exec_block_scope(ctx, &handler.body, catch_env_idx);
    roots_truncate(exc_idx);
    flow
}

#[inline(never)]
fn protected_block(ctx: &Ctx, t: &ast::TryStmt, env_idx: usize) -> Flow {
    exec_block_scope(ctx, &t.block, env_idx)
}
