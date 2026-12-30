use crate::types::{LocalId, Type};

use crate::ir::*;
use crate::lower::LoweringContext;

use super::class_members::collect_method_captures;

/// `PERRY_NO_CLASS_ENV=1` keeps every capturing class on the per-instance
/// `__perry_cap_*` snapshot (bisection escape hatch, like `PERRY_NO_5951`).
fn class_env_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("PERRY_NO_CLASS_ENV").is_none())
}

/// `PERRY_CLASS_CAPTURE_DIAG=1`: one stderr line per capturing class naming
/// where its captures live (`env` or `instance`) and how many there are.
fn class_capture_diag() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_CLASS_CAPTURE_DIAG").is_some())
}

/// Guarded class-environment classes only: a `new <Self>()` inside the
/// class's own member must record the member's evaluation, or once the class
/// has several evaluations the new instance would read the first one's
/// captures. Hoist that evaluation into a member-entry local (a state compare
/// while the class has one evaluation) and stamp every self-construction.
fn stamp_self_constructions(ctx: &mut LoweringContext, class_name: &str, body: &mut Vec<Stmt>) {
    fn has_self_new(expr: &Expr, class_name: &str) -> bool {
        if matches!(expr, Expr::ClassEnvStamp { .. }) {
            return false;
        }
        if matches!(expr, Expr::New { class_name: cn, .. } if cn == class_name) {
            return true;
        }
        if let Expr::Closure { body, .. } = expr {
            return body.iter().any(|s| stmt_has_self_new(s, class_name));
        }
        let mut found = false;
        crate::walker::walk_expr_children(expr, &mut |child| {
            found = found || has_self_new(child, class_name);
        });
        found
    }
    fn stmt_has_self_new(stmt: &Stmt, class_name: &str) -> bool {
        let mut found = false;
        closure_free_exprs_of_stmt(stmt, &mut |e| found = found || has_self_new(e, class_name));
        found
    }
    fn self_new_offset(expr: &Expr, class_name: &str) -> Option<u32> {
        if matches!(expr, Expr::ClassEnvStamp { .. }) {
            return None;
        }
        if let Expr::New {
            class_name: cn,
            byte_offset,
            ..
        } = expr
            && cn == class_name
            && *byte_offset != 0
        {
            return Some(*byte_offset);
        }
        if let Expr::Closure { body, .. } = expr {
            return body
                .iter()
                .find_map(|s| stmt_self_new_offset(s, class_name));
        }
        let mut found = None;
        crate::walker::walk_expr_children(expr, &mut |child| {
            if found.is_none() {
                found = self_new_offset(child, class_name);
            }
        });
        found
    }
    fn stmt_self_new_offset(stmt: &Stmt, class_name: &str) -> Option<u32> {
        let mut found = None;
        closure_free_exprs_of_stmt(stmt, &mut |e| {
            if found.is_none() {
                found = self_new_offset(e, class_name);
            }
        });
        found
    }
    if !body.iter().any(|s| stmt_has_self_new(s, class_name)) {
        return;
    }
    let eval_id = ctx.fresh_local();
    // The hoisted evaluation stands for the self-constructions it feeds: its
    // declaration takes the first one's source position (`new`).
    if let Some(o) = body
        .iter()
        .find_map(|s| stmt_self_new_offset(s, class_name))
    {
        ctx.local_source_spans
            .entry(eval_id)
            .or_insert(LocalSourceSpan {
                start: o,
                end: o + 3,
            });
    }
    for stmt in body.iter_mut() {
        stamp_self_new_stmt(stmt, class_name, eval_id);
    }
    body.insert(
        0,
        Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: eval_id,
            name: "__perry_class_env_evaluation".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::ClassEnvCurrent {
                class_name: class_name.to_string(),
            }),
        },
    );
}

/// Every expression of `stmt`, descending nested statements.
fn closure_free_exprs_of_stmt(stmt: &Stmt, f: &mut dyn FnMut(&Expr)) {
    match stmt {
        Stmt::Let { init: Some(e), .. } => {
            f(e);
        }
        Stmt::Expr(e) | Stmt::Throw(e) => f(e),
        Stmt::Return(Some(e), _) => {
            f(e);
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            f(condition);
            for s in then_branch.iter().chain(else_branch.iter().flatten()) {
                closure_free_exprs_of_stmt(s, f);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            f(condition);
            for s in body {
                closure_free_exprs_of_stmt(s, f);
            }
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                closure_free_exprs_of_stmt(i, f);
            }
            for e in condition.iter().chain(update.iter()) {
                f(e);
            }
            for s in body {
                closure_free_exprs_of_stmt(s, f);
            }
        }
        Stmt::Labeled { body, .. } => closure_free_exprs_of_stmt(body, f),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body
                .iter()
                .chain(catch.iter().flat_map(|c| c.body.iter()))
                .chain(finally.iter().flatten())
            {
                closure_free_exprs_of_stmt(s, f);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            f(discriminant);
            for case in cases {
                if let Some(t) = &case.test {
                    f(t);
                }
                for s in &case.body {
                    closure_free_exprs_of_stmt(s, f);
                }
            }
        }
        _ => {}
    }
}

/// The capture rebinds put ahead of `function`'s body, `own_len` statements
/// long before them, run when a generator is called and not at its first
/// `next()`: its parameters read them, and they belong to that call.
fn run_captures_at_call(ctx: &mut LoweringContext, function: &Function, own_len: usize) {
    let added = function.body.len().saturating_sub(own_len);
    if function.is_generator && added > 0 {
        *ctx.gen_param_prologue_len.entry(function.id).or_default() += added;
    }
}

/// Drop the leading `prologue_len` capture rebinds of a member body that the
/// rest of the body never names. Every member rebinds the class's whole
/// capture union; in the class environment a rebind is a load plus a rooted
/// slot store, so an unused one is pure per-call cost. A rebind is kept when
/// any later statement — nested closure bodies and their capture lists
/// included — refers to its id.
fn prune_unused_capture_rebinds(body: &mut Vec<Stmt>, prologue_len: usize) {
    let mut refs: Vec<LocalId> = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for stmt in &body[prologue_len..] {
        crate::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut visited);
    }
    let mut named: std::collections::HashSet<LocalId> = refs.into_iter().collect();
    for stmt in &body[prologue_len..] {
        closure_capture_ids_stmt(stmt, &mut named);
    }
    let mut index = 0;
    body.retain(|stmt| {
        let keep =
            index >= prologue_len || !matches!(stmt, Stmt::Let { id, .. } if !named.contains(id));
        index += 1;
        keep
    });
}

fn closure_capture_ids_expr(expr: &Expr, out: &mut std::collections::HashSet<LocalId>) {
    if let Expr::Closure {
        captures,
        mutable_captures,
        body,
        ..
    } = expr
    {
        out.extend(captures.iter().copied());
        out.extend(mutable_captures.iter().copied());
        for stmt in body {
            closure_capture_ids_stmt(stmt, out);
        }
    }
    crate::walker::walk_expr_children(expr, &mut |child| closure_capture_ids_expr(child, out));
}

