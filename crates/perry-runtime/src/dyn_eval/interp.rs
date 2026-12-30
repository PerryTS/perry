//! Statement interpreter + call machinery for #6559.
//!
//! Supported statement subset (everything the ajv / fast-json-stringify /
//! find-my-way / zod code generators emit):
//! var/let/const (incl. destructuring + defaults), expression statements,
//! if/else, for / for-of / for-in, while, do-while, switch, break/continue
//! (with labels), labeled statements, return, throw, try/catch/finally,
//! blocks, function declarations (hoisted per scope), empty statements.
//! Unsupported statements throw the #6559 diagnostic TypeError naming the
//! construct (see `bridge::throw_unsupported`).

use std::collections::HashSet;

use perry_parser::swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::bridge::{self, throw_unsupported};
use super::expr::eval_expr;
use super::{
    InterpBody, InterpFn, Prologue, call_depth_enter, call_depth_leave, env, root_get, root_push,
    root_set, roots_len, roots_truncate,
};

/// Per-invocation context threaded through the walkers. Values live in the
/// rooted stack; the context only carries indices (GC-move-proof).
pub(crate) struct Ctx {
    /// Root index of the frame's `this`.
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
fn fn_id_for_node(ctx: &Ctx, addr: usize, build: impl FnOnce() -> InterpFn) -> f64 {
    super::function_owner::node_fn_id(ctx.owner_fn, addr, build)
}

// ── construction ───────────────────────────────────────────────────────────

pub(crate) fn build_interp_fn(
    params: Vec<ast::Pat>,
    body: InterpBody,
    inherited_strict: bool,
) -> InterpFn {
    let mut hoisted_vars = Vec::new();
    if let InterpBody::Block(stmts) = &body {
        collect_var_names(stmts, &mut hoisted_vars);
    }
    let strict = inherited_strict
        || matches!(&body, InterpBody::Block(stmts) if has_use_strict_directive(stmts));
    let prologue = prepare_prologue(&params, &body, &hoisted_vars);
    InterpFn {
        params,
        body,
        hoisted_vars,
        strict,
        node_functions: Default::default(),
        prologue,
    }
}

fn prepare_prologue(params: &[ast::Pat], body: &InterpBody, vars: &[String]) -> Prologue {
    /// The two names whose mere presence decides what a call must set up.
    #[derive(Default)]
    struct Mentions {
        arguments: bool,
        eval: bool,
    }
    impl Visit for Mentions {
        fn visit_ident(&mut self, ident: &ast::Ident) {
            self.arguments |= ident.sym == "arguments";
            self.eval |= ident.sym == "eval";
        }
    }
    let mut mentions = Mentions::default();
    params.visit_with(&mut mentions);
    match body {
        InterpBody::Block(stmts) => stmts.visit_with(&mut mentions),
        InterpBody::Expr(expr) => expr.visit_with(&mut mentions),
    }
    let plain: Option<Vec<String>> = params
        .iter()
        .map(|param| match param {
            ast::Pat::Ident(name) => Some(name.id.sym.to_string()),
            _ => None,
        })
        .collect();
    let names = plain.map(|params| {
        let mut names: Vec<(String, Option<usize>)> = Vec::new();
        for (index, name) in params.into_iter().enumerate() {
            // Of two parameters with one name, the last gives the value.
            match names.iter_mut().find(|(known, _)| *known == name) {
                Some((_, from)) => *from = Some(index),
                None => names.push((name, Some(index))),
            }
        }
        let mut known: HashSet<String> = names.iter().map(|(name, _)| name.clone()).collect();
        for name in vars {
            if known.insert(name.clone()) {
                names.push((name.clone(), None));
            }
        }
        names
    });
    Prologue {
        reads_arguments: mentions.arguments || mentions.eval,
        may_eval: mentions.eval,
        names,
    }
}

pub(crate) fn has_use_strict_directive(stmts: &[ast::Stmt]) -> bool {
    stmts
        .iter()
        .take_while(|stmt| {
            matches!(stmt, ast::Stmt::Expr(expr) if matches!(expr.expr.as_ref(), ast::Expr::Lit(ast::Lit::Str(_))))
        })
        .any(|stmt| {
            matches!(stmt, ast::Stmt::Expr(expr) if matches!(expr.expr.as_ref(), ast::Expr::Lit(ast::Lit::Str(value)) if value.value.to_string_lossy() == "use strict"))
        })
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

/// `var` hoisting prepass: collect `var` names declared anywhere in the
/// function body (excluding nested function bodies), plus for/for-in/for-of
/// heads. They are pre-bound `undefined` in the function scope at call entry
/// — ajv re-`var`s the same name in sibling blocks and reads it across them.
fn collect_var_names(stmts: &[ast::Stmt], out: &mut Vec<String>) {
    for s in stmts {
        collect_var_names_stmt(s, out);
    }
}

fn collect_var_names_stmt(stmt: &ast::Stmt, out: &mut Vec<String>) {
    use ast::Stmt::*;
    match stmt {
        Decl(ast::Decl::Var(v)) if v.kind == ast::VarDeclKind::Var => {
            for d in &v.decls {
                collect_pat_names(&d.name, out);
            }
        }
        Block(b) => collect_var_names(&b.stmts, out),
        If(i) => {
            collect_var_names_stmt(&i.cons, out);
            if let Some(alt) = &i.alt {
                collect_var_names_stmt(alt, out);
            }
        }
        For(f) => {
            if let Some(ast::VarDeclOrExpr::VarDecl(v)) = &f.init
                && v.kind == ast::VarDeclKind::Var
            {
                for d in &v.decls {
                    collect_pat_names(&d.name, out);
                }
            }
            collect_var_names_stmt(&f.body, out);
        }
        ForIn(f) => {
            if let ast::ForHead::VarDecl(v) = &f.left
                && v.kind == ast::VarDeclKind::Var
            {
                for d in &v.decls {
                    collect_pat_names(&d.name, out);
                }
            }
            collect_var_names_stmt(&f.body, out);
        }
        ForOf(f) => {
            if let ast::ForHead::VarDecl(v) = &f.left
                && v.kind == ast::VarDeclKind::Var
            {
                for d in &v.decls {
                    collect_pat_names(&d.name, out);
                }
            }
            collect_var_names_stmt(&f.body, out);
        }
        While(w) => collect_var_names_stmt(&w.body, out),
        DoWhile(w) => collect_var_names_stmt(&w.body, out),
        With(w) => collect_var_names_stmt(&w.body, out),
        Labeled(l) => collect_var_names_stmt(&l.body, out),
        Switch(sw) => {
            for case in &sw.cases {
                collect_var_names(&case.cons, out);
            }
        }
        Try(t) => {
            collect_var_names(&t.block.stmts, out);
            if let Some(h) = &t.handler {
                collect_var_names(&h.body.stmts, out);
            }
            if let Some(f) = &t.finalizer {
                collect_var_names(&f.stmts, out);
            }
        }
        _ => {}
    }
}

fn collect_pat_names(pat: &ast::Pat, out: &mut Vec<String>) {
    match pat {
        ast::Pat::Ident(b) => out.push(b.id.sym.to_string()),
        ast::Pat::Assign(a) => collect_pat_names(&a.left, out),
        ast::Pat::Array(a) => {
            for p in a.elems.iter().flatten() {
                collect_pat_names(p, out);
            }
        }
        ast::Pat::Object(o) => {
            for prop in &o.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(kv) => collect_pat_names(&kv.value, out),
                    ast::ObjectPatProp::Assign(a) => out.push(a.key.id.sym.to_string()),
                    ast::ObjectPatProp::Rest(r) => collect_pat_names(&r.arg, out),
                }
            }
        }
        _ => {}
    }
}

