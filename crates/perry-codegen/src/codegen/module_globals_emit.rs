//! Module-level global + static-class-field emission for `compile_module`.
//!
//! Extracted verbatim from the `compile_module` body (pure code move, no
//! behavior change). Pre-walks every function/method/closure body to find
//! which module-level `let`s escape the entry function (so they must be
//! globalized), emits the backing `@perry_global_*` globals + exported-var
//! getters, and registers/emits the `@perry_static_*` class-field globals.

use std::collections::HashMap;

use perry_hir::Module as HirModule;

use crate::module::LlModule;
use crate::types::DOUBLE;

// Collector and boxing-analysis walkers live in dedicated modules.
use crate::collectors::{collect_closures_in_stmts, collect_let_ids, collect_ref_ids_in_stmts};

// Name-mangling helpers + ImportedClass from the trunk (also via `super::*`).
use super::ImportedClass;
use super::thread_guard::ReadGuard;

/// Result bundle of the module-global + static-field emission pass.
pub(crate) struct ModuleGlobals {
    pub module_globals: HashMap<u32, String>,
    pub module_global_types: HashMap<u32, perry_hir::types::Type>,
    pub module_global_proven_types: HashMap<u32, perry_hir::types::Type>,
    pub static_field_globals: HashMap<(String, String), String>,
    pub module_global_transfers: HashMap<u32, super::global_transfer::GlobalTransfer>,
    pub thread_readable_globals: std::collections::HashSet<u32>,
}

/// A slot that is a thread-local because the program starts Workers.
fn note_worker_slot(llmod: &mut LlModule, symbol: &str) {
    if llmod.program_has_worker {
        llmod.note_agent_slot(symbol, 0, 0);
    }
}

fn guard_static(llmod: &mut LlModule, symbol: &str, class: &str, field: &str) {
    llmod.guard_slot(
        symbol,
        &format!("static field '{class}.{field}'"),
        ReadGuard::Object,
    );
}