fn closure_capture_ids_stmt(stmt: &Stmt, out: &mut std::collections::HashSet<LocalId>) {
    match stmt {
        Stmt::Let { init, .. } => {
            if let Some(e) = init {
                closure_capture_ids_expr(e, out);
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) => closure_capture_ids_expr(e, out),
        Stmt::Return(e, _) => {
            if let Some(e) = e {
                closure_capture_ids_expr(e, out);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            closure_capture_ids_expr(condition, out);
            for s in then_branch.iter().chain(else_branch.iter().flatten()) {
                closure_capture_ids_stmt(s, out);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            closure_capture_ids_expr(condition, out);
            for s in body {
                closure_capture_ids_stmt(s, out);
            }
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                closure_capture_ids_stmt(i, out);
            }
            for e in condition.iter().chain(update.iter()) {
                closure_capture_ids_expr(e, out);
            }
            for s in body {
                closure_capture_ids_stmt(s, out);
            }
        }
        Stmt::Labeled { body, .. } => closure_capture_ids_stmt(body, out),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body
                .iter()
                .chain(catch.iter().flat_map(|c| c.body.iter()))
                .chain(finally.iter().flatten())
            {
                closure_capture_ids_stmt(s, out);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            closure_capture_ids_expr(discriminant, out);
            for case in cases {
                if let Some(t) = &case.test {
                    closure_capture_ids_expr(t, out);
                }
                for s in &case.body {
                    closure_capture_ids_stmt(s, out);
                }
            }
        }
        Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) | Stmt::ReleaseBoxes(ids) => {
            out.extend(ids.iter().copied());
        }
        Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
    }
}

/// How many times a capturing class's definition can be evaluated, which
/// decides where its captured environment lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureDefinition {
    /// At most once (`lower::run_once`): one environment, read directly.
    RunOnce,
    /// A class expression inside a function body. Each evaluation is a fresh
    /// class object carrying its own capture array, so the environment is
    /// read directly while the class has had one evaluation and per receiver
    /// evaluation after that (`ClassEnvGet::guarded`).
    FreshExpression,
    /// Anything else: captures are snapshotted on every instance.
    Repeatable,
}

impl CaptureDefinition {
    pub(crate) fn classify(run_once: bool, fresh_class_expr: bool) -> Self {
        if run_once {
            Self::RunOnce
        } else if fresh_class_expr {
            Self::FreshExpression
        } else {
            Self::Repeatable
        }
    }
}

/// A derived default constructor forwards all arguments, including those
/// consumed by a rest parameter or a dynamically selected ancestor.
pub(super) fn default_constructor(
    ctx: &mut LoweringContext,
    name: &str,
    class_offset: u32,
    has_heritage: bool,
) -> Function {
    let (params, body) = if has_heritage {
        let pid = ctx.fresh_local();
        let params = vec![Param {
            byte_offset: class_offset,
            id: pid,
            name: "__perry_dflt_args".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: true,
            optional: false,
            arguments_object: None,
        }];
        let body = vec![Stmt::Expr(Expr::SuperCallSpread(vec![CallArg::Spread(
            Expr::LocalGet(pid),
        )]))];
        (params, body)
    } else {
        (Vec::new(), Vec::new())
    };
    Function {
        byte_offset: class_offset,
        id: ctx.fresh_func(),
        name: format!("{}::constructor", name),
        type_params: Vec::new(),
        params,
        return_type: Type::Void,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
    }
}

/// Where a class stands and what it extends.
pub struct ClassHeritage<'a> {
    /// Source offset of the class construct; a synthesized default
    /// constructor stands there.
    pub class_offset: u32,
    pub extends_name: Option<&'a str>,
    pub has_heritage: bool,
}

/// The members of a class whose bodies can read a captured local.
pub struct ClassMembers<'a> {
    pub fields: &'a mut Vec<ClassField>,
    pub methods: &'a mut [Function],
    pub getters: &'a mut [(String, Function)],
    pub setters: &'a mut [(String, Function)],
    pub computed_members: &'a mut [ClassComputedMember],
    pub constructor: &'a mut Option<Function>,
    pub static_methods: &'a mut [Function],
    /// Ids of the static accessors, which live in `getters`/`setters` beside
    /// the instance ones. A static accessor has no instance to read
    /// `this.__perry_cap_*` from, so it must not take the instance rewrite.
    pub static_accessor_fn_ids: &'a [crate::types::FuncId],
}