// ── closures & the native thunk ────────────────────────────────────────────

/// Sentinel capture value for "no lexical this — read the dynamic receiver".
const NO_LEXICAL_THIS: u64 = crate::value::TAG_HOLE;

/// Allocate the first-class runtime closure for an interpreted function.
/// Captures: [0] collecting parsed-function cell, [1] defining environment (traced pointer),
/// [2] lexical `this` for arrows (or the hole sentinel), [3] target global,
/// [4] intrinsic-global fallback, [5] string code generation policy,
/// [6] WebAssembly code generation policy.
pub(crate) fn alloc_interp_closure(
    fn_id: f64,
    def_env: f64,
    lexical_this: Option<f64>,
    global: f64,
    intrinsics: f64,
    strings_allowed: bool,
    wasm_allowed: bool,
) -> f64 {
    // Root the prepared cell across environment and closure allocations.
    let _prepared =
        super::function_owner::pin_function(fn_id).expect("registered interpreted function");
    ensure_thunk_registered();
    let env_idx = root_push(def_env);
    let this_idx = root_push(lexical_this.unwrap_or(f64::from_bits(NO_LEXICAL_THIS)));
    let global_idx = root_push(global);
    let intrinsics_idx = root_push(intrinsics);
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(unwind_in_tests interp_thunk, 1; with_rest(0)),
        7,
    );
    if closure.is_null() {
        roots_truncate(env_idx);
        bridge::throw_range_error("out of memory allocating dynamic function");
    }
    crate::closure::js_closure_set_capture_f64(closure, 0, fn_id);
    crate::closure::js_closure_set_capture_bits(closure, 1, root_get(env_idx).to_bits());
    crate::closure::js_closure_set_capture_bits(closure, 2, root_get(this_idx).to_bits());
    crate::closure::js_closure_set_capture_bits(closure, 3, root_get(global_idx).to_bits());
    crate::closure::js_closure_set_capture_bits(closure, 4, root_get(intrinsics_idx).to_bits());
    crate::closure::js_closure_set_capture_f64(closure, 5, strings_allowed as u8 as f64);
    crate::closure::js_closure_set_capture_f64(closure, 6, wasm_allowed as u8 as f64);
    // Record the capture layout + fire write barriers so the GC traces the
    // environment / lexical-this slots (they are heap pointers).
    unsafe {
        crate::closure::rebuild_closure_layout_and_barriers(closure, 7);
    }
    roots_truncate(env_idx);
    crate::value::js_nanbox_pointer(closure as i64)
}