/// Runtime kinds established without consulting a TypeScript annotation.
/// This deliberately covers only the module-global values the thread transfer
/// check can safely permit; every unrecognized expression stays hazardous.
pub(crate) fn module_global_runtime_type(
    init: &perry_hir::Expr,
    shared_array_buffer_is_intrinsic: bool,
) -> Option<perry_hir::types::Type> {
    use perry_hir::Expr;
    use perry_hir::types::Type;
    match init {
        Expr::Undefined | Expr::Void(_) => Some(Type::Void),
        Expr::Null => Some(Type::Null),
        Expr::Bool(_) | Expr::Compare { .. } => Some(Type::Boolean),
        Expr::Number(_) | Expr::Integer(_) => Some(Type::Number),
        Expr::BigInt(_) => Some(Type::BigInt),
        Expr::String(_) | Expr::WtfString(_) | Expr::I18nString { .. } | Expr::TypeOf(_) => {
            Some(Type::String)
        }
        Expr::SymbolNew(_) | Expr::SymbolFor(_) | Expr::WellKnownSymbol(_) => Some(Type::Symbol),
        // Compiler-owned allocation HIR establishes these runtime classes
        // independently of the erased binding annotation. Keep module-global
        // facts aligned with `proven_type_from_init`; otherwise a value that
        // becomes global only because a helper references it loses the same
        // constructor proof that a function-local binding retains (#8225).
        Expr::BufferAlloc { .. } | Expr::BufferAllocUnsafe(_) => {
            Some(Type::Named("Buffer".to_string()))
        }
        Expr::Uint8ArrayNew(_) | Expr::Uint8ArrayFrom(_) => {
            Some(Type::Named("Uint8Array".to_string()))
        }
        Expr::TypedArrayNew { kind, .. } | Expr::NativeArenaView { kind, .. } => {
            super::spec_abi::spec_ta_kind_class_name(*kind)
                .map(|class| Type::Named(class.to_string()))
        }
        Expr::NativeArenaAlloc(_) => Some(Type::Named("NativeArenaOwner".to_string())),
        Expr::NativePodView {
            view_type: Some(view_type),
            ..
        } => Some(view_type.clone()),
        Expr::New { class_name, .. }
            if class_name == "SharedArrayBuffer" && shared_array_buffer_is_intrinsic =>
        {
            Some(Type::Named(class_name.clone()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod runtime_type_tests {
    use super::module_global_runtime_type;
    use perry_hir::Expr;
    use perry_hir::types::Type;

    #[test]
    fn symbol_constructors_are_module_global_runtime_proofs() {
        assert_eq!(
            module_global_runtime_type(&Expr::SymbolNew(None), true),
            Some(Type::Symbol)
        );
        assert_eq!(
            module_global_runtime_type(
                &Expr::SymbolFor(Box::new(Expr::String("shared".to_string()))),
                true,
            ),
            Some(Type::Symbol)
        );
    }

    #[test]
    fn an_object_initializer_cannot_inherit_a_symbol_annotation_as_proof() {
        assert_eq!(
            module_global_runtime_type(
                &Expr::Object(vec![("x".to_string(), Expr::Number(1.0))]),
                true,
            ),
            None
        );
    }
}

fn module_shadows_shared_array_buffer_intrinsic(
    hir: &HirModule,
    imported_classes: &[ImportedClass],
    init_lets: &[&perry_hir::Stmt],
) -> bool {
    init_lets.iter().any(|stmt| {
        matches!(
            stmt,
            perry_hir::Stmt::Let { name, .. } if name == "SharedArrayBuffer"
        )
    }) || hir
        .globals
        .iter()
        .any(|global| global.name == "SharedArrayBuffer")
        || hir
            .functions
            .iter()
            .any(|function| function.name == "SharedArrayBuffer")
        || hir
            .classes
            .iter()
            .any(|class| class.name == "SharedArrayBuffer")
        || hir
            .enums
            .iter()
            .any(|enum_decl| enum_decl.name == "SharedArrayBuffer")
        || hir.imports.iter().any(|import| {
            !import.type_only
                && !import.runtime_erased
                && import.specifiers.iter().any(|specifier| match specifier {
                    perry_hir::ImportSpecifier::Named { local, .. }
                    | perry_hir::ImportSpecifier::Default { local }
                    | perry_hir::ImportSpecifier::Namespace { local } => {
                        local == "SharedArrayBuffer"
                    }
                })
        })
        || imported_classes
            .iter()
            .any(|class| class.effective_name() == "SharedArrayBuffer")
}

/// The declarations of `stmts` that can get a slot of the module: top-level
/// ones and those in a `try`, the iterator scaffolding of an array
/// destructuring (`var [a, b] = pair`). A module runs such a body at most once.
/// A `let` in a loop or an `if` is a fresh binding per iteration.
fn collect_init_lets<'a>(stmts: &'a [perry_hir::Stmt], out: &mut Vec<&'a perry_hir::Stmt>) {
    for s in stmts {
        match s {
            perry_hir::Stmt::Let { .. } => out.push(s),
            perry_hir::Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_init_lets(body, out);
                if let Some(c) = catch {
                    collect_init_lets(&c.body, out);
                }
                if let Some(f) = finally {
                    collect_init_lets(f, out);
                }
            }
            _ => {}
        }
    }
}

/// The declarations of the module that can get a slot of it, in program order.
pub(crate) fn slot_declarations(hir: &HirModule) -> Vec<&perry_hir::Stmt> {
    // #10575: a CommonJS module's real top level is the `__perry_cjs_factory`
    // function body, not `hir.init`. When that body was outlined (see
    // `entry_outline::outline_cjs_factory_module`), its cross-chunk `var`s
    // need exactly the same global promotion `hir.init`'s cross-chunk `let`s
    // get. Empty when nothing was outlined from a function body, so this is a
    // no-op for every module that isn't a large CJS bundle.
    let outlined = super::entry_outline::logical_outlined_function_stmts(hir);
    let mut lets = Vec::new();
    for stmt in super::entry_outline::logical_entry_stmts(hir)
        .into_iter()
        .chain(outlined)
    {
        collect_init_lets(std::slice::from_ref(stmt), &mut lets);
    }
    lets
}

/// The variable the module itself means by each name of `declarations`: what an
/// export of that name exports. A `try` or the head of a `for` can declare the
/// same name for itself, before or after the module does. The module has at most
/// one `let` or `const` of a name (`Module::module_lexical_ids`), and next to it
/// no `var`; a `var` or a binding lowering makes is the one not lexical.
pub(crate) fn module_bindings<'a>(
    hir: &HirModule,
    declarations: &[&'a perry_hir::Stmt],
) -> HashMap<&'a str, u32> {
    let mut bindings: HashMap<&str, (u8, u32)> = HashMap::new();
    for declaration in declarations {
        let perry_hir::Stmt::Let {
            id, name, lexical, ..
        } = declaration
        else {
            continue;
        };
        let rank = match (hir.module_lexical_ids.contains(id), lexical) {
            (true, _) => 0,
            (false, false) => 1,
            (false, true) => 2,
        };
        let binding = bindings.entry(name).or_insert((rank, *id));
        if rank < binding.0 {
            *binding = (rank, *id);
        }
    }
    bindings
        .into_iter()
        .map(|(name, (_, id))| (name, id))
        .collect()
}

/// The value of each file-level binding of a module with top-level await that is
/// stored once. The declarator of such a module is a store in its async body
/// (`perry_transform::async_module`), so the binding itself has no initializer.
///
/// Until that store the binding holds `undefined` or its dead zone: a value here
/// says what a thread may load, and is no proof of the binding's type.
fn stored_once(hir: &HirModule) -> HashMap<u32, &perry_hir::Expr> {
    use perry_hir::Expr;
    if hir.async_init_function.is_none() {
        return HashMap::new();
    }
    let mut values = HashMap::new();
    let mut other_writes = std::collections::HashSet::new();
    perry_hir::tdz_check::for_each_module_expr(hir, &mut |expr| match expr {
        Expr::LocalSet(id, value) => {
            if values.insert(*id, value.as_ref()).is_some() {
                other_writes.insert(*id);
            }
        }
        Expr::Update { id, .. }
        | Expr::WithSet {
            fallback: perry_hir::WithSetFallback::Local(id),
            ..
        } => {
            other_writes.insert(*id);
        }
        _ => {}
    });
    values.retain(|id, _| !other_writes.contains(id));
    values
}

/// May a thread load the value of `init`, stored once by a module with top-level
/// await, out of the binding's slot? A String or BigInt goes through its transfer
/// plan, which publishes once: only a `const` is stored once in every run.
fn stored_once_type(
    init: &perry_hir::Expr,
    mutable: bool,
    shared_array_buffer_is_intrinsic: bool,
) -> Option<perry_hir::types::Type> {
    use perry_hir::types::Type;
    module_global_runtime_type(init, shared_array_buffer_is_intrinsic)
        .filter(|ty| !mutable || !matches!(ty, Type::String | Type::BigInt))
}

/// The file-level variables, declared by `lets`, whose slot a thread may load:
/// declared once, stored once, and never an object. The driver's refusal and the
/// generated guards both come from here.
fn thread_readable_variables(
    hir: &HirModule,
    lets: &[&perry_hir::Stmt],
    shared_array_buffer_is_intrinsic: bool,
) -> std::collections::HashSet<u32> {
    let reassigned = crate::collectors::reassigned_locals_in_module(hir);
    let stored_once = stored_once(hir);
    let mut readable = HashMap::new();
    for stmt in lets {
        if let perry_hir::Stmt::Let {
            id, init, mutable, ..
        } = stmt
        {
            let ty = match init {
                Some(init) if !reassigned.contains(id) => {
                    module_global_runtime_type(init, shared_array_buffer_is_intrinsic)
                }
                None => stored_once.get(id).and_then(|init| {
                    stored_once_type(init, *mutable, shared_array_buffer_is_intrinsic)
                }),
                Some(_) => None,
            };
            let plain =
                ty.is_some_and(|ty| crate::lower_call::is_thread_transferable_global_type(&ty));
            readable
                .entry(*id)
                .and_modify(|readable| *readable = false)
                .or_insert(plain);
        }
    }
    readable.retain(|_, readable| *readable);
    readable.into_keys().collect()
}

/// The file-level variables that the closure given to a perry/thread primitive
/// may not read (`lower_call::hazardous_module_global_ids`), for the driver,
/// which can name the source line.
pub fn thread_refused_variables(hir: &HirModule) -> std::collections::HashSet<u32> {
    let mut lets = Vec::new();
    collect_init_lets(&hir.init, &mut lets);
    let readable = thread_readable_variables(hir, &lets, true);
    lets.into_iter()
        .filter_map(|stmt| match stmt {
            perry_hir::Stmt::Let { id, .. } => Some(*id),
            _ => None,
        })
        .filter(|id| !readable.contains(id) && !hir.classic_for_lexical_bindings.contains(id))
        .collect()
}

/// Emit module-level globals (with exported-var getters) and static-class-field
/// globals. `compile_time_constants` supplies init values for known synthetic
/// consts (`__platform__`, `__plugins__`).
/// End a getter whose entry block computed `value`: return it, or throw the
/// TDZ ReferenceError for `binding` (a string constant and its length) while
/// it still holds the dead-zone sentinel (#11826).
fn emit_tdz_checked_return(
    getter: &mut crate::function::LlFunction,
    value: &str,
    binding: &(String, usize),
) {
    use crate::types::{I32, I64, PTR};
    let throw_label = getter.create_block("tdz").label.clone();
    let ok_label = getter.create_block("ok").label.clone();
    let entry = getter.block_mut(0).unwrap();
    let bits = entry.bitcast_double_to_i64(value);
    let is_tdz = entry.icmp_eq(I64, &bits, crate::nanbox::TAG_TDZ_I64);
    entry.cond_br(&is_tdz, &throw_label, &ok_label);
    let throw = getter.block_mut(1).unwrap();
    let text = throw.call(
        I64,
        "js_string_from_bytes",
        &[
            (PTR, &format!("@{}", binding.0)),
            (I32, &binding.1.to_string()),
        ],
    );
    let name = throw.call(DOUBLE, "js_nanbox_string", &[(I64, &text)]);
    throw.call(DOUBLE, perry_hir::tdz_check::TDZ_THROW, &[(DOUBLE, &name)]);
    throw.unreachable();
    getter.block_mut(2).unwrap().ret(DOUBLE, value);
}

/// Where the getters of an exported binding read it.
struct ExportedSlot<'a> {
    /// The global, or the accessor of a transferred one.
    load: Result<String, String>,
    /// The name to throw with while the binding is in its dead zone.
    tdz_name: Option<&'a str>,
}

/// Emit the getter `name` of an exported binding. `mark_held`: the reader can
/// keep the value, so a later append must not grow the string in place.
fn emit_slot_getter(llmod: &mut LlModule, name: &str, slot: &ExportedSlot<'_>, mark_held: bool) {
    // #11826: an importer reading a binding that is still in its dead zone (an
    // import cycle) throws.
    let tdz_name = slot.tdz_name.map(|name| llmod.add_string_constant(name));
    let getter = llmod.define_function(name, DOUBLE, vec![]);
    let _ = getter.create_block("entry");
    let blk = getter.block_mut(0).unwrap();
    let val = match &slot.load {
        Ok(global) => blk.load(DOUBLE, global),
        Err(accessor) => blk.call(DOUBLE, accessor, &[]),
    };
    if mark_held {
        blk.call_void("js_string_addref_if_heap_string", &[(DOUBLE, &val)]);
    }
    match tdz_name {
        Some(binding) => emit_tdz_checked_return(getter, &val, &binding),
        None => blk.ret(DOUBLE, &val),
    }
}

/// What decides the storage of a module global.
pub(crate) struct GlobalTraits<'a> {
    pub(crate) cjs_property_exports: &'a super::cjs_exports::PropertyExports,
    pub(crate) string_appends: &'a crate::collectors::StringAppendLocals,
    pub(crate) thread_transfer: bool,
    pub(crate) cteval_weak: bool,
}