pub fn synthesize_class_captures(
    ctx: &mut LoweringContext,
    name: &str,
    heritage: ClassHeritage<'_>,
    members: ClassMembers<'_>, // How often the definition can evaluate (see `CaptureDefinition`).
    definition: CaptureDefinition,
) {
    let ClassHeritage {
        class_offset,
        extends_name,
        has_heritage,
    } = heritage;
    let ClassMembers {
        fields,
        methods,
        getters,
        setters,
        computed_members,
        constructor,
        static_methods,
        static_accessor_fn_ids,
    } = members;
    let cap_salt = ctx.cap_salt();
    let module_level_ids = ctx.module_level_ids.clone();
    let outer_scope_ids: std::collections::HashSet<LocalId> =
        ctx.locals.iter().map(|(_, id, _)| *id).collect();
    let mut union_captures: std::collections::BTreeSet<LocalId> = std::collections::BTreeSet::new();
    for m in methods.iter() {
        for id in collect_method_captures(m, &outer_scope_ids, &module_level_ids) {
            union_captures.insert(id);
        }
    }
    for (_, g) in getters.iter() {
        for id in collect_method_captures(g, &outer_scope_ids, &module_level_ids) {
            union_captures.insert(id);
        }
    }
    for (_, s) in setters.iter() {
        for id in collect_method_captures(s, &outer_scope_ids, &module_level_ids) {
            union_captures.insert(id);
        }
    }
    // Both instance AND static computed members (`static [k]() {}` and the
    // static methods next emits as computed members, e.g. `NextResponse.json`)
    // can reference enclosing-fn locals — and even when they don't, a
    // `new <Self>(…)` inside them still needs the constructor's capture args
    // appended at the call site. Collect from all of them so the union (and
    // thus the decl-site snapshot) is complete. Refs #5199.
    for member in computed_members.iter() {
        for id in collect_method_captures(&member.function, &outer_scope_ids, &module_level_ids) {
            union_captures.insert(id);
        }
    }
    if let Some(ctor) = constructor.as_ref() {
        for id in collect_method_captures(ctor, &outer_scope_ids, &module_level_ids) {
            union_captures.insert(id);
        }
    }
    // STATIC methods reference enclosing-fn locals too (vendored zod's
    // `static create(...)` reads the ZodFirstPartyTypeKind enum local).
    // Their refs join the union so the decl-site snapshot includes them;
    // the rewrite below reads the snapshot instead of instance fields.
    for sm in static_methods.iter() {
        for id in collect_method_captures(sm, &outer_scope_ids, &module_level_ids) {
            union_captures.insert(id);
        }
    }
    // Issue #740: field initializers (`readonly _tag = tag` declared on
    // a class nested inside a function) also capture outer-scope locals.
    // Without this, `LocalGet(outer_id)` inside a field's init expression
    // would read a non-existent local in the ctor's scope when
    // `apply_field_initializers_recursive` lowers the initializer.
    // Collect refs from initializer expressions. Computed field keys are
    // deliberately excluded: ClassDefinitionEvaluation resolves them in the
    // enclosing scope and stores the resulting PropertyKey in a hidden class
    // slot. They do not execute in the constructor and therefore must not be
    // rewritten to constructor-local capture parameters. Doing so leaves the
    // definition-site StaticFieldSet reading an unbound synthetic parameter;
    // undici's PoolBase then installs `[kClients] = []` under the wrong key.
    for field in fields.iter() {
        if let Some(init) = &field.init {
            let mut refs = Vec::new();
            let mut visited = std::collections::HashSet::new();
            crate::analysis::collect_local_refs_expr(init, &mut refs, &mut visited);
            for id in refs {
                if outer_scope_ids.contains(&id) && !module_level_ids.contains(&id) {
                    union_captures.insert(id);
                }
            }
        }
    }
    // Inherited captures: if this class extends a parent that registered
    // captures, the parent's instance methods read from
    // `this.__perry_cap_<inherited_id>` fields the parent ctor would have
    // initialized. With our synthesized constructor on this child class,
    // the parent ctor is no longer called automatically (lower_new only
    // walks parents when the child has *no* own constructor). Union the
    // parent's captures into our captures_vec so the child's synthesized
    // ctor takes the inherited capture as a param too — and the
    // `Expr::New { class_name: <child> }` site appends `LocalGet(id)`
    // for every captured id (own + inherited). The fields themselves are
    // still deduplicated below — the child only declares the OWN-not-
    // inherited subset, so a single keys-array entry exists per capture.
    //
    // The capture table is keyed by class name, so `extends <name>` finds
    // whatever class of that name was declared anywhere in the module. A
    // capture is a local in scope at this declaration: a parent capture that
    // is not in scope here belongs to a same-named class of another function
    // (`const C = make(1); class Child extends C {}` at module scope finds
    // the class `C` declared inside `make`), which this class cannot forward.
    if let Some(pname) = extends_name
        && let Some(parent_caps) = ctx.lookup_class_captures(pname)
    {
        for id in parent_caps {
            if outer_scope_ids.contains(id) {
                union_captures.insert(*id);
            }
        }
    }
    let captures_vec: Vec<LocalId> = union_captures.into_iter().collect();

    if captures_vec.is_empty() {
        return;
    }

    // One environment per class definition. Only a definition evaluated at
    // most once has a single environment every instance, static and
    // extracted method can share; the rest keep the per-instance snapshot.
    let env_mode = definition != CaptureDefinition::Repeatable && class_env_enabled();
    let guarded = env_mode && definition == CaptureDefinition::FreshExpression;
    if env_mode {
        ctx.register_class_env(name.to_string());
    }
    if guarded {
        ctx.class_env_guarded.insert(name.to_string());
    }
    if class_capture_diag() {
        eprintln!(
            "[class-capture] module={} class={} captures={} storage={}",
            ctx.source_file_path,
            name,
            captures_vec.len(),
            match (env_mode, guarded) {
                (true, false) => "env",
                (true, true) => "env-guarded",
                _ => "instance",
            }
        );
    }
    let env_get = |index: usize| Expr::ClassEnvGet {
        class_name: name.to_string(),
        index: index as u32,
        guarded,
    };

    // Walk the parent chain to find which `__perry_cap_<id>` fields
    // are already declared by an ancestor. Inherited fields share the
    // same instance slot via the runtime's by-name lookup; declaring
    // them again here would leave two same-named entries in the keys
    // array at different offsets and the parent's method body would
    // read the parent's index while the child's ctor wrote to the
    // child's index — the inherited-class-with-shared-capture case.
    // Parent classes also synthesize a constructor that takes the
    // capture as a param, so the child's constructor needs to
    // forward inherited capture args to `super(...)` rather than
    // store them itself.
    let mut inherited_cap_field_names: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    if let Some(pname) = extends_name
        && let Some(parent_fields) = ctx.lookup_class_field_names(pname)
    {
        for f in parent_fields {
            if crate::cap_fields::is_cap_field_name(f) {
                inherited_cap_field_names.insert(f.clone());
            }
        }
    }
    let inherited_cap_ids: std::collections::HashSet<LocalId> = captures_vec
        .iter()
        .copied()
        .filter(|cid| {
            inherited_cap_field_names.contains(&crate::cap_fields::cap_field_name(cap_salt, *cid))
        })
        .collect();

    // 1. Hidden fields keyed by outer id, skipping inherited. A class-
    //    environment class declares none: its instances carry only their own
    //    fields.
    for &cid in &captures_vec {
        if env_mode || inherited_cap_ids.contains(&cid) {
            continue;
        }
        fields.push(ClassField {
            byte_offset: class_offset,
            origin: crate::ClassFieldOrigin::Capture,
            name: crate::cap_fields::cap_field_name(cap_salt, cid),
            key_expr: None,
            ty: Type::Any,
            init: None,
            is_private: false,
            is_readonly: false,
            decorators: Vec::new(),
        });
    }
    if let Some(existing) = ctx.lookup_class_field_names(name).filter(|_| !env_mode) {
        let mut updated: Vec<String> = existing.to_vec();
        for &cid in &captures_vec {
            let field_name = crate::cap_fields::cap_field_name(cap_salt, cid);
            if !updated.contains(&field_name) {
                updated.push(field_name);
            }
        }
        ctx.register_class_field_names(name.to_string(), updated);
    }

    // Look up the outer-scope type for each captured id so the
    // rebind let can preserve typed-array fast paths (`out.length`,
    // `out[i]`, etc.). Without this the rebind defaults to
    // `Type::Any`, the codegen `local_types` map records the rebind
    // as Any, and `out.length` on a `string[]` capture falls off the
    // typed-array fast path into generic object-field-by-name dispatch
    // — which on an array silently returns undefined or crashes.
    let captured_outer_types: std::collections::HashMap<LocalId, Type> = captures_vec
        .iter()
        .map(|&cid| {
            let ty = ctx
                .locals
                .iter()
                .rev()
                .find(|(_, id, _)| *id == cid)
                .map(|(_, _, t)| t.clone())
                .unwrap_or(Type::Any);
            (cid, ty)
        })
        .collect();

    // Field-propagation map keyed by OUTER ids. Every `LocalSet(outer_id, v)`
    // and `Expr::Update { id: outer_id, .. }` at a top-level expression
    // position inside a method body is rewritten to also propagate the
    // new value to `this.__perry_cap_<id>`. Without this, a setter
    // writing to a captured primitive (`set value(v) { stored = v; }`)
    // would only update the method-local rebind slot, and the next
    // getter call would re-read the field's stale snapshot. The
    // propagation only fires at top-level positions (statement-level
    // expression, return value, condition); nested captured writes
    // like `(stored = v).toString()` only update the local — rare
    // enough to defer to a follow-up.
    let field_propagation: std::collections::HashMap<LocalId, crate::analysis::CaptureWriteTarget> =
        captures_vec
            .iter()
            .enumerate()
            .map(|(index, &cid)| {
                let target = if env_mode {
                    crate::analysis::CaptureWriteTarget::Env {
                        class_name: name.to_string(),
                        index: index as u32,
                        guarded,
                    }
                } else {
                    crate::analysis::CaptureWriteTarget::Field(crate::cap_fields::cap_field_name(
                        cap_salt, cid,
                    ))
                };
                (cid, target)
            })
            .collect();

    // Helper closure: build a fresh-id map for one function's body,
    // rewrite the body refs (with field-write propagation), and
    // prepend the rebinding lets.
    let rewrite_method_body = |ctx: &mut LoweringContext,
                               body: &mut Vec<Stmt>|
     -> std::collections::HashMap<LocalId, LocalId> {
        let mut id_map: std::collections::HashMap<LocalId, LocalId> =
            std::collections::HashMap::new();
        let mut prologue: Vec<Stmt> = Vec::new();
        for (index, &outer_id) in captures_vec.iter().enumerate() {
            let new_id = ctx.fresh_local();
            id_map.insert(outer_id, new_id);
            let ty = captured_outer_types
                .get(&outer_id)
                .cloned()
                .unwrap_or(Type::Any);
            // FIELD-FIRST with a decl-site-snapshot fallback: the
            // `this.__perry_cap_*` stash is written by the constructor AFTER
            // `super()` returns, but a method can run EARLIER — a base-class
            // constructor may virtual-dispatch into this class's override
            // (Next.js: base `Server`'s ctor calls `this.getHasStaticDir()`,
            // the `NextNodeServer` override, which reads the module-level
            // `_fs` interop binding through its cap field → it read
            // `undefined` and threw at boot, #5437). When the field is still
            // undefined, fall back to the class's decl-site capture snapshot
            // (same machinery as the ctor param rebinds above).
            let init = if env_mode {
                env_get(index)
            } else {
                Expr::ClassCaptureValue {
                    class_name: name.to_string(),
                    index: index as u32,
                    fallback: Some(Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::This),
                        property: crate::cap_fields::cap_field_name(cap_salt, outer_id),
                    })),
                    prefer_fallback: true,
                }
            };
            prologue.push(Stmt::Let {
                lexical: false,
                byte_offset: class_offset,
                id: new_id,
                name: crate::cap_fields::cap_field_name(cap_salt, outer_id),
                ty,
                mutable: true,
                init: Some(init),
            });
        }
        // Rewrite first (so closure captures lists pick up the new ids
        // at the same time as the body's refs), then prepend the let.
        crate::analysis::remap_local_ids_in_stmts_with_field_propagation(
            body,
            &id_map,
            &field_propagation,
        );
        prologue.append(body);
        *body = prologue;
        id_map
    };

    // SELF-construction inside this class's own members: `new <Self>(…)`
    // sites in method bodies were lowered BEFORE this class registered its
    // captures, so the `Expr::New` Ident arm appended nothing (vendored
    // zod's `_addCheck(e){ return new ZodString({…this._def…}) }`). After
    // `rewrite_method_body` runs, the method prologue rebinds every capture
    // under a fresh id — append those rebind ids here. Nested closure
    // bodies are walked too; their capture lists already include the
    // prologue ids when the closure body references them, and a closure
    // whose ONLY reference is the appended arg gets the id added to its
    // captures list below.
    fn append_self_new_args_stmt(
        stmt: &mut Stmt,
        class_name: &str,
        cap_args: &[(LocalId, LocalId)],
    ) {
        append_new_args_stmt(stmt, class_name, cap_args, false)
    }

    // 2. Methods / getters / setters. After each body's capture rebind,
    //    append the rebind ids to any SELF-construction `new <Self>(…)`
    //    sites the body contains (lowered before this class registered).
    let append_self_sites =
        |body: &mut Vec<Stmt>, id_map: &std::collections::HashMap<LocalId, LocalId>| {
            let cap_args: Vec<(LocalId, LocalId)> = captures_vec
                .iter()
                .filter_map(|oid| id_map.get(oid).map(|f| (*oid, *f)))
                .collect();
            for stmt in body.iter_mut() {
                append_self_new_args_stmt(stmt, name, &cap_args);
            }
        };
    // An unused rebind is pure per-call cost (see
    // `prune_unused_capture_rebinds`). The instance path keeps all of them or
    // none: the last read ends what a borrowed call armed
    // (`object/class_registry/borrowed_method.rs`).
    let prune = |body: &mut Vec<Stmt>| {
        let rebinds = captures_vec.len();
        if env_mode {
            prune_unused_capture_rebinds(body, rebinds);
        } else {
            let mut used = body.clone();
            prune_unused_capture_rebinds(&mut used, rebinds);
            if used.len() + rebinds == body.len() {
                *body = used;
            }
        }
    };

    for m in methods.iter_mut() {
        let own_len = m.body.len();
        let id_map = rewrite_method_body(ctx, &mut m.body);
        append_self_sites(&mut m.body, &id_map);
        prune(&mut m.body);
        run_captures_at_call(ctx, m, own_len);
        if guarded {
            stamp_self_constructions(ctx, name, &mut m.body);
        }
    }
    for (_, g) in getters
        .iter_mut()
        .filter(|(_, g)| !static_accessor_fn_ids.contains(&g.id))
    {
        let id_map = rewrite_method_body(ctx, &mut g.body);
        append_self_sites(&mut g.body, &id_map);
        prune(&mut g.body);
        if guarded {
            stamp_self_constructions(ctx, name, &mut g.body);
        }
    }
    for (_, s) in setters
        .iter_mut()
        .filter(|(_, s)| !static_accessor_fn_ids.contains(&s.id))
    {
        let id_map = rewrite_method_body(ctx, &mut s.body);
        append_self_sites(&mut s.body, &id_map);
        prune(&mut s.body);
        if guarded {
            stamp_self_constructions(ctx, name, &mut s.body);
        }
    }
    for member in computed_members
        .iter_mut()
        .filter(|member| !member.is_static)
    {
        let own_len = member.function.body.len();
        let id_map = rewrite_method_body(ctx, &mut member.function.body);
        append_self_sites(&mut member.function.body, &id_map);
        prune(&mut member.function.body);
        run_captures_at_call(ctx, &member.function, own_len);
        if guarded {
            stamp_self_constructions(ctx, name, &mut member.function.body);
        }
    }

    // Statics rebind from the decl-site snapshot and do not
    // propagate their writes. In the class environment a static shares the
    // one environment with every instance member, so its writes propagate
    // there too.
    let remap_static =
        |body: &mut Vec<Stmt>, id_map: &std::collections::HashMap<LocalId, LocalId>| {
            if env_mode {
                crate::analysis::remap_local_ids_in_stmts_with_field_propagation(
                    body,
                    id_map,
                    &field_propagation,
                );
            } else {
                crate::analysis::remap_local_ids_in_stmts(body, id_map);
            }
        };

    // 2b. STATIC methods: no instance carries `__perry_cap_*` fields, so
    // the prologue rebinds read the decl-site snapshot instead
    // (`ClassCaptureValue { class_name, index }` →
    // `js_class_capture_value(class_id, index)` at codegen). The snapshot
    // is written by the `RegisterClassCaptures` statement emitted at the
    // class's declaration position, which runs before any user code can
    // reference the class (TDZ).
    for sm in static_methods.iter_mut() {
        let mut id_map: std::collections::HashMap<LocalId, LocalId> =
            std::collections::HashMap::new();
        let mut prologue: Vec<Stmt> = Vec::new();
        for (index, &outer_id) in captures_vec.iter().enumerate() {
            let new_id = ctx.fresh_local();
            id_map.insert(outer_id, new_id);
            prologue.push(Stmt::Let {
                lexical: false,
                byte_offset: 0, /*HPOS*/
                id: new_id,
                name: crate::cap_fields::cap_field_name(cap_salt, outer_id),
                ty: captured_outer_types
                    .get(&outer_id)
                    .cloned()
                    .unwrap_or(Type::Any),
                mutable: true,
                init: Some(if env_mode {
                    env_get(index)
                } else {
                    Expr::ClassCaptureValue {
                        class_name: name.to_string(),
                        index: index as u32,
                        fallback: None,
                        prefer_fallback: false,
                    }
                }),
            });
        }
        let own_len = sm.body.len();
        remap_static(&mut sm.body, &id_map);
        prologue.append(&mut sm.body);
        sm.body = prologue;
        append_self_sites(&mut sm.body, &id_map);
        prune(&mut sm.body);
        run_captures_at_call(ctx, sm, own_len);
        if guarded {
            stamp_self_constructions(ctx, name, &mut sm.body);
        }
    }

    // 2b-bis (#10835). STATIC accessors get the same treatment as static
    // methods. They have no instance, so the capture reads go through
    // `ClassCaptureValue`, which codegen lowers to
    // `js_class_capture_value_for_receiver(this, cid, index)` — per-evaluation
    // `__perry_ctor_caps` first, decl-site snapshot second.
    for (_, acc) in getters
        .iter_mut()
        .chain(setters.iter_mut())
        .filter(|(_, f)| static_accessor_fn_ids.contains(&f.id))
    {
        let mut id_map: std::collections::HashMap<LocalId, LocalId> =
            std::collections::HashMap::new();
        let mut prologue: Vec<Stmt> = Vec::new();
        for (index, &outer_id) in captures_vec.iter().enumerate() {
            let new_id = ctx.fresh_local();
            id_map.insert(outer_id, new_id);
            prologue.push(Stmt::Let {
                lexical: false,
                byte_offset: 0, /*HPOS*/
                id: new_id,
                name: crate::cap_fields::cap_field_name(cap_salt, outer_id),
                ty: captured_outer_types
                    .get(&outer_id)
                    .cloned()
                    .unwrap_or(Type::Any),
                mutable: true,
                init: Some(if env_mode {
                    env_get(index)
                } else {
                    Expr::ClassCaptureValue {
                        class_name: name.to_string(),
                        index: index as u32,
                        fallback: None,
                        prefer_fallback: false,
                    }
                }),
            });
        }
        remap_static(&mut acc.body, &id_map);
        prologue.append(&mut acc.body);
        acc.body = prologue;
        append_self_sites(&mut acc.body, &id_map);
        prune(&mut acc.body);
        if guarded {
            stamp_self_constructions(ctx, name, &mut acc.body);
        }
    }

    // 2c. STATIC computed methods (`static [k]() {}`, and the static methods
    // bundlers emit as computed members — e.g. next's `NextResponse.json` /
    // `redirect` / `rewrite` / `next`). These get the SAME decl-site snapshot
    // rebind as the plain static methods in 2b: a `new <Self>(…)` inside such a method
    // (`return new NextResponse(response.body, response)`) needs the constructor's trailing
    // `__perry_cap_*` args, or `inline_constructor_param_values` mis-splits the user args into
    // the capture slots. Refs #5199 (next/server NextResponse.json SIGSEGV).
    for member in computed_members
        .iter_mut()
        .filter(|member| member.is_static)
    {
        let mut id_map: std::collections::HashMap<LocalId, LocalId> =
            std::collections::HashMap::new();
        let mut prologue: Vec<Stmt> = Vec::new();
        for (index, &outer_id) in captures_vec.iter().enumerate() {
            let new_id = ctx.fresh_local();
            id_map.insert(outer_id, new_id);
            prologue.push(Stmt::Let {
                lexical: false,
                byte_offset: 0, /*HPOS*/
                id: new_id,
                name: crate::cap_fields::cap_field_name(cap_salt, outer_id),
                ty: captured_outer_types
                    .get(&outer_id)
                    .cloned()
                    .unwrap_or(Type::Any),
                mutable: true,
                init: Some(if env_mode {
                    env_get(index)
                } else {
                    Expr::ClassCaptureValue {
                        class_name: name.to_string(),
                        index: index as u32,
                        fallback: None,
                        prefer_fallback: false,
                    }
                }),
            });
        }
        let own_len = member.function.body.len();
        remap_static(&mut member.function.body, &id_map);
        prologue.append(&mut member.function.body);
        member.function.body = prologue;
        append_self_sites(&mut member.function.body, &id_map);
        prune(&mut member.function.body);
        run_captures_at_call(ctx, &member.function, own_len);
        if guarded {
            stamp_self_constructions(ctx, name, &mut member.function.body);
        }
    }

    // 3. Constructor.
    //
    // Issue #4972: when the class has heritage and NO user-written ctor,
    // the synthesized capture-stashing ctor must open with `super()` —
    // mirroring the spec default ctor `constructor(...args) {
    // super(...args) }`. Without it, codegen's static derived-ctor
    // TDZ check (`new.rs`: own ctor + heritage + no `super()` call ⇒
    // unconditional "Must call super constructor" throw) fires for a
    // class the user never wrote a ctor for — `class FakeAgent extends
    // http.Agent { createConnection() { new Duplex() } }` threw at
    // `new FakeAgent()` purely because the captured `Duplex` binding
    // forced a ctor into existence. The SuperCall also routes known
    // user-class parents through the inline-parent-ctor arm so the
    // parent body runs, matching the no-own-ctor `new` path.
    let mut ctor = constructor
        .take()
        .unwrap_or_else(|| default_constructor(ctx, name, class_offset, has_heritage));
    let mut ctor_id_map: std::collections::HashMap<LocalId, LocalId> =
        std::collections::HashMap::new();
    // #5437 (cross-module member-`new`): recover each capture from the
    // class's decl-site snapshot at ctor entry. A SAME-module bare-`new
    // C(...)` / inline construct appends the live cap arg, so the param
    // holds the correct value and — because the snapshot for this class was
    // registered with that same value at decl-time —
    // `js_class_capture_value_or` returns the identical value (no behavior
    // change). But a CROSS-MODULE `new ns.C(...)` (Next's `new
    // w.AppRouteRouteModule(...)`, where the class lives in a different
    // compiled module) cannot resolve the class statically, so it routes to
    // the runtime construct path (`construct_registered_class_ref`) which
    // supplies NO cap args — the param is then garbage/undefined. Rebinding
    // the param FROM the class's own decl-site snapshot (the ctor body is
    // compiled in the class's home module, where `class_name` → its real
    // `class_id`) recovers the captured value before EITHER the user ctor
    // body reads it (`this.methods = r_(e)` — `r_` is remapped to this param)
    // OR the `this.__perry_cap_*` field is stashed from it. This generalizes
    // the W6 inline-construct snapshot fix
    // (`inline_constructor_param_values_with_class`) — which only covered the
    // statically-inlined construct — to EVERY construction path, including
    // the runtime cross-module one.
    let mut rebind_stmts: Vec<Stmt> = Vec::with_capacity(captures_vec.len());
    let mut assignment_stmts: Vec<Stmt> = Vec::with_capacity(captures_vec.len());
    for (index, &outer_id) in captures_vec.iter().enumerate() {
        let fresh_param_id = ctx.fresh_local();
        ctor_id_map.insert(outer_id, fresh_param_id);
        let ty = captured_outer_types
            .get(&outer_id)
            .cloned()
            .unwrap_or(Type::Any);
        ctor.params.push(Param {
            byte_offset: class_offset,
            id: fresh_param_id,
            name: crate::cap_fields::cap_field_name(cap_salt, outer_id),
            ty,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        });
        // param = js_param_or_class_capture_value(param, class_id, slot)
        // — PARAM-FIRST: the live `new`-site cap arg wins whenever present; the
        // decl-site snapshot is only used when the param is `undefined` (the
        // cross-module construct path drops the cap arg → undefined). This
        // avoids overriding a SAME-module `new C(...)`'s current (possibly
        // mutated) outer with the stale decl-site snapshot.
        rebind_stmts.push(Stmt::Expr(Expr::LocalSet(
            fresh_param_id,
            Box::new(Expr::ClassCaptureValue {
                class_name: name.to_string(),
                index: index as u32,
                fallback: Some(Box::new(Expr::LocalGet(fresh_param_id))),
                prefer_fallback: true,
            }),
        )));
        assignment_stmts.push(Stmt::Expr(if env_mode {
            Expr::ClassEnvSet {
                class_name: name.to_string(),
                index: index as u32,
                value: Box::new(Expr::LocalGet(fresh_param_id)),
                guarded,
                publish: true,
            }
        } else {
            Expr::PropertySet {
                object: Box::new(Expr::This),
                property: crate::cap_fields::cap_field_name(cap_salt, outer_id),
                value: Box::new(Expr::LocalGet(fresh_param_id)),
                byte_offset: class_offset,
                byte_end: 0,
            }
        }));
    }
    // Rewrite user-written ctor body BEFORE inserting the rebind + assignment
    // stmts (which already reference the fresh ids directly). A class-
    // environment ctor also propagates its own writes, like every member: the
    // environment is shared, so a method the ctor calls must see them.
    if env_mode {
        crate::analysis::remap_local_ids_in_stmts_with_field_propagation(
            &mut ctor.body,
            &ctor_id_map,
            &field_propagation,
        );
    } else {
        crate::analysis::remap_local_ids_in_stmts(&mut ctor.body, &ctor_id_map);
    }
    append_self_sites(&mut ctor.body, &ctor_id_map);
    if guarded {
        stamp_self_constructions(ctx, name, &mut ctor.body);
    }
    // Finding #2: the param REBINDS (`param = param-or-snapshot`) go at
    // FUNCTION ENTRY (index 0), BEFORE any pre-`super()` user code — a derived
    // ctor may read a captured outer before calling `super()`, and that read
    // must already see the recovered value. Only the `this.__perry_cap_* =
    // param` field STASHES must wait until after `super()` (no `this` exists
    // before super) AND after all user stmts (see comment below).
    let rebind_count = rebind_stmts.len();
    for (i, stmt) in rebind_stmts.into_iter().enumerate() {
        ctor.body.insert(i, stmt);
    }
    // The field STASHES (`this.__perry_cap_* = param`) must come AFTER
    // `super()` (no `this` exists before super in derived classes) AND after
    // ALL user body stmts — user code may mutate the outer-local after
    // `super()` (e.g. `++called` in the TemporalHelpers sub-check pattern).
    // Inserting only immediately after `super()` would capture the pre-mutation value.
    // Insert stashes before each explicit `return` so they run on every exit
    // path, then append at the end for the fall-through path.
    //
    // BUT the stashes must ALSO run right after `super()` (or at entry for a
    // non-derived ctor): the ctor body may invoke instance methods
    // (`this.has = this.getHas()`), and a method reading a captured outer
    // resolves it through the `this.__perry_cap_*` field. Stashing only at
    // the end leaves those reads undefined — Next.js's base `Server`
    // constructor calls `this.getHasStaticDir()`, which reads the
    // module-level `_fs` interop binding via its cap field and throws
    // "Cannot read properties of undefined (reading 'default')" at boot
    // (#5437). So stash EARLY for intra-ctor method calls AND re-stash at
    // the end / before returns so post-`super()` mutations still win in the
    // final state. The assignments are idempotent.
    //
    // In a DERIVED ctor the early stash must sit past the statement that
    // completes `super()`, whatever shape that call takes. #8630's derived
    // `this` TDZ (`check_derived_this_initialized`) throws on every `this`
    // access before `super()` returns, so a stash placed ahead of the call is a
    // `ReferenceError: Must call super constructor …` at every construction.
    // Minified bundles fold the call into a comma sequence (`super(a), this.x = b, …` —
    // Next's `AppRouteRouteModule`), an `if (super(), …)` test or a `try`; the stash must
    // not land at constructor entry for any of them (#8546).
    // The environment needs no `this`: a class-environment ctor publishes its
    // capture params at entry, before any user statement (a base ctor that
    // dispatches into this class's override reads them before `super()`
    // returns).
    let early_insert_at = if env_mode {
        Some(rebind_count)
    } else if has_heritage {
        // No direct `super()` anywhere in the body (a closure calls it, or a
        // value-bearing `return` takes the override path): there is no point
        // at which `this` is known to be bound, so skip the early stash. The
        // end-of-body and before-`return` stashes below still run.
        early_capture_stash_slot(&mut ctor.body)
    } else {
        Some(rebind_count)
    };
    // The late stashes are ordinary [[Set]]s on `this` after user code, which
    // throws once the body has frozen its receiver (`Object.freeze(this)`,
    // mongodb's `HostAddress`, #11043). After an early stash they only matter
    // for a capture the constructor or a field initializer can still change:
    // one it assigns anywhere (declaration initializers and closures
    // included), or one a closure it creates names. Every other capture
    // already holds its final value. Field initializers are not remapped yet,
    // so they name the outer id.
    let late_stashes: Vec<Stmt> = if env_mode || early_insert_at.is_none() {
        assignment_stmts.clone()
    } else {
        let mut touched: std::collections::HashSet<LocalId> = std::collections::HashSet::new();
        for stmt in &ctor.body[rebind_count..] {
            crate::lower::shared_mutable_capture::collect_assigned_deep_stmt(stmt, &mut touched);
            closure_capture_ids_stmt(stmt, &mut touched);
        }
        for init in fields.iter().filter_map(|f| f.init.as_ref()) {
            crate::lower::shared_mutable_capture::collect_assigned_deep_expr(init, &mut touched);
            closure_capture_ids_expr(init, &mut touched);
        }
        captures_vec
            .iter()
            .zip(assignment_stmts.iter())
            .filter(|(outer_id, _)| {
                touched.contains(outer_id) || touched.contains(&ctor_id_map[outer_id])
            })
            .map(|(_, stmt)| stmt.clone())
            .collect()
    };
    if let Some(early_insert_at) = early_insert_at {
        for (i, stmt) in assignment_stmts.iter().cloned().enumerate() {
            ctor.body.insert(early_insert_at + i, stmt);
        }
        // The early stash adds the capture keys ahead of every constructor
        // store: their fields go where the stash runs, after the field
        // definitions and before the constructor-store reservations
        // (`settle_reservations` orders a capture with the definitions), so
        // the class's key order is the order construction adds the keys in.
        let (caps, rest): (Vec<ClassField>, Vec<ClassField>) = std::mem::take(fields)
            .into_iter()
            .partition(|f| f.origin.is_capture() && f.key_expr.is_none() && f.init.is_none());
        let at = rest
            .iter()
            .position(|f| {
                matches!(
                    f.origin,
                    crate::ClassFieldOrigin::ConstructorStore | crate::ClassFieldOrigin::Declared
                )
            })
            .unwrap_or(rest.len());
        let mut rest = rest;
        rest.splice(at..at, caps);
        *fields = rest;
    }
    insert_stashes_before_returns(&mut ctor.body, &late_stashes);
    for stmt in late_stashes {
        ctor.body.push(stmt);
    }
    *constructor = Some(ctor);

    // Issue #740: rewrite field initializers using the same `ctor_id_map`.
    // Field initializers are lowered inside the constructor body by
    // `apply_field_initializers_recursive`, so `LocalGet(outer_id)`
    // inside a field's init must be rewritten to read the fresh
    // ctor-local param that holds the captured value (synthesized
    // above). The ctor param is bound at every `new X(...)` call
    // site by `Expr::New`'s capture-args appending logic.
    for field in fields.iter_mut() {
        if let Some(init) = field.init.as_mut() {
            crate::analysis::remap_local_ids_in_expr(init, &ctor_id_map);
        }
    }

    // 4. Register so `Expr::New { class_name }` appends
    //    `LocalGet(outer_id)` per captured outer id at every
    //    construction site.
    ctx.register_class_captures(name.to_string(), captures_vec);
}