fn ensure_thunk_registered() {
    crate::perry_thread_local! {
        static REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    REGISTERED.with(|registered| if registered.replace(true) {});
}

/// The single native entry every interpreted closure shares. Reads its
/// identity + environment from capture slots and runs the tree-walker.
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
    let fn_id = crate::closure::js_closure_get_capture_f64(closure, 0);
    let def_env = f64::from_bits(crate::closure::js_closure_get_capture_bits(closure, 1));
    let this_bits = crate::closure::js_closure_get_capture_bits(closure, 2);
    let is_arrow = this_bits != NO_LEXICAL_THIS;
    let this = if this_bits == NO_LEXICAL_THIS {
        this.as_f64()
    } else {
        f64::from_bits(this_bits)
    };
    let global = f64::from_bits(crate::closure::js_closure_get_capture_bits(closure, 3));
    let intrinsics = f64::from_bits(crate::closure::js_closure_get_capture_bits(closure, 4));
    let strings_allowed = crate::closure::js_closure_get_capture_f64(closure, 5) != 0.0;
    let wasm_allowed = crate::closure::js_closure_get_capture_f64(closure, 6) != 0.0;
    let raw_args =
        (raw_args.to_bits() & crate::value::POINTER_MASK) as *const crate::array::ArrayHeader;
    let args = if raw_args.is_null() {
        Vec::new()
    } else {
        (0..crate::array::js_array_length(raw_args))
            .map(|index| crate::array::js_array_get_f64(raw_args, index))
            .collect()
    };
    invoke_interp_fn(
        fn_id,
        def_env,
        this,
        EvalRealm {
            global,
            intrinsics,
            strings_allowed,
            wasm_allowed,
        },
        is_arrow,
        &args,
    )
}

/// The realm evaluated code runs in and what it may compile.
pub(crate) struct EvalRealm {
    pub(crate) global: f64,
    pub(crate) intrinsics: f64,
    pub(crate) strings_allowed: bool,
    pub(crate) wasm_allowed: bool,
}

/// Run one interpreted call: fresh scope chained to the defining env, params
/// bound (destructuring + defaults), vars hoisted, function declarations
/// hoisted, body executed. An interpreter entry (`interp_entry`): a throw
/// out of the call restores the interpreter's state before it propagates.
pub(crate) fn invoke_interp_fn(
    fn_id: f64,
    def_env: f64,
    this: f64,
    EvalRealm {
        global,
        intrinsics,
        strings_allowed,
        wasm_allowed,
    }: EvalRealm,
    is_arrow: bool,
    args: &[f64],
) -> f64 {
    super::interp_entry(|| {
        invoke_interp_fn_entered(
            fn_id,
            def_env,
            this,
            EvalRealm {
                global,
                intrinsics,
                strings_allowed,
                wasm_allowed,
            },
            is_arrow,
            args,
        )
    })
}