pub(crate) fn emit_module_globals(
    llmod: &mut LlModule,
    hir: &HirModule,
    imported_classes: &[ImportedClass],
    class_ids: &HashMap<String, u32>,
    compile_time_constants: &HashMap<u32, f64>,
    module_prefix: &str,
    GlobalTraits {
        cjs_property_exports,
        string_appends,
        thread_transfer,
        cteval_weak,
    }: GlobalTraits<'_>,
) -> ModuleGlobals {
    // Module-level globals registry. Pre-walk:
    //   1. Collect every LocalId referenced from any function or method
    //      body (LocalGet / LocalSet / Update). Those that aren't a
    //      function/method's own param or Let must be module-level.
    //   2. Walk hir.init's top-level Lets and globalize ONLY the ones in
    //      that set. Lets that are only referenced from main itself stay
    //      as cheap stack alloca (preserves perf for the bench
    //      benchmarks that don't share state with helper functions).
    let mut referenced_from_fn: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // #11826: bindings a TDZ check names live in a global seeded with the
    // dead-zone sentinel, wherever the check ended up.
    let tdz_seeded = perry_hir::tdz_check::checked_ids(hir);
    referenced_from_fn.extend(tdz_seeded.iter().copied());
    // Live CJS value getters read the namespace even after its synthetic
    // snapshot initializers have been removed.
    referenced_from_fn.extend(cjs_property_exports.values().map(|(id, _)| *id));
    // Helper that handles "params + lets define a scope, refs minus
    // defines flow out". Used for every function/method/closure body.
    let scan_body = |params: &[perry_hir::Param],
                     body: &[perry_hir::Stmt],
                     out: &mut std::collections::HashSet<u32>| {
        let mut local_defs: std::collections::HashSet<u32> = params.iter().map(|p| p.id).collect();
        collect_let_ids(body, &mut local_defs);
        let mut refs: std::collections::HashSet<u32> = std::collections::HashSet::new();
        collect_ref_ids_in_stmts(body, &mut refs);
        for r in refs {
            if !local_defs.contains(&r) {
                out.insert(r);
            }
        }
    };
    for f in &hir.functions {
        scan_body(&f.params, &f.body, &mut referenced_from_fn);
    }
    for c in &hir.classes {
        for m in &c.methods {
            scan_body(&m.params, &m.body, &mut referenced_from_fn);
        }
        if let Some(ctor) = &c.constructor {
            scan_body(&ctor.params, &ctor.body, &mut referenced_from_fn);
        }
        // Issue #2310 — static methods, getters/setters, and
        // (static) field initializers were missing here, so a
        // module-level `let n = 0; class C { static bump() { return
        // n++; } }` left `n` un-globalized — codegen routed `n++` to
        // a local alloca whose value was never observed by anything
        // outside the static method, and reads via
        // `_cjs.C.bump()` came back 0 every call. Including these
        // bodies in the reference scan lets the `referenced_from_fn`
        // → `module_globals` promotion below catch the same pattern
        // as instance methods.
        for sm in &c.static_methods {
            scan_body(&sm.params, &sm.body, &mut referenced_from_fn);
        }
        for member in &c.computed_members {
            scan_body(
                &member.function.params,
                &member.function.body,
                &mut referenced_from_fn,
            );
        }
        for (_, getter_fn) in &c.getters {
            scan_body(&getter_fn.params, &getter_fn.body, &mut referenced_from_fn);
        }
        for (_, setter_fn) in &c.setters {
            scan_body(&setter_fn.params, &setter_fn.body, &mut referenced_from_fn);
        }
        // Field initializers are evaluated inside the constructor —
        // most carry module-global refs only when they're closures
        // (already walked by the closure pass below). Wrap each init
        // expression as a synthetic `Stmt::Expr` so direct refs (like
        // `static seed = RANDOM_POOL_SIZE`) also surface here.
        for field in &c.fields {
            if let Some(init) = &field.init {
                scan_body(
                    &[],
                    &[perry_hir::Stmt::Expr(init.clone())],
                    &mut referenced_from_fn,
                );
            }
        }
        for field in &c.static_fields {
            if let Some(init) = &field.init {
                scan_body(
                    &[],
                    &[perry_hir::Stmt::Expr(init.clone())],
                    &mut referenced_from_fn,
                );
            }
        }
    }
    // Also walk every closure body. A self-referencing recursive
    // closure (`let f = (n) => f(n-1)`) needs `f` to be globalized
    // so the closure body can see the live storage instead of a
    // stale snapshot. Without this, the closure auto-capture sees
    // `f` is not yet declared and bails with "local not in scope".
    {
        let mut closures: Vec<(perry_hir::types::FuncId, perry_hir::Expr)> = Vec::new();
        let mut seen: std::collections::HashSet<perry_hir::types::FuncId> =
            std::collections::HashSet::new();
        for f in &hir.functions {
            collect_closures_in_stmts(&f.body, &mut seen, &mut closures);
        }
        for c in &hir.classes {
            for m in &c.methods {
                collect_closures_in_stmts(&m.body, &mut seen, &mut closures);
            }
            for (_, getter_fn) in &c.getters {
                collect_closures_in_stmts(&getter_fn.body, &mut seen, &mut closures);
            }
            for (_, setter_fn) in &c.setters {
                collect_closures_in_stmts(&setter_fn.body, &mut seen, &mut closures);
            }
            for sm in &c.static_methods {
                collect_closures_in_stmts(&sm.body, &mut seen, &mut closures);
            }
            for member in &c.computed_members {
                collect_closures_in_stmts(&member.function.body, &mut seen, &mut closures);
            }
            if let Some(ctor) = &c.constructor {
                collect_closures_in_stmts(&ctor.body, &mut seen, &mut closures);
            }
            // Class field initializers (`private foo = (x) => this.bar(x)`) are
            // hoisted into the constructor at codegen time via
            // `apply_field_initializers_recursive`, so any closure literal inside
            // an `init` expression gets a `js_closure_alloc(@perry_closure_*)`
            // emission. We must walk the inits too, otherwise the body never
            // gets compiled and clang errors with "use of undefined value" (#261).
            for field in &c.fields {
                if let Some(init) = &field.init {
                    collect_closures_in_stmts(
                        &[perry_hir::Stmt::Expr(init.clone())],
                        &mut seen,
                        &mut closures,
                    );
                }
            }
            // #338: same gap as the main compile loop — static field inits
            // (`static make = (x) => ...`) need walking so the global-
            // detection pre-walk sees their captures and globalises any
            // module-level lets the closure body references.
            for field in &c.static_fields {
                if let Some(init) = &field.init {
                    collect_closures_in_stmts(
                        &[perry_hir::Stmt::Expr(init.clone())],
                        &mut seen,
                        &mut closures,
                    );
                }
            }
        }
        collect_closures_in_stmts(&hir.init, &mut seen, &mut closures);
        for (_, closure_expr) in &closures {
            if let perry_hir::Expr::Closure { params, body, .. } = closure_expr {
                scan_body(params, body, &mut referenced_from_fn);
            }
        }
    }

    let mut module_globals: HashMap<u32, String> = HashMap::new();
    // Module global types: propagated to every FnCtx so functions that
    // access module globals (via LocalGet/LocalSet) see the correct
    // declared type. Without this, `editorInstance` (Named("Editor"))
    // in render.ts has its type only in the entry function's FnCtx,
    // so method calls in other functions fall through to the generic
    // dispatch instead of the class method registry.
    let mut module_global_types: HashMap<u32, perry_hir::types::Type> = HashMap::new();
    let mut module_global_proven_types: HashMap<u32, perry_hir::types::Type> = HashMap::new();
    // `exported_objects` contains both sides of renamed exports. Storage is
    // owned by the local binding; deriving this set from the flat list can
    // globalize an unrelated local that happens to have the public name.
    let exported_object_names: std::collections::HashSet<&str> =
        hir.exported_objects.iter().map(String::as_str).collect();
    let exported_var_names: std::collections::HashSet<String> = hir
        .exports
        .iter()
        .filter_map(|export| match export {
            perry_hir::Export::Named { local, exported }
                if exported_object_names.contains(local.as_str())
                    || exported_object_names.contains(exported.as_str()) =>
            {
                Some(local.clone())
            }
            _ => None,
        })
        .collect();
    let outlined_entry_globals = super::entry_outline::outlined_entry_global_let_ids(hir);
    let init_lets = slot_declarations(hir);
    let bindings = module_bindings(hir, &init_lets);
    // `Expr::New { class_name }` does not retain whether an unqualified name
    // came from the intrinsic or a same-named runtime binding. Mirror HIR's
    // `shadows_unqualified_global` categories here, plus the module-level HIR
    // forms available to codegen, and keep the worker-transfer proof
    // conservative whenever the constructor's provenance is ambiguous.
    let shared_array_buffer_is_intrinsic =
        !module_shadows_shared_array_buffer_intrinsic(hir, imported_classes, &init_lets);
    let let_counts = init_lets.iter().fold(HashMap::new(), |mut counts, stmt| {
        if let perry_hir::Stmt::Let { id, .. } = stmt {
            *counts.entry(*id).or_insert(0usize) += 1;
        }
        counts
    });
    let reassigned = crate::collectors::reassigned_locals_in_module(hir);
    let stored_once = stored_once(hir);
    let thread_readable_globals =
        thread_readable_variables(hir, &init_lets, shared_array_buffer_is_intrinsic);
    let append_exports = crate::collectors::exported_append_targets(hir);
    #[cfg(test)]
    let admit_reassigned =
        std::env::var("PERRY_B4_SABOTAGE").ok().as_deref() == Some("reassigned_admit");
    #[cfg(not(test))]
    let admit_reassigned = false;
    let mut module_global_transfers: HashMap<u32, super::global_transfer::GlobalTransfer> =
        HashMap::new();
    // The same plans in slot order: their entries in the module's per-agent block.
    let mut transfer_slots: Vec<super::global_transfer::GlobalTransfer> = Vec::new();
    // CJS live getters read the namespace object, not the binding's slot.
    let cjs_live_ids: std::collections::HashSet<u32> =
        cjs_property_exports.values().map(|(id, _)| *id).collect();
    for s in init_lets {
        if let perry_hir::Stmt::Let {
            id,
            name,
            ty,
            init,
            mutable,
            ..
        } = s
        {
            // Always record the declared type for module-level lets
            // so all functions see it (not just the entry function).
            if !matches!(ty, perry_hir::types::Type::Any) {
                module_global_types.insert(*id, ty.clone());
            }
            if let Some(proven) = init
                .as_ref()
                .filter(|_| {
                    let_counts.get(id) == Some(&1) && (admit_reassigned || !reassigned.contains(id))
                })
                .and_then(|init| module_global_runtime_type(init, shared_array_buffer_is_intrinsic))
            {
                module_global_proven_types.insert(*id, proven);
            }
            let stored = stored_once
                .get(id)
                .filter(|_| init.is_none() && let_counts.get(id) == Some(&1));
            let stored_type = stored.and_then(|init| {
                stored_once_type(init, *mutable, shared_array_buffer_is_intrinsic)
            });
            if hir.async_init_function.is_some()
                || outlined_entry_globals.contains(id)
                || (referenced_from_fn.contains(id)
                    && !hir.classic_for_lexical_bindings.contains(id))
                || exported_var_names.contains(name)
                // Object model §3.6: a prototype born on its carried layout,
                // whose word every family add on its chain compares.
                || crate::layout_desc::create_families::binding_needs_global(*id)
            {
                // A `var` redeclared at module scope (`var x = …; … var x = …;`)
                // lowers to multiple `Stmt::Let` sharing the SAME id. The backing
                // global (and any exported getter) is keyed by that id, so emit it
                // exactly once — a second `add_global` for the same symbol is an
                // LLVM "redefinition of global" hard error. Captured + redeclared
                // module vars are the trigger (e.g. test262 capability tests).
                if module_globals.contains_key(id) {
                    continue;
                }
                // Use external linkage for exported vars so other
                // modules can reference them. Internal for the rest.
                let is_exported =
                    exported_var_names.contains(name) && bindings.get(name.as_str()) == Some(id);
                let global_name = format!("perry_global_{}__{}", module_prefix, id);
                // Use the compile-time constant value if one was registered
                // (e.g., __platform__, __plugins__). Otherwise default to 0.0.
                let init_value = if tdz_seeded.contains(id) {
                    // Every read that can run before the declarator checks for
                    // this sentinel; the declarator's store replaces it.
                    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_TDZ))
                } else if let Some(cv) = compile_time_constants.get(id) {
                    format!("{:.1}", cv)
                } else {
                    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                };
                // Use default (external) linkage for ALL module globals.
                // `internal` linkage lets clang -O3 assume the global cannot
                // be written outside this translation unit, causing it to
                // constant-fold reads to 0.0. With external
                // linkage, the optimizer can't make cross-TU assumptions.
                // The module-unique name (perry_global_<prefix>__N)
                // prevents symbol collisions across modules.
                // #10399: written by module init -> per-thread when the
                // program has a Worker.
                if cteval_weak {
                    // CTEVAL: the image unit's definition replaces this one
                    // when the module is imaged (`codegen::cteval`).
                    llmod.add_weak_global(&global_name, DOUBLE, &init_value);
                } else {
                    llmod.add_module_state_global(&global_name, DOUBLE, &init_value);
                }
                module_globals.insert(*id, global_name.clone());

                // Immutable-leaf transfer (perry/thread): exactly one
                // initializer (or the one store of a `const` that top-level
                // await moved into the async body), no later write anywhere in the module (the same
                // facts that gate `module_global_proven_types`), the ordinary
                // `undefined` initial value, and an initializer that can
                // structurally produce a String/BigInt.
                let transfer = (thread_transfer
                    && let_counts.get(id) == Some(&1)
                    && (!reassigned.contains(id) || stored.is_some() && !mutable)
                    && !compile_time_constants.contains_key(id)
                    && !tdz_seeded.contains(id)
                    && !cjs_live_ids.contains(id)
                    && !hir.classic_for_lexical_bindings.contains(id)
                    && init.as_ref().or(stored.copied()).is_some_and(|init| {
                        super::global_transfer::may_hold_leaf(
                            init,
                            module_global_proven_types.get(id).or(stored_type.as_ref()),
                        )
                    }))
                .then(|| {
                    super::global_transfer::GlobalTransfer::new(
                        module_prefix,
                        *id,
                        transfer_slots.len() as u32,
                    )
                });
                // A transferred leaf never comes out of the slot itself; what
                // does is another heap kind.
                let free = thread_readable_globals.contains(id);
                llmod.guard_slot(
                    &global_name,
                    &format!("file-level variable '{name}'"),
                    if free {
                        ReadGuard::Free
                    } else {
                        ReadGuard::Heap
                    },
                );
                note_worker_slot(llmod, &global_name);
                if let Some(transfer) = &transfer {
                    transfer_slots.push(transfer.clone());
                    module_global_transfers.insert(*id, transfer.clone());
                }

                // For exported variables, also emit a trivial getter
                // function `perry_fn_<prefix>__<name>` that returns
                // the global. The ExternFuncRef wrapper in importing
                // modules calls this symbol — without it, exported
                // constants (like `export const Key = { ... }`) cause
                // linker errors because the wrapper tries to call a
                // function that doesn't exist.
                // Skip the getter for names that are also functions — the
                // compiled function body will provide the correct symbol.
                // Without this, `export function isSetupComplete()` gets
                // a trivial getter that wraps a broken _i64 stub (returns 0)
                // instead of the real function that reads the module global.
                let is_also_function = hir
                    .functions
                    .iter()
                    .any(|f| f.is_exported && f.name == *name);
                // Also skip the value-getter when this name is already an
                // exported function alias (e.g. `export const async = _async`
                // or `export { _void as void }`). For those the #460 forwarding
                // wrapper below emits a `perry_fn_<modprefix>__<name>`
                // definition that actually calls the underlying function;
                // emitting a getter here on top would be a redef and is
                // semantically wrong (it'd return the closure value instead
                // of invoking it).
                let is_function_alias = hir.exported_functions.iter().any(|(exp, _)| exp == name)
                    || hir.exports.iter().any(|export| match export {
                        perry_hir::Export::Named { local, exported } if local == name => hir
                            .exported_functions
                            .iter()
                            .any(|(function_export, _)| function_export == exported),
                        _ => false,
                    });
                if is_exported && !is_also_function && !is_function_alias {
                    let public_names: std::collections::BTreeSet<&str> = hir
                        .exports
                        .iter()
                        .filter_map(|export| match export {
                            perry_hir::Export::Named { local, exported } if local == name => {
                                Some(exported.as_str())
                            }
                            _ => None,
                        })
                        .collect();

                    let appended = string_appends.is_append_target(id);
                    let slot = ExportedSlot {
                        load: match &transfer {
                            Some(transfer) => Err(transfer.accessor.clone()),
                            None => Ok(format!("@{global_name}")),
                        },
                        tdz_name: tdz_seeded.contains(id).then(|| {
                            perry_hir::lower::class_tdz::class_of_binding(name)
                                .unwrap_or(name.as_str())
                        }),
                    };
                    // #460: also emit a duplicate getter under any renamed
                    // export targeting this local. `export { _await as await }`
                    // means consumers compute the callee symbol from the
                    // exported name `await` — without an alias getter the
                    // link fails on `_perry_fn_<mod>__<keyword>`. The wrapper
                    // returns the same global value the local-name getter
                    // returns; callers that invoke it as a function get the
                    // closure handle (matching status quo for non-renamed
                    // `export const f = aFunctionRef` exports).
                    for public_name in public_names {
                        let getter_name = crate::symbol_names::function(module_prefix, public_name);
                        if !llmod.has_function(&getter_name) {
                            if let Some((object_id, property)) = cjs_property_exports.get(name) {
                                super::cjs_exports::emit_getter(
                                    llmod,
                                    &getter_name,
                                    module_prefix,
                                    *object_id,
                                    property,
                                );
                            } else {
                                emit_slot_getter(llmod, &getter_name, &slot, appended);
                            }
                        }
                        let unmarked =
                            crate::symbol_names::unmarked_getter(module_prefix, public_name);
                        if append_exports.contains(public_name) && !llmod.has_function(&unmarked) {
                            emit_slot_getter(llmod, &unmarked, &slot, false);
                        }

                        // Re-export origin metadata can instead preserve the
                        // raw LOCAL spelling (`export { $i as filesFilter }`).
                        // Forward that spelling to the same public getter too.
                        let local_getter_name = crate::symbol_names::function(module_prefix, name);
                        if local_getter_name != getter_name
                            && !llmod.has_function(&local_getter_name)
                        {
                            let alias = llmod.define_function(&local_getter_name, DOUBLE, vec![]);
                            let _ = alias.create_block("entry");
                            let blk = alias.block_mut(0).unwrap();
                            let val = blk.call(DOUBLE, &getter_name, &[]);
                            blk.ret(DOUBLE, &val);
                        }
                    }
                }
            }
        }
    }
    super::global_transfer::emit_storage(llmod, &transfer_slots);
    // Locals another module's global backs: that module defines, roots and
    // stores it.
    for g in &hir.imported_globals {
        let from = super::sanitize(&g.module);
        let global_name = format!("perry_global_{from}__{}", g.origin);
        llmod.add_external_module_state_global(&global_name, DOUBLE);
        llmod.guard_slot(
            &global_name,
            &format!("a file-level variable of module '{}'", g.module),
            ReadGuard::Heap,
        );
        module_globals.insert(g.id, global_name);
        if g.ty != perry_hir::types::Type::Any {
            module_global_types.insert(g.id, g.ty.clone());
        }
    }

    // Phase E: register and emit static class fields as module globals.
    // Each `static foo: T = init` becomes `@perry_static_<modprefix>__
    // <class>__<field>` initialized to `undefined`. The init expression runs
    // in compile_module_entry's main/init function before user code.
    let mut static_field_globals: HashMap<(String, String), String> = HashMap::new();
    // Track which `@perry_static_*` globals we've already emitted (defining or
    // external) so a repeated symbol — a duplicate static field name within one
    // class (#5345), or the same imported class pulled in twice — never emits a
    // second LLVM global, which clang rejects as a redefinition.
    let mut external_globals_emitted: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    for c in &hir.classes {
        for sf in &c.static_fields {
            // Computed-key static fields (`static [Symbol.for(...)] = init`)
            // are stored in a runtime side table at the class's evaluation;
            // they don't get a string-named global. Refs #420, #894.
            if sf.key_expr.is_some() {
                continue;
            }
            let name = crate::symbol_names::static_member(module_prefix, &c.name, &sf.name);
            // External linkage so importing modules can reference the same
            // global. Static class fields are spec-level shared state across
            // the whole program (same `Symbol.X` value seen everywhere); they
            // must be a single defining global, not per-module copies.
            // Refs #420: drizzle's `Sub extends Base` reads `[Base.Symbol.X]`
            // when Sub is in a different file from Base; without external
            // linkage, the importing module's `StaticFieldGet { Base, Symbol }`
            // had no symbol to resolve and silently produced 0.0.
            //
            // #5345: a class may declare the SAME static field name twice
            // (`static f = 'a'; static f = this.f + 'b';`) — both initializers
            // run in declaration order against one shared slot (last write
            // wins). They mangle to the same global symbol, so emit the
            // defining global only once; clang rejects a redefined `@…__f`.
            // The init loop still walks every `c.static_fields` entry, so both
            // assignments execute against this single slot.
            if external_globals_emitted.insert(name.clone()) {
                // #10399: static class fields are written by module init.
                // `undefined` until the field's definition: an earlier read
                // (`static a = C.b; static b = 1;`) finds no own property.
                // Detached where that read finds a static accessor.
                let unset = if c.static_accessor_names.contains(&sf.name) {
                    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_HOLE))
                } else {
                    "0x7FFC000000000001".to_string()
                };
                llmod.add_module_state_global(&name, DOUBLE, &unset);
                guard_static(llmod, &name, &c.name, &sf.name);
                note_worker_slot(llmod, &name);
            }
            static_field_globals.insert((c.name.clone(), sf.name.clone()), name);
        }
    }
    // Class capture environments (`Expr::ClassEnvGet`/`ClassEnvSet`): one
    // module-state global per published slot, filed under a key no static
    // field can spell so the GC-root registration and every lowering context
    // pick them up with the static fields. Starts `undefined`; the class
    // evaluation (`RegisterClassCaptures` / `ClassExprFresh`) and the
    // constructor fill it.
    for c in &hir.classes {
        let (slots, guarded) = crate::expr::class_env::class_env_layout(c);
        let class_id = class_ids.get(&c.name).copied().unwrap_or(0);
        let captures = |name: &str| perry_hir::cap_fields::is_cap_field_name(name);
        let constructor = c.constructor.iter().flat_map(|f| &f.params);
        if slots > 0
            || c.fields.iter().any(|f| captures(&f.name))
            || constructor.into_iter().any(|p| captures(&p.name))
        {
            llmod.note_agent_slot("", class_id, -2);
        }
        if guarded {
            // 0.0 = one evaluation so far; the runtime writes 1.0 on a second.
            let name = crate::symbol_names::class_environment(module_prefix, &c.name, "state");
            if external_globals_emitted.insert(name.clone()) {
                llmod.add_agent_global(&name, DOUBLE, "0.0");
                llmod.note_agent_slot(&name, class_id, -1);
            }
            static_field_globals.insert(
                (c.name.clone(), perry_hir::cap_fields::class_env_state_key()),
                name,
            );
        }
        let slot = |index| crate::symbol_names::class_environment(module_prefix, &c.name, index);
        llmod.guard_agent_slots(
            (0..slots).map(slot).collect(),
            &format!("a variable that class '{}' captured", c.name),
        );
        for index in 0..slots {
            let name = slot(index);
            if external_globals_emitted.insert(name.clone()) {
                llmod.add_agent_global(&name, DOUBLE, "0x7FFC000000000001");
                llmod.note_agent_slot(&name, class_id, index as i32);
            }
            static_field_globals.insert(
                (
                    c.name.clone(),
                    perry_hir::cap_fields::class_env_slot_key(index),
                ),
                name,
            );
        }
    }
    // Register foreign static-field globals from imported classes. The source
    // module emits the defining external global (above); the consumer just
    // declares a reference and adds it to its own `static_field_globals` map
    // so `Expr::StaticFieldGet/Set` lowering finds it.
    // (external_globals_emitted is declared above, shared with the local-class
    // loop, to avoid double-declarations.)
    for ic in imported_classes {
        let effective_name = ic.effective_name();
        // Skip imported-class entries whose source matches this module's
        // prefix — the local-class loop above already emitted the defining
        // global. Re-declaring as external would produce a duplicate-symbol
        // error in the LLVM IR (clang rejects `@x = global` next to `@x =
        // external global`). Same-named local classes also win.
        if ic.source_prefix == module_prefix {
            // Still register in the static_field_globals map so HIR lookups
            // by the imported alias resolve to the local definition.
            for sf_name in &ic.static_field_names {
                let key = (effective_name.clone(), sf_name.clone());
                static_field_globals.entry(key).or_insert_with(|| {
                    crate::symbol_names::static_member(module_prefix, &ic.name, sf_name)
                });
            }
            continue;
        }
        if hir.classes.iter().any(|c| c.name == ic.name) {
            continue;
        }
        for sf_name in &ic.static_field_names {
            let global_name =
                crate::symbol_names::static_member(&ic.source_prefix, &ic.name, sf_name);
            // Declare external (not define) — the source module owns the
            // defining global. Skip if already declared (multiple imports of
            // the same class).
            if external_globals_emitted.insert(global_name.clone()) {
                llmod.add_external_module_state_global(&global_name, DOUBLE);
                guard_static(llmod, &global_name, &ic.name, sf_name);
            }
            // Register under both the alias (if any) and the source name so
            // either resolves.
            static_field_globals.insert(
                (effective_name.clone(), sf_name.clone()),
                global_name.clone(),
            );
            if ic.namespace.is_none() && effective_name != ic.name {
                static_field_globals.insert((ic.name.clone(), sf_name.clone()), global_name);
            }
        }
    }

    ModuleGlobals {
        module_globals,
        module_global_types,
        module_global_proven_types,
        static_field_globals,
        module_global_transfers,
        thread_readable_globals,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::types::Type;
    use perry_hir::{Expr, Function, Module, Stmt};

    #[test]
    fn shared_array_buffer_provenance_rejects_let_and_function_bindings() {
        let mut let_module = Module::new("sab_let_shadow.ts");
        let_module.init.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "SharedArrayBuffer".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Undefined),
        });
        let init_lets = vec![&let_module.init[0]];
        assert!(module_shadows_shared_array_buffer_intrinsic(
            &let_module,
            &[],
            &init_lets,
        ));

        let mut function_module = Module::new("sab_function_shadow.ts");
        function_module.functions.push(Function {
            byte_offset: 0,
            id: 2,
            name: "SharedArrayBuffer".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body: Vec::new(),
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        });
        assert!(module_shadows_shared_array_buffer_intrinsic(
            &function_module,
            &[],
            &[],
        ));
    }

    /// The getter of an export reads the module's variable, whichever block
    /// declares the same name for itself.
    #[test]
    fn an_export_reads_the_variable_of_the_module() {
        let outer = "export const v = [1, 2, 3]; export let n = 1; n += 1; export var w = [4];";
        let inner = "try { const v = [9]; let n = 5; n += 1; let w = [8, 8]; console.log(v, n, w); } catch {}\n\
                     for (let v = 0, n = 2; v < n; v++) console.log(v);";
        for source in [format!("{inner}\n{outer}"), format!("{outer}\n{inner}")] {
            let ast = perry_parser::parse_typescript(&source, "exporter.ts").unwrap();
            let hir = perry_hir::lower_module(&ast, "exporter.ts", "exporter.ts").unwrap();
            let declarations = slot_declarations(&hir);
            let bindings = module_bindings(&hir, &declarations);
            let ir = crate::compile_module(
                &hir,
                crate::CompileOptions {
                    emit_ir_only: true,
                    ..Default::default()
                },
            )
            .unwrap();
            let ir = String::from_utf8(ir).unwrap();
            for (name, elements) in [("v", Some(3)), ("n", None), ("w", Some(1))] {
                let same_name: Vec<_> = declarations
                    .iter()
                    .filter_map(|s| match s {
                        Stmt::Let {
                            id, name: n, init, ..
                        } if n == name => Some((*id, init)),
                        _ => None,
                    })
                    .collect();
                assert!(same_name.len() > 1, "{name}: {same_name:?}");
                let id = bindings[name];
                if let Some(elements) = elements {
                    assert!(
                        same_name.iter().any(|(other, init)| *other == id
                            && matches!(init, Some(Expr::Array(items, _)) if items.len() == elements)),
                        "{name} is {id} of {same_name:?}"
                    );
                }
                let getter = crate::symbol_names::function("exporter_ts", name);
                let body = ir
                    .split("\ndefine ")
                    .find(|f| f.contains(&format!("@{getter}(")))
                    .unwrap_or_else(|| panic!("no getter {getter}"));
                let body = body.split("\n}").next().unwrap();
                let reads = |c: &str| body.contains(&format!("@perry_global_exporter_ts__{id}{c}"));
                assert!(
                    [",", "\n", " "].into_iter().any(reads),
                    "{getter} does not read {id}:\n{body}"
                );
            }
        }
    }
}