/// Where the early `this.__perry_cap_* = param` stashes go in a DERIVED
/// constructor: the index just past the statement that completes `super()`.
///
/// Three shapes, in order of preference:
///
/// 1. `super(…);` as its own statement — right after it.
/// 2. A statement whose expression is a comma sequence that STARTS with
///    `super(…)` (`super(a), this.x = b, …`, the minifier's form): the
///    sequence is split so the call becomes its own statement, then as (1).
///    Sound because a statement discards the sequence's value and the
///    remaining operands still evaluate in order, after the call.
/// 3. Any other statement that contains a direct `super(…)` (an `if` test, a
///    `try` body, `_this = super()`): right after that whole statement. `this`
///    is bound by then; the end-of-body stash still captures later mutations.
///
/// `None` when the body has no direct `super()` call.
fn early_capture_stash_slot(body: &mut Vec<Stmt>) -> Option<usize> {
    if let Some(p) = body
        .iter()
        .position(|s| matches!(s, Stmt::Expr(e) if is_super_call(e)))
    {
        return Some(p + 1);
    }
    let leading_super_seq = body.iter().position(|s| {
        matches!(s, Stmt::Expr(Expr::Sequence(items)) if items.first().is_some_and(is_super_call))
    });
    if let Some(p) = leading_super_seq {
        let Stmt::Expr(Expr::Sequence(mut items)) = body.remove(p) else {
            unreachable!("position matched a leading-super sequence statement");
        };
        let call = items.remove(0);
        body.insert(p, Stmt::Expr(call));
        match items.len() {
            0 => {}
            1 => body.insert(p + 1, Stmt::Expr(items.pop().expect("one operand"))),
            _ => body.insert(p + 1, Stmt::Expr(Expr::Sequence(items))),
        }
        return Some(p + 1);
    }
    body.iter()
        .position(stmt_has_direct_super_call)
        .map(|p| p + 1)
}