fn invoke_interp_fn_entered(
    fn_id: f64,
    def_env: f64,
    this: f64,
    EvalRealm {
        global,
        intrinsics,
        strings_allowed,
        wasm_allowed,
    }: EvalRealm,
    is_arrow: bool,
    args: &[f64],
) -> f64 {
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
    let this = if !fun.strict && bridge::is_nullish(this) {
        global
    } else {
        this
    };
    let base = roots_len();
    // Root the incoming this + every argument: default-value evaluation and
    // destructuring allocate, which can move any of them.
    let this_idx = root_push(this);
    let ret_idx = root_push(bridge::undefined());
    let global_idx = root_push(global);
    let intrinsics_idx = root_push(intrinsics);
    let def_env_idx = root_push(def_env);
    let arg_idxs = args.iter().copied().map(root_push).collect::<Vec<_>>();
    let nargs = fun.params.len().min(arg_idxs.len());
    let call_env = match &fun.prologue.names {
        Some(names) => env::env_new_call(
            root_get(def_env_idx),
            names.iter().map(|(name, from)| {
                let value = from.and_then(|index| arg_idxs.get(index));
                let value = value.map_or_else(bridge::undefined, |&idx| root_get(idx));
                (name.as_str(), value)
            }),
        ),
        None => env::env_new(root_get(def_env_idx)),
    };
    let env_idx = root_push(call_env);

    let names_arguments = |(name, from): &(String, Option<usize>)| {
        // A parameter of that name hides the object; a `var` of it does not.
        name == "arguments" && from.is_some()
    };
    let hidden = matches!(&fun.prologue.names, Some(names) if names.iter().any(names_arguments));
    if !is_arrow && fun.prologue.reads_arguments && !hidden {
        let arguments_idx = root_push(bridge::object_new());
        bridge::set_member(
            root_get(arguments_idx),
            "length",
            bridge::make_number(arg_idxs.len() as f64),
        );
        for (index, &arg_idx) in arg_idxs.iter().enumerate() {
            bridge::set_member(
                root_get(arguments_idx),
                &index.to_string(),
                root_get(arg_idx),
            );
        }
        env::define(root_get(env_idx), "arguments", root_get(arguments_idx));
    }

    let ctx = Ctx {
        this_idx,
        ret_idx,
        global_idx,
        intrinsics_idx,
        variable_env_idx: env_idx,
        strict: fun.strict,
        strings_allowed,
        wasm_allowed,
        owner_fn: fn_id,
        may_eval: fun.prologue.may_eval,
    };

    // Parameters. Plain names and `var`s are in the scope since its birth.
    let by_pattern = fun.prologue.names.is_none();
    let patterns = fun.params.iter().enumerate();
    for (i, pat) in patterns.filter(|_| by_pattern) {
        // #10424: `...rest` (always the last parameter) collects every argument
        // from its position on. `new Function('...a', body)` used to refuse it
        // while the constant-fold spelling of the same call compiled.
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
    for name in fun.hoisted_vars.iter().filter(|_| by_pattern) {
        env::ensure_var_binding(root_get(env_idx), name);
    }

    match &fun.body {
        InterpBody::Expr(e) => {
            let v = eval_expr(&ctx, e, env_idx);
            root_set(ret_idx, v);
        }
        InterpBody::Block(stmts) => {
            hoist_fn_decls(&ctx, stmts, env_idx, true);
            let _ = exec_stmts(&ctx, stmts, env_idx);
        }
    }

    let result = root_get(ret_idx);
    roots_truncate(base);
    call_depth_leave();
    result
}

/// Create the interpreted closure for a function expression / declaration /
/// arrow at its evaluation site.
pub(crate) fn make_function_value(
    ctx: &Ctx,
    params: Vec<ast::Pat>,
    body: InterpBody,
    is_arrow: bool,
    name: Option<String>,
    node_addr: usize,
    env_idx: usize,
) -> f64 {
    let fn_id = fn_id_for_node(ctx, node_addr, || build_interp_fn(params, body, ctx.strict));
    let _prepared = super::function_owner::pin_function(fn_id).expect("registered nested function");
    let lexical_this = if is_arrow {
        Some(root_get(ctx.this_idx))
    } else {
        None
    };
    if let Some(fn_name) = name.filter(|_| !is_arrow) {
        // Named function expression: its body sees its own name. Chain a
        // one-binding scope between the defining env and the body env.
        let name_env = env::env_new(root_get(env_idx));
        let name_env_idx = root_push(name_env);
        let closure = alloc_interp_closure(
            fn_id,
            root_get(name_env_idx),
            lexical_this,
            root_get(ctx.global_idx),
            root_get(ctx.intrinsics_idx),
            ctx.strings_allowed,
            ctx.wasm_allowed,
        );
        let closure_idx = root_push(closure);
        let closure_ptr = crate::value::js_nanbox_get_pointer(root_get(closure_idx))
            as *mut crate::closure::ClosureHeader;
        crate::object::set_bound_native_closure_name(closure_ptr, &fn_name);
        env::define(root_get(name_env_idx), &fn_name, root_get(closure_idx));
        let closure = root_get(closure_idx);
        roots_truncate(name_env_idx);
        closure
    } else {
        alloc_interp_closure(
            fn_id,
            root_get(env_idx),
            lexical_this,
            root_get(ctx.global_idx),
            root_get(ctx.intrinsics_idx),
            ctx.strings_allowed,
            ctx.wasm_allowed,
        )
    }
}

/// Hoist `function f(...) {}` declarations of a statement list into the
/// current scope (evaluated before any statement runs — ajv's serializers
/// call later-declared helpers).
fn hoist_fn_decls(ctx: &Ctx, stmts: &[ast::Stmt], env_idx: usize, declare: bool) {
    for stmt in stmts {
        if let ast::Stmt::Decl(ast::Decl::Fn(f)) = stmt {
            if f.function.is_generator || f.function.is_async {
                throw_unsupported("generator/async function declaration");
            }
            let name = f.ident.sym.to_string();
            let value = make_function_value(
                ctx,
                perry_parser::function_parameter_patterns(&f.function)
                    .map(std::borrow::Cow::into_owned)
                    .collect(),
                InterpBody::Block(
                    f.function
                        .body
                        .as_ref()
                        .map(|b| b.stmts.clone())
                        .unwrap_or_default(),
                ),
                false,
                Some(name.clone()),
                f.function.as_ref() as *const ast::Function as usize,
                env_idx,
            );
            let value_idx = root_push(value);
            if declare {
                env::define(root_get(env_idx), &name, root_get(value_idx));
            } else {
                env::assign(root_get(env_idx), &name, root_get(value_idx), ctx.strict);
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
    collect_var_names(stmts, &mut vars);
    crate::cold_sort::sort_by(&mut vars, |a, b| a.cmp(b));
    vars.dedup();
    for name in vars {
        if !env::is_bound(root_get(env_idx), &name) {
            env::assign(root_get(env_idx), &name, bridge::undefined(), ctx.strict);
        }
    }
    hoist_fn_decls(ctx, stmts, env_idx, false);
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

pub(crate) fn exec_direct_eval_stmts(
    ctx: &Ctx,
    stmts: &[ast::Stmt],
    lexical_env_idx: usize,
    variable_env_idx: usize,
) -> Flow {
    let mut vars = Vec::new();
    collect_var_names(stmts, &mut vars);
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
    hoist_fn_decls(ctx, stmts, lexical_env_idx, ctx.strict);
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
    let child = env::env_new(root_get(env_idx));
    let child_idx = root_push(child);
    hoist_fn_decls(ctx, &block.stmts, child_idx, true);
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
        // Handled by `hoist_fn_decls` before the statement list runs.
        ast::Decl::Fn(_) => Flow::Normal,
        ast::Decl::Class(_) => throw_unsupported("class declaration"),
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
            Some(e) => eval_expr(ctx, e, env_idx),
            None => bridge::undefined(),
        };
        // `var` writes the FUNCTION-scope hoisted binding (assign through
        // the chain); let/const declare in the current block scope.
        bind_pattern(ctx, &d.name, value, env_idx, !is_var);
    }
}

/// Bind `pat = value` into `env_idx`. `declare` distinguishes declaration
/// (define in this scope) from destructuring assignment (assign through the
/// chain).
pub(crate) fn bind_pattern(ctx: &Ctx, pat: &ast::Pat, value: f64, env_idx: usize, declare: bool) {
    match pat {
        ast::Pat::Ident(b) => {
            let name: &str = &b.id.sym;
            if declare {
                let value_idx = root_push(value);
                env::define(root_get(env_idx), name, root_get(value_idx));
                roots_truncate(value_idx);
            } else {
                env::assign(root_get(env_idx), name, value, ctx.strict);
            }
        }
        ast::Pat::Assign(a) => {
            let value = if bridge::is_undefined(value) {
                eval_expr(ctx, &a.right, env_idx)
            } else {
                value
            };
            bind_pattern(ctx, &a.left, value, env_idx, declare);
        }
        ast::Pat::Object(o) => {
            if bridge::is_nullish(value) {
                bridge::throw_type_error("Cannot destructure a nullish value");
            }
            let src_idx = root_push(value);
            for prop in &o.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(kv) => {
                        let sub = read_pat_key(ctx, &kv.key, src_idx, env_idx);
                        bind_pattern(ctx, &kv.value, sub, env_idx, declare);
                    }
                    ast::ObjectPatProp::Assign(a) => {
                        let name: &str = &a.key.id.sym;
                        let mut sub = bridge::get_member(root_get(src_idx), name);
                        if bridge::is_undefined(sub)
                            && let Some(default) = &a.value
                        {
                            sub = eval_expr(ctx, default, env_idx);
                        }
                        let sub_idx = root_push(sub);
                        if declare {
                            env::define(root_get(env_idx), name, root_get(sub_idx));
                        } else {
                            env::assign(root_get(env_idx), name, root_get(sub_idx), ctx.strict);
                        }
                        roots_truncate(sub_idx);
                    }
                    ast::ObjectPatProp::Rest(_) => {
                        throw_unsupported("object rest pattern ({...rest})")
                    }
                }
            }
            roots_truncate(src_idx);
        }
        ast::Pat::Array(a) => {
            if bridge::is_nullish(value) {
                bridge::throw_type_error("Cannot destructure a nullish value");
            }
            let src_idx = root_push(value);
            for (i, elem) in a.elems.iter().enumerate() {
                let Some(p) = elem else { continue };
                if let ast::Pat::Rest(_) = p {
                    throw_unsupported("array rest pattern ([...rest])");
                }
                let idx_key = bridge::make_number(i as f64);
                let sub = bridge::get_index(root_get(src_idx), idx_key);
                bind_pattern(ctx, p, sub, env_idx, declare);
            }
            roots_truncate(src_idx);
        }
        ast::Pat::Rest(_) => throw_unsupported("rest pattern"),
        ast::Pat::Expr(e) => {
            // Destructuring-assignment member target: `[a.x] = arr`.
            super::expr::assign_to_target_expr(ctx, e, value, env_idx);
        }
        ast::Pat::Invalid(_) => throw_unsupported("invalid pattern"),
    }
}

fn read_pat_key(ctx: &Ctx, key: &ast::PropName, src_idx: usize, env_idx: usize) -> f64 {
    match key {
        ast::PropName::Ident(i) => bridge::get_member(root_get(src_idx), &i.sym),
        ast::PropName::Str(s) => bridge::get_member(
            root_get(src_idx),
            &String::from_utf8_lossy(s.value.as_bytes()),
        ),
        ast::PropName::Num(n) => {
            let k = bridge::make_number(n.value);
            bridge::get_index(root_get(src_idx), k)
        }
        ast::PropName::Computed(c) => {
            let k = eval_expr(ctx, &c.expr, env_idx);
            bridge::get_index(root_get(src_idx), k)
        }
        ast::PropName::BigInt(_) => throw_unsupported("bigint property key in pattern"),
    }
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
    // One loop scope holds the init bindings (`for (let i0=0; …)`); the
    // generated code never closes over per-iteration bindings, so a single
    // scope matches observable behavior.
    let loop_env = env::env_new(root_get(env_idx));
    let loop_env_idx = root_push(loop_env);
    match &f.init {
        Some(ast::VarDeclOrExpr::VarDecl(v)) => exec_var_decl(ctx, v, loop_env_idx),
        Some(ast::VarDeclOrExpr::Expr(e)) => {
            let _ = eval_expr(ctx, e, loop_env_idx);
        }
        None => {}
    }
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
            bind_pattern(ctx, &d.name, value, env_idx, true);
        }
        ast::ForHead::Pat(p) => bind_pattern(ctx, p, value, env_idx, false),
        ast::ForHead::UsingDecl(_) => throw_unsupported("using declaration in for head"),
    }
}

fn exec_for_in(ctx: &Ctx, f: &ast::ForInStmt, env_idx: usize, label: Option<&str>) -> Flow {
    let obj = eval_expr(ctx, &f.right, env_idx);
    if bridge::is_nullish(obj) {
        return Flow::Normal;
    }
    let keys = bridge::for_in_keys(obj);
    let keys_idx = root_push(keys);
    let len = bridge::array_length(root_get(keys_idx));
    let mut flow = Flow::Normal;
    for i in 0..len {
        let key = bridge::array_get(root_get(keys_idx), i);
        let iter_env = env::env_new(root_get(env_idx));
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
    let iterable = eval_expr(ctx, &f.right, env_idx);
    let iter_idx = root_push(iterable);
    // Arrays and strings cover the generated-code corpus; other iterables
    // (Map/Set/generators) throw the diagnostic below so gaps surface.
    let value = root_get(iter_idx);
    if bridge::is_array_value(value) {
        let mut flow = Flow::Normal;
        let len = bridge::array_length(root_get(iter_idx));
        for i in 0..len {
            let elem = bridge::array_get(root_get(iter_idx), i);
            let iter_env = env::env_new(root_get(env_idx));
            let iter_env_idx = root_push(iter_env);
            bind_for_head(ctx, &f.left, elem, iter_env_idx);
            let body_flow = exec_stmt(ctx, &f.body, iter_env_idx);
            roots_truncate(iter_env_idx);
            if let Some(fl) = loop_flow(body_flow, label) {
                flow = fl;
                break;
            }
        }
        roots_truncate(iter_idx);
        return flow;
    }
    if let Some(s) = bridge::read_string(value) {
        let mut flow = Flow::Normal;
        for ch in s.chars() {
            let elem = bridge::make_string(&ch.to_string());
            let iter_env = env::env_new(root_get(env_idx));
            let iter_env_idx = root_push(iter_env);
            bind_for_head(ctx, &f.left, elem, iter_env_idx);
            let body_flow = exec_stmt(ctx, &f.body, iter_env_idx);
            roots_truncate(iter_env_idx);
            if let Some(fl) = loop_flow(body_flow, label) {
                flow = fl;
                break;
            }
        }
        roots_truncate(iter_idx);
        return flow;
    }
    roots_truncate(iter_idx);
    throw_unsupported("for-of over a non-array, non-string iterable")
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
    let case_env = env::env_new(root_get(env_idx));
    let case_env_idx = root_push(case_env);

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
    let catch_env = env::env_new(root_get(env_idx));
    let catch_env_idx = root_push(catch_env);
    if let Some(param) = &handler.param {
        bind_pattern(ctx, param, root_get(exc_idx), catch_env_idx, true);
    }
    hoist_fn_decls(ctx, &handler.body.stmts, catch_env_idx, true);
    let flow = exec_stmts(ctx, &handler.body.stmts, catch_env_idx);
    roots_truncate(exc_idx);
    flow
}

#[inline(never)]
fn protected_block(ctx: &Ctx, t: &ast::TryStmt, env_idx: usize) -> Flow {
    exec_block_scope(ctx, &t.block, env_idx)
}

// ── class expressions (#10661) ──────────────────────────────────────────────

/// `class [Name] { constructor(...) { ... } method(...) { ... } ... }` as a
/// standalone expression — the shape `generate-function` emits (mysql2's row
/// parsers: `return class TextRow { constructor(fields) {...} next(...) {...} }`).
///
/// **Supported subset, deliberately narrow** (matches what the schema/codegen
/// corpus behind #6559 actually emits, not general ES2022 class syntax):
///   * an optional `constructor`; missing one synthesizes an empty no-op
///     constructor, or with `extends` the default derived constructor, which
///     constructs the parent with this class as `new.target`;
///   * regular (non-getter/setter, non-generator/async) methods, instance or
///     `static`, keyed by identifier / string / numeric literal;
///   * a named class expression sees its own name inside its body, exactly
///     like a named function expression.
///
/// **Explicitly unsupported** (throws the #6559 diagnostic naming the
/// construct, same as every other out-of-subset form in this interpreter):
/// an explicit constructor in a derived class and `super.foo` (no `super`
/// machinery exists here), `extends null`, decorators, getters/setters,
/// generator/async methods, class fields (public or private), private methods, static blocks,
/// auto-accessors, TS index signatures, TS parameter properties, and
/// computed member keys.
///
/// **Why this is sugar, not a new mechanism.** The interpreter already
/// supports the ES5 pattern this desugars to — `function Foo(){}` plus
/// `Foo.prototype.bar = function(){}` plus `new Foo()` — because ordinary
/// property writes on an interpreted closure already land in its dynamic
/// expando table (ajv's `validate.errors = ...` already exercises that path),
/// and `new` on ANY closure (host or interpreted) already goes through
/// `js_new_function_construct`'s generic path, which specifically looks for a
/// `"prototype"` dynamic prop to link the new instance's `[[Prototype]]`
/// (`crates/perry-runtime/src/object/class_registry/construct.rs`). So this
/// function does nothing runtime-side that wasn't already reachable from
/// interpreted code — it just builds a constructor closure, a plain prototype
/// object, and wires them together the same way hand-written ES5 would.
/// Nothing new is added to `js_new_function_construct`, method dispatch, or
/// `instanceof` — an instance built this way is an ordinary object whose
/// `[[Prototype]]` happens to be the class's prototype object, found by the
/// same prototype-chain walk any plain object uses.
pub(crate) fn eval_class_expr(ctx: &Ctx, class_expr: &ast::ClassExpr, env_idx: usize) -> f64 {
    let class = class_expr.class.as_ref();
    if !class.decorators.is_empty() {
        throw_unsupported("class decorator");
    }

    let base = roots_len();

    // Named class expressions see their own name inside constructor AND
    // method bodies — same pattern `make_function_value` uses for named
    // function expressions: chain a one-binding scope, alloc the closure
    // over it, then backfill the binding once the closure value exists.
    let name = class_expr.ident.as_ref().map(|i| i.sym.to_string());
    let body_env_idx = if let Some(name) = &name {
        let name_env_idx = root_push(env::env_new(root_get(env_idx)));
        env::define_uninitialized(root_get(name_env_idx), name);
        name_env_idx
    } else {
        env_idx
    };

    let ctor_member = class.body.iter().find_map(|m| match m {
        ast::ClassMember::Constructor(c) => Some(c),
        _ => None,
    });
    let parent_idx = class
        .super_class
        .as_ref()
        .map(|heritage| eval_class_heritage(ctx, heritage, body_env_idx));
    if parent_idx.is_some() && ctor_member.is_some() {
        throw_unsupported("derived class constructor (`super(...)`)");
    }
    let ctor_fn_id = || match ctor_member {
        Some(c) => {
            let mut params = Vec::with_capacity(c.params.len());
            for p in &c.params {
                match p {
                    ast::ParamOrTsParamProp::Param(p) => params.push(p.pat.clone()),
                    ast::ParamOrTsParamProp::TsParamProp(_) => {
                        throw_unsupported("TypeScript parameter property in class constructor")
                    }
                }
            }
            let body =
                InterpBody::Block(c.body.as_ref().map(|b| b.stmts.clone()).unwrap_or_default());
            fn_id_for_node(ctx, c as *const ast::Constructor as usize, || {
                build_interp_fn(params, body, ctx.strict)
            })
        }
        None => {
            // No constructor written: synthesize an empty one. Keyed on the
            // `Class` node itself (there is no dedicated AST node for a
            // synthesized constructor) — only used as a cache key, stable
            // for the same reason every other node-address key here is:
            // the entry is scoped to the pinned parent AST and evicted
            // together with it.
            fn_id_for_node(ctx, class as *const ast::Class as usize, || {
                build_interp_fn(Vec::new(), InterpBody::Block(Vec::new()), ctx.strict)
            })
        }
    };

    let ctor_closure = match parent_idx {
        Some(_) => alloc_derived_default_ctor(),
        None => alloc_interp_closure(
            ctor_fn_id(),
            root_get(body_env_idx),
            None,
            root_get(ctx.global_idx),
            root_get(ctx.intrinsics_idx),
            ctx.strings_allowed,
            ctx.wasm_allowed,
        ),
    };
    let ctor_idx = root_push(ctor_closure);

    if let Some(name) = &name {
        let ctor_ptr = crate::value::js_nanbox_get_pointer(root_get(ctor_idx))
            as *mut crate::closure::ClosureHeader;
        crate::object::set_bound_native_closure_name(ctor_ptr, name);
        env::define(root_get(body_env_idx), name, root_get(ctor_idx));
    }

    let prototype = match parent_idx {
        Some(parent_idx) => {
            // Static members inherit: `MyUint8Array.BYTES_PER_ELEMENT`.
            crate::object::js_object_set_prototype_of(root_get(ctor_idx), root_get(parent_idx));
            let parent_proto = bridge::get_member(root_get(parent_idx), "prototype");
            let proto_bits = parent_proto.to_bits();
            if proto_bits != crate::value::TAG_NULL
                && !crate::value::JSValue::from_bits(proto_bits).is_pointer()
            {
                bridge::throw_type_error(&format!(
                    "Class extends value does not have valid prototype property {}",
                    crate::object::property_ops::value_display_string(parent_proto)
                ));
            }
            crate::object::js_object_create(parent_proto)
        }
        // Plain object, `Object.prototype`-rooted — same as any object literal.
        None => bridge::attach_intrinsic_prototype(
            bridge::object_new(),
            root_get(ctx.intrinsics_idx),
            "Object",
        ),
    };
    let proto_idx = root_push(prototype);
    let key = bridge::make_string("constructor");
    bridge::define_own_data(root_get(proto_idx), key, root_get(ctor_idx), true);

    for member in &class.body {
        match member {
            ast::ClassMember::Constructor(_) => {}
            ast::ClassMember::Method(m) => {
                if m.kind != ast::MethodKind::Method {
                    throw_unsupported("getter/setter in class body");
                }
                if m.function.is_generator || m.function.is_async {
                    throw_unsupported("generator/async method in class body");
                }
                let value = make_function_value(
                    ctx,
                    perry_parser::function_parameter_patterns(&m.function)
                        .map(std::borrow::Cow::into_owned)
                        .collect(),
                    InterpBody::Block(
                        m.function
                            .body
                            .as_ref()
                            .map(|b| b.stmts.clone())
                            .unwrap_or_default(),
                    ),
                    false,
                    None,
                    m.function.as_ref() as *const ast::Function as usize,
                    body_env_idx,
                );
                let target_idx = if m.is_static { ctor_idx } else { proto_idx };
                define_class_member(target_idx, &m.key, value);
            }
            ast::ClassMember::PrivateMethod(_) => throw_unsupported("private method (#field)"),
            ast::ClassMember::ClassProp(_) => throw_unsupported("class field"),
            ast::ClassMember::PrivateProp(_) => throw_unsupported("private class field (#field)"),
            ast::ClassMember::TsIndexSignature(_) => {
                throw_unsupported("TypeScript index signature in class body")
            }
            ast::ClassMember::Empty(_) => {}
            ast::ClassMember::StaticBlock(_) => throw_unsupported("static initialization block"),
            ast::ClassMember::AutoAccessor(_) => throw_unsupported("auto-accessor class member"),
        }
    }

    // Wire the two together last: `Ctor.prototype` is the own property
    // `js_new_function_construct` reads to link a `new`-built instance's
    // `[[Prototype]]` to `proto` instead of the closure's default prototype.
    let key = bridge::make_string("prototype");
    bridge::define_own_data(root_get(ctor_idx), key, root_get(proto_idx), false);

    let result = root_get(ctor_idx);
    roots_truncate(base);
    result
}

/// Evaluate `extends <heritage>` and root the parent constructor.
fn eval_class_heritage(ctx: &Ctx, heritage: &ast::Expr, env_idx: usize) -> usize {
    let parent = eval_expr(ctx, heritage, env_idx);
    if parent.to_bits() == crate::value::TAG_NULL {
        throw_unsupported("class expression extending null");
    }
    if !crate::object::property_ops::is_constructor_function(parent) {
        bridge::throw_type_error(&format!(
            "Class extends value {} is not a constructor or null",
            crate::object::property_ops::value_display_string(parent)
        ));
    }
    root_push(parent)
}

/// The default derived constructor, `constructor(...args) { super(...args); }`.
/// It captures nothing: the parent is its own `[[Prototype]]` when it runs.
fn alloc_derived_default_ctor() -> f64 {
    crate::dyn_eval_hooks::install_derived_default();
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(unwind_in_tests derived_default_ctor_thunk, 1; with_rest(0)),
        0,
    );
    if closure.is_null() {
        bridge::throw_range_error("out of memory allocating dynamic class constructor");
    }
    crate::value::js_nanbox_pointer(closure as i64)
}