fn is_super_call(expr: &Expr) -> bool {
    matches!(expr, Expr::SuperCall(_, _) | Expr::SuperCallSpread(_))
}

/// True when `expr` is or contains a `super(…)` call outside nested closures
/// (`walk_expr_children` does not descend into `Expr::Closure` bodies, which
/// is the right scope: a closure's `super()` runs when the closure does).
fn expr_has_direct_super_call(expr: &Expr) -> bool {
    if is_super_call(expr) {
        return true;
    }
    let mut found = false;
    crate::walker::walk_expr_children(expr, &mut |child| {
        if !found && expr_has_direct_super_call(child) {
            found = true;
        }
    });
    found
}

fn stmts_have_direct_super_call(stmts: &[Stmt]) -> bool {
    stmts.iter().any(stmt_has_direct_super_call)
}

fn stmt_has_direct_super_call(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Expr(e) | Stmt::Throw(e) => expr_has_direct_super_call(e),
        Stmt::Let { init, .. } => init.as_ref().is_some_and(expr_has_direct_super_call),
        Stmt::Return(e, _) => e.as_ref().is_some_and(expr_has_direct_super_call),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_has_direct_super_call(condition)
                || stmts_have_direct_super_call(then_branch)
                || else_branch
                    .as_deref()
                    .is_some_and(stmts_have_direct_super_call)
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            expr_has_direct_super_call(condition) || stmts_have_direct_super_call(body)
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_deref().is_some_and(stmt_has_direct_super_call)
                || condition.as_ref().is_some_and(expr_has_direct_super_call)
                || update.as_ref().is_some_and(expr_has_direct_super_call)
                || stmts_have_direct_super_call(body)
        }
        Stmt::Labeled { body, .. } => stmt_has_direct_super_call(body),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            stmts_have_direct_super_call(body)
                || catch
                    .as_ref()
                    .is_some_and(|c| stmts_have_direct_super_call(&c.body))
                || finally.as_deref().is_some_and(stmts_have_direct_super_call)
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            expr_has_direct_super_call(discriminant)
                || cases.iter().any(|case| {
                    case.test.as_ref().is_some_and(expr_has_direct_super_call)
                        || stmts_have_direct_super_call(&case.body)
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

/// Recursively insert `stashes` immediately before every `Stmt::Return` in
/// `body` so that cap-field stash assignments run on EVERY early-exit path,
/// not just the fall-through.  Does not descend into nested function
/// expressions (closures defined inside the constructor) — only direct
/// control-flow of the constructor body itself.
fn insert_stashes_before_returns(body: &mut Vec<Stmt>, stashes: &[Stmt]) {
    let mut i = 0;
    while i < body.len() {
        // Check via shared ref first to decide what to do.
        let is_return = matches!(body[i], Stmt::Return(_, _));
        if is_return {
            for (j, s) in stashes.iter().enumerate() {
                body.insert(i + j, s.clone());
            }
            i += stashes.len() + 1;
            continue;
        }
        // Recurse into nested control-flow via mutable ref.
        match &mut body[i] {
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                insert_stashes_before_returns(then_branch, stashes);
                if let Some(eb) = else_branch {
                    insert_stashes_before_returns(eb, stashes);
                }
            }
            Stmt::While { body: wb, .. } | Stmt::DoWhile { body: wb, .. } => {
                insert_stashes_before_returns(wb, stashes);
            }
            Stmt::For { body: fb, .. } => {
                insert_stashes_before_returns(fb, stashes);
            }
            Stmt::Labeled { body: lb, .. } => match lb.as_mut() {
                Stmt::While { body: wb, .. }
                | Stmt::DoWhile { body: wb, .. }
                | Stmt::For { body: wb, .. } => {
                    insert_stashes_before_returns(wb, stashes);
                }
                _ => {}
            },
            Stmt::Try {
                body: tb,
                catch,
                finally,
                ..
            } => {
                insert_stashes_before_returns(tb, stashes);
                if let Some(c) = catch {
                    insert_stashes_before_returns(&mut c.body, stashes);
                }
                if let Some(f) = finally {
                    insert_stashes_before_returns(f, stashes);
                }
            }
            Stmt::Switch { cases, .. } => {
                for case in cases {
                    insert_stashes_before_returns(&mut case.body, stashes);
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Append `cap_args` (the `.1` ids) to every `new <class_name>(…)` site in
/// `expr`, descending nested closures (patching their capture lists when the
/// appended id is otherwise unreferenced). With `skip_if_present`, a site
/// whose args already END with exactly the `.1` id sequence is left alone —
/// used by the post-body pass, where sites lowered AFTER the class
/// registered already carry the appends.
pub(crate) fn append_new_args_expr(
    expr: &mut Expr,
    class_name: &str,
    cap_args: &[(LocalId, LocalId)],
    skip_if_present: bool,
) {
    if let Expr::New {
        class_name: cn,
        args,
        cap_args_appended,
        ..
    } = expr
        && cn == class_name
    {
        let already = skip_if_present
            && args.len() >= cap_args.len()
            && args[args.len() - cap_args.len()..]
                .iter()
                .zip(cap_args.iter())
                .all(|(a, (_, fresh))| matches!(a, Expr::LocalGet(id) if id == fresh));
        if !already {
            for (_, fresh) in cap_args {
                args.push(Expr::LocalGet(*fresh));
            }
        }
        if !cap_args.is_empty() {
            *cap_args_appended = cap_args.len() as u32;
        }
    }
    if let Expr::Closure { body, captures, .. } = expr {
        for stmt in body.iter_mut() {
            append_new_args_stmt(stmt, class_name, cap_args, skip_if_present);
        }
        let mut refs = Vec::new();
        let mut visited = std::collections::HashSet::new();
        for stmt in body.iter() {
            crate::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut visited);
        }
        for (_, fresh) in cap_args {
            if refs.contains(fresh) && !captures.contains(fresh) {
                captures.push(*fresh);
            }
        }
        return;
    }
    crate::walker::walk_expr_children_mut(expr, &mut |child| {
        append_new_args_expr(child, class_name, cap_args, skip_if_present)
    });
}

/// The end-of-body append of a capturing class's outer ids to the `new
/// <class_name>(…)` sites of its declaring body. A static field initializer
/// is code of that body (it keeps the outer ids, it is no member), and its
/// expression stands twice: in the body, where the class evaluation runs it,
/// and in the class's own `static_fields`, the one definition of each closure
/// it creates. Both receive the same appends, so a closure in it has one
/// capture layout.
pub(crate) fn append_new_args_in_declaring_body(
    ctx: &mut LoweringContext,
    body: &mut [Stmt],
    class_name: &str,
    cap_args: &[(LocalId, LocalId)],
) {
    for stmt in body.iter_mut() {
        append_new_args_stmt(stmt, class_name, cap_args, true);
    }
    let Some(class) = ctx
        .pending_classes
        .iter_mut()
        .find(|c| c.name == class_name)
    else {
        return;
    };
    for init in class
        .static_fields
        .iter_mut()
        .filter_map(|f| f.init.as_mut())
    {
        append_new_args_expr(init, class_name, cap_args, true);
    }
}

/// Statement-level driver for [`append_new_args_expr`].
pub(crate) fn append_new_args_stmt(
    stmt: &mut Stmt,
    class_name: &str,
    cap_args: &[(LocalId, LocalId)],
    skip_if_present: bool,
) {
    match stmt {
        Stmt::Let { init, .. } => {
            if let Some(e) = init {
                append_new_args_expr(e, class_name, cap_args, skip_if_present);
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) => {
            append_new_args_expr(e, class_name, cap_args, skip_if_present)
        }
        Stmt::Return(opt, _) => {
            if let Some(e) = opt {
                append_new_args_expr(e, class_name, cap_args, skip_if_present);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            append_new_args_expr(condition, class_name, cap_args, skip_if_present);
            for s in then_branch {
                append_new_args_stmt(s, class_name, cap_args, skip_if_present);
            }
            if let Some(eb) = else_branch {
                for s in eb {
                    append_new_args_stmt(s, class_name, cap_args, skip_if_present);
                }
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            append_new_args_expr(condition, class_name, cap_args, skip_if_present);
            for s in body {
                append_new_args_stmt(s, class_name, cap_args, skip_if_present);
            }
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(s) = init {
                append_new_args_stmt(s, class_name, cap_args, skip_if_present);
            }
            if let Some(e) = condition {
                append_new_args_expr(e, class_name, cap_args, skip_if_present);
            }
            if let Some(e) = update {
                append_new_args_expr(e, class_name, cap_args, skip_if_present);
            }
            for s in body {
                append_new_args_stmt(s, class_name, cap_args, skip_if_present);
            }
        }
        Stmt::Labeled { body, .. } => {
            append_new_args_stmt(body, class_name, cap_args, skip_if_present)
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body {
                append_new_args_stmt(s, class_name, cap_args, skip_if_present);
            }
            if let Some(c) = catch {
                for s in &mut c.body {
                    append_new_args_stmt(s, class_name, cap_args, skip_if_present);
                }
            }
            if let Some(fb) = finally {
                for s in fb {
                    append_new_args_stmt(s, class_name, cap_args, skip_if_present);
                }
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            append_new_args_expr(discriminant, class_name, cap_args, skip_if_present);
            for c in cases {
                if let Some(t) = &mut c.test {
                    append_new_args_expr(t, class_name, cap_args, skip_if_present);
                }
                for s in &mut c.body {
                    append_new_args_stmt(s, class_name, cap_args, skip_if_present);
                }
            }
        }
        Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}

/// Wrap every `new <class_name>(…)` in `expr` (nested closures included,
/// patching their capture lists) in an `Expr::ClassEnvStamp` recording the
/// enclosing member's evaluation, held in `eval_id`.
fn stamp_self_new_expr(expr: &mut Expr, class_name: &str, eval_id: LocalId) {
    // A construct the `new`-site lowering already stamped keeps its binding.
    if matches!(expr, Expr::ClassEnvStamp { .. }) {
        return;
    }
    if matches!(expr, Expr::New { class_name: cn, .. } if cn == class_name) {
        let instance = std::mem::replace(expr, Expr::Undefined);
        *expr = Expr::ClassEnvStamp {
            class_name: class_name.to_string(),
            instance: Box::new(instance),
            evaluation: Box::new(Expr::LocalGet(eval_id)),
        };
        return;
    }
    if let Expr::Closure { body, captures, .. } = expr {
        for stmt in body.iter_mut() {
            stamp_self_new_stmt(stmt, class_name, eval_id);
        }
        let mut refs = Vec::new();
        let mut visited = std::collections::HashSet::new();
        for stmt in body.iter() {
            crate::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut visited);
        }
        if refs.contains(&eval_id) && !captures.contains(&eval_id) {
            captures.push(eval_id);
        }
        return;
    }
    crate::walker::walk_expr_children_mut(expr, &mut |child| {
        stamp_self_new_expr(child, class_name, eval_id)
    });
}

/// Statement-level driver for [`stamp_self_new_expr`].
fn stamp_self_new_stmt(stmt: &mut Stmt, class_name: &str, eval_id: LocalId) {
    match stmt {
        Stmt::Let { init, .. } => {
            if let Some(e) = init {
                stamp_self_new_expr(e, class_name, eval_id);
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) => stamp_self_new_expr(e, class_name, eval_id),
        Stmt::Return(opt, _) => {
            if let Some(e) = opt {
                stamp_self_new_expr(e, class_name, eval_id);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            stamp_self_new_expr(condition, class_name, eval_id);
            for s in then_branch {
                stamp_self_new_stmt(s, class_name, eval_id);
            }
            if let Some(eb) = else_branch {
                for s in eb {
                    stamp_self_new_stmt(s, class_name, eval_id);
                }
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            stamp_self_new_expr(condition, class_name, eval_id);
            for s in body {
                stamp_self_new_stmt(s, class_name, eval_id);
            }
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(s) = init {
                stamp_self_new_stmt(s, class_name, eval_id);
            }
            if let Some(e) = condition {
                stamp_self_new_expr(e, class_name, eval_id);
            }
            if let Some(e) = update {
                stamp_self_new_expr(e, class_name, eval_id);
            }
            for s in body {
                stamp_self_new_stmt(s, class_name, eval_id);
            }
        }
        Stmt::Labeled { body, .. } => stamp_self_new_stmt(body, class_name, eval_id),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body {
                stamp_self_new_stmt(s, class_name, eval_id);
            }
            if let Some(c) = catch {
                for s in &mut c.body {
                    stamp_self_new_stmt(s, class_name, eval_id);
                }
            }
            if let Some(fb) = finally {
                for s in fb {
                    stamp_self_new_stmt(s, class_name, eval_id);
                }
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            stamp_self_new_expr(discriminant, class_name, eval_id);
            for c in cases {
                if let Some(t) = &mut c.test {
                    stamp_self_new_expr(t, class_name, eval_id);
                }
                for s in &mut c.body {
                    stamp_self_new_stmt(s, class_name, eval_id);
                }
            }
        }
        Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}