fn is_derived_default_ctor(func: f64) -> bool {
    let value = crate::value::JSValue::from_bits(func.to_bits());
    value.is_pointer()
        && crate::closure::is_closure_ptr(value.as_pointer::<u8>() as usize)
        && crate::closure::get_valid_func_ptr(value.as_pointer())
            == derived_default_ctor_thunk as *const u8
}

/// `[[Construct]]` of a derived class built by [`eval_class_expr`]: it has no
/// receiver of its own, so the runtime's construct paths call this before
/// allocating one (which would read `newTarget.prototype` a second time).
/// `None` for every other callee.
pub(crate) fn construct_derived_default(func: f64, args: &[f64], new_target: f64) -> Option<f64> {
    if !is_derived_default_ctor(func) {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let func = scope.root_nanbox_f64(func);
    let new_target = scope.root_nanbox_f64(new_target);
    let rooted = scope.root_args(args);
    let mut array = crate::array::js_array_alloc(args.len() as u32);
    for index in 0..rooted.len() {
        array = crate::array::js_array_push_f64(array, rooted.get(index).unwrap_or_default());
    }
    let args = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(array as i64));
    Some(construct_derived(
        func.get_nanbox_f64(),
        args.get_nanbox_f64(),
        new_target.get_nanbox_f64(),
    ))
}

fn construct_derived(func: f64, args: f64, new_target: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let func = scope.root_nanbox_f64(func);
    let args = scope.root_nanbox_f64(args);
    let new_target = scope.root_nanbox_f64(new_target);
    let parent = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
        func.get_nanbox_f64(),
    ));
    if !crate::object::property_ops::is_constructor_function(parent.get_nanbox_f64()) {
        let name = bridge::to_rust_string(bridge::get_member(func.get_nanbox_f64(), "name"));
        bridge::throw_type_error(&format!(
            "Super constructor {} of {} is not a constructor",
            crate::object::property_ops::value_display_string(parent.get_nanbox_f64()),
            if name.is_empty() {
                "anonymous class"
            } else {
                &name
            }
        ));
    }
    crate::object::property_ops::reflect_misc::js_reflect_construct(
        parent.get_nanbox_f64(),
        args.get_nanbox_f64(),
        new_target.get_nanbox_f64(),
    )
}

#[cfg(not(panic = "abort"))]
extern "C-unwind" fn derived_default_ctor_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    raw_args: f64,
) -> f64 {
    derived_default_ctor_impl(closure, raw_args)
}

#[cfg(panic = "abort")]
extern "C" fn derived_default_ctor_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    raw_args: f64,
) -> f64 {
    derived_default_ctor_impl(closure, raw_args)
}

/// A call of the class: only a `[[Construct]]` path that did not go through
/// [`construct_derived_default`] gives it a `new.target`.
fn derived_default_ctor_impl(closure: *const crate::closure::ClosureHeader, raw_args: f64) -> f64 {
    let new_target = crate::object::own_new_target(closure);
    if new_target.to_bits() == crate::value::TAG_UNDEFINED {
        let name = bridge::get_member(crate::value::js_nanbox_pointer(closure as i64), "name");
        bridge::throw_type_error(&format!(
            "Class constructor {} cannot be invoked without 'new'",
            bridge::to_rust_string(name)
        ));
    }
    let args_bits = raw_args.to_bits() & crate::value::POINTER_MASK;
    let args = if args_bits == 0 {
        bridge::array_new()
    } else {
        f64::from_bits(crate::value::POINTER_TAG | args_bits)
    };
    construct_derived(
        crate::value::js_nanbox_pointer(closure as i64),
        args,
        new_target,
    )
}

/// Define a class member (method) by its `PropName` on the target (prototype
/// or constructor, for instance vs. `static`). Rejects computed and bigint
/// keys — see `eval_class_expr`'s documented subset.
fn define_class_member(target_idx: usize, key: &ast::PropName, value: f64) {
    let value_idx = root_push(value);
    let key = match key {
        ast::PropName::Ident(i) => bridge::make_string(&i.sym),
        ast::PropName::Str(s) => bridge::make_string(&String::from_utf8_lossy(s.value.as_bytes())),
        ast::PropName::Num(n) => bridge::to_string_value(bridge::make_number(n.value)),
        ast::PropName::Computed(_) => throw_unsupported("computed method name in class body"),
        ast::PropName::BigInt(_) => throw_unsupported("bigint method name in class body"),
    };
    bridge::define_own_data(root_get(target_idx), key, root_get(value_idx), true);
    roots_truncate(value_idx);
}
