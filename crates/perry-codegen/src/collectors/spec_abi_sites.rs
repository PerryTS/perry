//! Representation-selection Phase 2 (RFC `docs/representation-selection-rfc.md`
//! §5.4): whole-module, ctx-free pre-pass that derives **call-site
//! representation judgments** for direct user-function calls, so codegen can
//! emit one bounded specialized entry per function and route statically-proven
//! sites to it with **no per-call guard**.
//!
//! Collectors run before any `FnCtx` exists (same two-phase constraint as
//! `integer_locals`), so every judgment here is purely syntactic and
//! module-global:
//!
//! - **`TaPtr { kind, const_len }`** — the arg is a local/module binding whose
//!   SINGLE, top-level `let`/`const` binding is `new Int32Array(x)` (or another
//!   numeric typed-array kind) in a **non-view construction form**: `x` absent,
//!   an integer-literal length, an operator whose result is never an Object
//!   (`rows.length * 7`, see [`operator_result_is_never_object`]), an
//!   immutable local bound once to either, or a local proven to be a plain
//!   array (its own single binding is an array
//!   literal, never reassigned). The binding local is
//!   never reassigned anywhere in the module (`LocalSet`/`GlobalSet`/`Update`)
//!   and never referenced inside any closure body — so at every dominated call
//!   site the slot still holds that exact typed array, whose header address,
//!   element kind, and length are fixed for the program's lifetime (typed-array
//!   storage is non-movable: `gc/types.rs` marks `GC_TYPE_TYPED_ARRAY` /
//!   `GC_TYPE_BUFFER` `movable: false`). The binding must also be SEALED
//!   (`collectors/sealed_buffers.rs`): a fresh non-view typed array CAN be
//!   detached, by `ta.buffer.transfer()`, and observing `.buffer` alone moves
//!   its elements to an external backing. `const_len` is `Some` when the length is an integer literal
//!   (directly or through the immutable local above), or the element count of
//!   an array-literal source whose uses provably cannot change its length.
//! - **`I32`** — integer literal in i32 range, or a local whose complete
//!   write set proves it stays in that range.
//! - **`F64`** — any other numeric literal (a JS number's NaN-box IS its
//!   double bits, so raw-f64 passing is bit-identical).
//! - anything else → **`Boxed`** (always sound; the public boxed entry remains
//!   the permanent ABI).
//!
//! **Dominance** is judged structurally: a binding only "proves" for call
//! sites that appear in a LATER top-level statement of the same body (walking
//! nested branches/loops but never descending into closure bodies, which
//! execute at unknown times). Codegen mirrors the same rule at lowering time
//! via `FnCtx::spec_ta_ready`, so a collector/lowering disagreement can only
//! lose the fast path, never route an unproven value.
//!
//! Under-approximation is free everywhere: an unjudged/unproven site simply
//! keeps today's boxed call path.

use std::collections::{HashMap, HashSet};

use perry_hir::{Expr, Module, Param, Stmt};

/// Per-parameter representation for a specialized entry. `Boxed` slots keep
/// the NaN-boxed `double` ABI; the others receive raw machine values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpecParamRep {
    /// NaN-boxed double — today's uniform ABI, always sound.
    Boxed,
    /// Raw signed i32. Caller proves the value by construction (literal).
    I32,
    /// Raw double (bit-identical to the boxed form for numbers).
    F64,
    /// NaN-boxed plain array whose elements are expected to be Numbers. The
    /// call site still validates that expectation with a descriptor guard;
    /// this marker only carries the profitable shape through tuple selection.
    NumberArray,
    /// An `i64`: an integer of this interval, or the one value that stands
    /// for `undefined` (`codegen::int_arg`). The facts prove it, never a site.
    IntOrUndefined { lo: i64, hi: i64 },
    /// Raw `TypedArrayHeader*` of a proven non-view typed array.
    TaPtr {
        /// `perry_hir::TYPED_ARRAY_KIND_*` element kind.
        kind: u8,
        /// Compile-time-constant element count, when proven.
        const_len: Option<i64>,
    },
}

impl SpecParamRep {
    /// Symbol-mangle label. `[a-z0-9]` only so the composed symbol survives
    /// the identifier encoder byte-identically.
    pub fn label(&self) -> String {
        match self {
            Self::Boxed => "b".to_string(),
            Self::I32 => "i32".to_string(),
            Self::F64 => "f64".to_string(),
            Self::NumberArray => "narr".to_string(),
            Self::IntOrUndefined { .. } => "iu".to_string(),
            Self::TaPtr { kind, const_len } => match const_len {
                Some(len) => format!("ta{kind}x{len}"),
                None => format!("ta{kind}"),
            },
        }
    }
}

/// A module binding proven to permanently hold one specific non-view typed
/// array (see module docs for the exact proof obligations).
#[derive(Debug, Clone, Copy)]
pub struct SpecTaBinding {
    pub kind: u8,
    pub const_len: Option<i64>,
}

/// Result of the pre-pass: proven typed-array bindings plus the per-callee
/// judged direct call sites.
#[derive(Debug, Default)]
pub struct SpecAbiModuleFacts {
    /// LocalId → proof for bindings usable as `TaPtr` args.
    pub ta_bindings: HashMap<u32, SpecTaBinding>,
    /// FuncId → one judged rep vector per direct `FuncRef` call site found in
    /// the module init or a function body (closure bodies excluded).
    pub call_sites: HashMap<u32, Vec<Vec<SpecParamRep>>>,
}

/// Numeric (non-BigInt, non-Float16) typed-array kinds — the set with a
/// `BufferElem` representation in codegen.
pub(crate) fn spec_ta_kind_is_numeric(kind: u8) -> bool {
    use perry_hir::*;
    matches!(
        kind,
        TYPED_ARRAY_KIND_INT8
            | TYPED_ARRAY_KIND_UINT8
            | TYPED_ARRAY_KIND_UINT8_CLAMPED
            | TYPED_ARRAY_KIND_INT16
            | TYPED_ARRAY_KIND_UINT16
            | TYPED_ARRAY_KIND_INT32
            | TYPED_ARRAY_KIND_UINT32
            | TYPED_ARRAY_KIND_FLOAT32
            | TYPED_ARRAY_KIND_FLOAT64
    )
}

/// Every local reassigned (`LocalSet`/`GlobalSet`/`Update`) anywhere in
/// `stmts`, including inside nested closure bodies. Element writes
/// (`x[i] = v`) and method calls are NOT reassignments — they cannot change
/// which typed array the binding refers to, its kind, or its length.
/// Scan once and probe the set when checking several ids against one body.
pub(crate) fn reassigned_locals(stmts: &[Stmt]) -> HashSet<u32> {
    let mut scan = ModuleScan::default();
    walk_stmts(stmts, 0, &mut scan);
    scan.writes
}

/// Explicit value writers of uncaptured local bindings. Parameters/catches,
/// implicit updates, with-fallback writes and boxes cannot supply this proof.
/// Hoisted undefined values must still be declined by the consumer.
///
/// `written_elsewhere` names the module bindings other bodies write: `stmts`
/// does not list all their writers.
pub(crate) fn index_alias_writers(
    stmts: &[Stmt],
    params: &[Param],
    written_elsewhere: &HashSet<u32>,
) -> HashMap<u32, Vec<Expr>> {
    let mut scan = ModuleScan::default();
    walk_stmts(stmts, 0, &mut scan);
    let parameters: HashSet<u32> = params.iter().map(|p| p.id).collect();
    let mut writes = HashMap::new();
    let mut candidates = HashSet::new();
    super::not_bigint_locals::collect_writes(stmts, &mut writes, &mut candidates);
    writes
        .into_iter()
        .filter_map(|(id, values)| {
            (candidates.contains(&id)
                && !written_elsewhere.contains(&id)
                && values.iter().flatten().any(|value| match value {
                    Expr::LocalGet(_) => true,
                    Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => {
                        matches!(callee.as_ref(),
                        Expr::PropertyGet { property, .. } if property == "charCodeAt")
                    }
                    _ => false,
                })
                && !scan.other_bindings.contains(&id)
                && !scan.closure_refs.contains(&id)
                && !scan.boxed_prealloc.contains(&id)
                && !scan.with_fallback_writes.contains(&id)
                && !scan.index_unknown_writers.contains(&id)
                && !parameters.contains(&id))
            .then(|| (id, values.into_iter().flatten().cloned().collect()))
        })
        .collect()
}

/// Every local whose slot `stmts` can make hold anything other than the value
/// it entered with, at any depth: the [`reassigned_locals`] writes plus every
/// other binding form — `Stmt::Let` (a `var` re-declaring a parameter reuses
/// the parameter's id), `catch` and closure-parameter bindings, and box
/// pre-allocation/release.
pub(crate) fn rebound_locals(stmts: &[Stmt]) -> HashSet<u32> {
    let mut scan = ModuleScan::default();
    walk_stmts(stmts, 0, &mut scan);
    let mut ids = scan.writes;
    ids.extend(scan.let_counts.into_keys());
    ids.extend(scan.other_bindings);
    ids.extend(scan.boxed_prealloc);
    ids
}

/// The bindings a `charCodeAt` cursor may follow
/// (`lower_string_method::char_code_at::utf16_cursor`): the parameters the
/// body never rebinds, and the locals one `Stmt::Let`
/// binds and nothing else writes that the body reads as a `charCodeAt`
/// receiver (a `const s = ...`, an inlined parameter's copy). Such a local
/// names one string from its `Let` until that `Let` runs again, which
/// restarts its cursor (`reset_utf16_cursor`).
pub(crate) fn utf16_cursor_bindings(params: &[Param], body: &[Stmt]) -> HashSet<u32> {
    let mut scan = ModuleScan::default();
    walk_stmts(body, 0, &mut scan);
    let written = |id: &u32| {
        scan.writes.contains(id)
            || scan.other_bindings.contains(id)
            || scan.boxed_prealloc.contains(id)
            || scan.with_fallback_writes.contains(id)
    };
    let mut ids: HashSet<u32> = params
        .iter()
        .map(|param| param.id)
        .filter(|id| !written(id) && !scan.let_counts.contains_key(id))
        .collect();
    ids.extend(
        scan.let_counts
            .iter()
            .filter(|&(id, &n)| n == 1 && scan.cca_receivers.contains(id) && !written(id))
            .map(|(id, _)| *id),
    );
    ids
}

/// Callee-side demotion for a specialized entry: which parameters of `f` must
/// keep the boxed protocol.
///
/// A specialized entry binds each raw parameter once, at entry, and the body's
/// proofs (a numeric parameter is a Number, a typed-array length, ...) describe
/// that entry value. Anything that can leave the parameter's slot holding a
/// different value invalidates them, so the parameter is demoted when the body
/// rebinds it ([`rebound_locals`]: a `LocalSet` or `Update`, and also a `var`
/// re-declaration, which reuses the parameter's id as a `Stmt::Let`; `var n = b`
/// rebinds `n` exactly as `n = b` does) or when a closure refers to it (the
/// capture machinery needs the boxed slot).
pub(crate) fn callee_demoted_params(f: &perry_hir::Function) -> Vec<bool> {
    let closure_refs = crate::expr::collect_closure_referenced_locals(&f.body);
    let rebound = rebound_locals(&f.body);
    f.params
        .iter()
        .map(|p| rebound.contains(&p.id) || closure_refs.contains(&p.id))
        .collect()
}

/// Every local whose slot `stmts` can fill from something other than a
/// `Stmt::Let` initialiser, a `LocalSet` right-hand side or an `Update`: a
/// closure parameter or `catch` binding, a box pre-allocation, or a
/// `with (o) { x = v }` fallback. A value judgment that reads only those three
/// write forms must exclude these ids, and the enclosing function's own
/// parameters, which `stmts` does not bind.
pub(crate) fn non_expression_bound_locals(stmts: &[Stmt]) -> HashSet<u32> {
    let mut scan = ModuleScan::default();
    walk_stmts(stmts, 0, &mut scan);
    let mut ids = scan.other_bindings;
    ids.extend(scan.boxed_prealloc);
    ids.extend(scan.with_fallback_writes);
    ids
}

/// The typed-array class a construction births: `new K(..)` (and `K.of` /
/// `K.from`, which lower to the same node) of a numeric kind, or
/// `new Uint8Array(..)`. Every such value is a fresh object of class `K`,
/// whatever the argument (a length, an array, an `ArrayBuffer` to view).
pub(crate) fn typed_array_new_class(e: &Expr) -> Option<&'static str> {
    match e {
        Expr::TypedArrayNew { kind, .. } if spec_ta_kind_is_numeric(*kind) => {
            super::pointer_locals::typed_array_class_name_for_kind(*kind)
        }
        Expr::Uint8ArrayNew(_) => Some("Uint8Array"),
        _ => None,
    }
}

fn note_write_class(scan: &mut ModuleScan, id: u32, class: Option<&'static str>) {
    scan.write_classes
        .entry(id)
        .and_modify(|c| {
            if *c != class {
                *c = None;
            }
        })
        .or_insert(class);
}

/// The module's write sets: every reassigned local (as
/// [`reassigned_locals_in_module`]) and, among them, those whose EVERY write
/// constructs one typed-array class (`V = new K(..)` only), with that class.
pub(crate) struct ModuleWriteSets {
    pub writes: HashSet<u32>,
    pub typed_array_writes: HashMap<u32, &'static str>,
}

pub(crate) fn module_write_sets(hir: &Module) -> ModuleWriteSets {
    let scan = scan_whole_module(hir);
    let typed_array_writes = scan
        .write_classes
        .iter()
        .filter_map(|(id, c)| c.map(|c| (*id, c)))
        .collect();
    ModuleWriteSets {
        writes: scan.writes,
        typed_array_writes,
    }
}

/// Every local reassigned in any executable body in `hir`.
///
/// Closure codegen seeds receiver types from module-wide declarations, so it
/// must pair that oracle with the equally broad reassignment set. Otherwise a
/// closure can specialize a captured receiver from its declared type even
/// after an enclosing body has replaced the binding with another value.
pub(crate) fn reassigned_locals_in_module(hir: &Module) -> HashSet<u32> {
    scan_whole_module(hir).writes
}

/// What can change a binding after a closure captured it.
pub(crate) struct ModuleRebinds {
    /// [`reassigned_locals_in_module`].
    pub writes: HashSet<u32>,
    /// `var` bindings that a closure captures and declares: locals of a
    /// generator or async state machine. A `var` has one cell for the whole
    /// activation, so a resume can give the cell a new value while a closure
    /// that captured it runs; a `let` or `const` gets a new cell each time.
    pub resumed_vars: HashSet<u32>,
}

pub(crate) fn module_rebinds(hir: &Module) -> ModuleRebinds {
    let scan = scan_whole_module(hir);
    ModuleRebinds {
        writes: scan.writes,
        resumed_vars: scan.resumed_vars,
    }
}

/// Module-wide: the bindings that are string ACCUMULATORS — written by a
/// self-append (`x += s`, `x = x + a + b`) AND given a string literal by some
/// `let` initialiser or assignment (`var out; ... out = ""; ... out += s`).
///
/// This is a lowering hint, never a type proof. It exists for untyped
/// accumulators (`var output;` in TypeScript's own `createTextWriter`), whose
/// declared type is `any`, so the declared-`string` gate never selected the
/// amortized in-place append and every `output += s` copied the whole
/// accumulator: a quadratic build that was 6.5 GB of the 7.0 GB a tsc
/// transpile allocates, all of it born-tenured large strings, and 236 of its
/// 237 full collections. The selected lowering is the tag-dispatched one, so
/// whatever the binding actually holds at run time chooses append versus
/// ordinary JS `+`; and an accumulator's ordinary reads demote a uniquely
/// owned string exactly as a declared-`string` binding's do, which is what
/// keeps the in-place append sound.
pub(crate) fn string_accumulator_locals(hir: &Module) -> StringAppendLocals {
    let scan = scan_whole_module(hir);
    let accumulators = scan
        .self_appends
        .intersection(&scan.string_literal_writes)
        .copied()
        .collect();
    StringAppendLocals {
        accumulators,
        self_appended: scan.self_appends,
    }
}

/// The public names of the exported bindings a self-append writes. Codegen gives
/// each a second getter (`symbol_names::unmarked_getter`), and the driver tells
/// an importer that it has one (`crate::imported_append_key`).
pub fn exported_append_targets(hir: &Module) -> HashSet<String> {
    let targets = scan_whole_module(hir).self_appends;
    let names: HashSet<&str> = hir
        .init
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::Let { id, name, .. } if targets.contains(id) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    hir.exports
        .iter()
        .filter_map(|export| match export {
            perry_hir::Export::Named { local, exported } if names.contains(local.as_str()) => {
                Some(exported.clone())
            }
            _ => None,
        })
        .collect()
}

/// Module-wide string append targets: the bindings a self-append
/// (`x += s`, `x = x + a + b`) writes, and among them the untyped
/// accumulators that select the in-place append lowering.
///
/// Only a binding the append writes can name a sole-owned (refcount 1)
/// string: `js_string_append` is the only producer of one and the runtime
/// never calls it. So the read of a plain slot that is not an append target
/// never needs the sole-owner demote, and every other read of one does
/// (`expr::literals_vars::demote_extracted_string_binding`).
#[derive(Debug, Default)]
pub(crate) struct StringAppendLocals {
    accumulators: HashSet<u32>,
    self_appended: HashSet<u32>,
}

impl StringAppendLocals {
    /// An untyped accumulator: self-appended and given a string literal.
    pub(crate) fn is_accumulator(&self, id: &u32) -> bool {
        self.accumulators.contains(id)
    }

    /// Some self-append writes this binding.
    pub(crate) fn is_append_target(&self, id: &u32) -> bool {
        self.self_appended.contains(id)
    }
}

/// [`reassigned_locals`] for a body that can bind module globals (the top level,
/// or a function the top level was split into): its own writes and the module
/// bindings a function or class body writes
/// (`ModuleDispatchFacts::globals_written_by_functions`), for the bindings
/// `stmts` declares. A type taken from an initialiser must not outlive either.
pub(crate) fn reassigned_locals_and_globals(
    stmts: &[Stmt],
    written_by_functions: &HashSet<u32>,
) -> HashSet<u32> {
    let mut scan = ModuleScan::default();
    walk_stmts(stmts, 0, &mut scan);
    let mut ids = scan.writes;
    ids.extend(
        scan.let_counts
            .keys()
            .filter(|id| written_by_functions.contains(id)),
    );
    ids
}

/// Single-id convenience over [`reassigned_locals`].
#[cfg(test)]
pub(crate) fn local_is_reassigned(stmts: &[Stmt], id: u32) -> bool {
    reassigned_locals(stmts).contains(&id)
}

/// Module-wide: every local that provably names ONE closure literal, mapped to
/// that closure's `FuncId` (#7170 R1).
///
/// The binding must be, module-wide:
///
/// * bound by **exactly one** `Stmt::Let` (`let_counts == 1`), whose init is an
///   `Expr::Closure`;
/// * never reassigned at any depth, in any body — `writes` already covers
///   `LocalSet` / `GlobalSet` / `Update` inside nested closures, which is the
///   position that matters here (the CommonJS shape this exists for reads the
///   binding from inside a *sibling* closure);
/// * never bound by anything other than that `Let` — a function/closure
///   parameter or a `catch` clause binding of the same id (`other_bindings`).
///
/// Those three make "`LocalGet(id)` in callee position names the function
/// `Expr::Closure { func_id }` lowers" the same statement `Expr::FuncRef(id)`
/// makes directly, which is the only property
/// `collectors/ptr_shape_returns.rs`'s caller-side seed needs of a callee.
/// Deliberately **not** required: that the binding is unboxed or uncaptured.
/// A hoisted `function` declaration referenced from a sibling closure is
/// `PreallocateBoxes`-boxed by construction (`lower_decl/block.rs`), and that
/// is the entire population #7170 §6 measured — a box holds the same one
/// closure value the single `Let` wrote into it.
///
/// This is NOT `FnCtx::local_closure_func_ids`, which `lower_call` pairs with a
/// runtime `js_typed_feedback_closure_direct_call_guard` precisely because it
/// is populated in statement order and a later rebinding can invalidate it.
/// A `Ptr<Shape>` proof licenses a guard-free field load, so it needs the
/// static statement, not the speculative one.
pub(crate) fn single_binding_closure_locals(hir: &Module) -> HashMap<u32, u32> {
    let scan = scan_whole_module(hir);
    scan.let_closures
        .iter()
        .filter(|(id, _)| {
            scan.let_counts.get(*id).copied() == Some(1)
                && !scan.writes.contains(*id)
                && !scan.other_bindings.contains(*id)
        })
        .map(|(id, func_id)| (*id, *func_id))
        .collect()
}

/// Module-wide: locals declared with `var` whose only value is ONE closure
/// literal, mapped to that closure's `FuncId`.
///
/// `var f = function () {}` lowers to a hoisted `Let { id, init: Undefined }`
/// followed by the declaration's own `Let { id, init: Closure }`, so
/// [`single_binding_closure_locals`] (exactly one `Let`) never holds for it.
/// Here the binding must have exactly one non-placeholder `Let`, whose init is
/// the closure literal, no writes at any depth and no parameter/catch binding.
///
/// This is weaker than the single-binding fact: until the declaration runs the
/// binding holds `undefined` (no TDZ), so a call may reach it too early. Calls
/// through it therefore keep the entry identity check; they do not skip it.
pub(crate) fn hoisted_var_closure_locals(hir: &Module) -> HashMap<u32, u32> {
    let scan = scan_whole_module(hir);
    scan.let_closures
        .iter()
        .filter(|(id, _)| {
            let hoists = scan.let_hoists.get(*id).copied().unwrap_or(0);
            let lets = scan.let_counts.get(*id).copied().unwrap_or(0);
            hoists >= 1
                && lets == hoists + 1
                && !scan.writes.contains(*id)
                && !scan.other_bindings.contains(*id)
        })
        .map(|(id, func_id)| (*id, *func_id))
        .collect()
}

/// Object model step 3, `single_binding_families`: `const` bindings whose value is EXACTLY an instance
/// of a module class: bound by one `Stmt::Let { mutable: false, init: new C(…) }`
/// and nothing else, never written, and `C`'s constructor chain cannot return
/// another object (no `return <expr>` in any constructor of the chain, every
/// class of the chain declared in this module, no expression heritage). The
/// binding's family set is then `{C}`: whatever else happens to the object,
/// its class identity and [[Prototype]] are those `new C` gave it, unless the
/// program relinks prototypes, which the prototype-write census records.
/// Also the `Object.create` family: `const`
/// bindings (and `const` aliases of them) bound to `Object.create(P)` with no
/// descriptors, where `P` is itself an exact-class binding.
/// The value is `P`'s binding id: the object's [[Prototype]] is exactly the
/// object `P` names, for its whole life unless the program relinks
/// prototypes, which the prototype-write census records.
pub(crate) fn single_binding_families(hir: &Module) -> (HashMap<u32, String>, HashMap<u32, u32>) {
    let scan = scan_whole_module(hir);
    let classes: HashMap<&str, &perry_hir::Class> =
        hir.classes.iter().map(|c| (c.name.as_str(), c)).collect();
    let sound = |id: &u32| {
        scan.let_counts.get(id).copied() == Some(1)
            && !scan.writes.contains(id)
            && !scan.other_bindings.contains(id)
            && !scan.with_fallback_writes.contains(id)
    };
    let mut news: HashMap<u32, String> = scan
        .let_news
        .iter()
        .filter(|(id, class)| sound(id) && class_construction_is_exact(&classes, class))
        .map(|(id, class)| (*id, class.clone()))
        .collect();
    let mut creates: HashMap<u32, u32> = scan
        .let_ocreates
        .iter()
        .filter(|(id, _)| sound(id))
        .map(|(id, p)| (*id, *p))
        .collect();
    // `const` aliases, to a fixpoint (a chain of aliases is bounded by the
    // number of bindings).
    loop {
        let mut grew = false;
        for (id, target) in &scan.let_aliases {
            if !sound(id) || news.contains_key(id) || creates.contains_key(id) {
                continue;
            }
            if let Some(class) = news.get(target).cloned() {
                news.insert(*id, class);
                grew = true;
            } else if let Some(p) = creates.get(target).copied() {
                creates.insert(*id, p);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    creates.retain(|_, p| news.contains_key(p));
    (news, creates)
}

fn class_construction_is_exact(classes: &HashMap<&str, &perry_hir::Class>, name: &str) -> bool {
    let mut current = Some(name);
    for _ in 0..64 {
        let Some(n) = current else {
            return true;
        };
        let Some(class) = classes.get(n) else {
            return false;
        };
        if class.extends_expr.is_some() || class.native_extends.is_some() {
            return false;
        }
        if class
            .constructor
            .as_ref()
            .is_some_and(|ctor| stmts_return_value(&ctor.body))
        {
            return false;
        }
        current = class.extends_name.as_deref();
    }
    false
}

/// Any `return <expr>` outside nested closures.
fn stmts_return_value(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return(Some(_), _) => true,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            stmts_return_value(then_branch)
                || else_branch.as_deref().is_some_and(stmts_return_value)
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            stmts_return_value(body)
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            stmts_return_value(body)
                || catch.as_ref().is_some_and(|c| stmts_return_value(&c.body))
                || finally.as_deref().is_some_and(stmts_return_value)
        }
        Stmt::Switch { cases, .. } => cases.iter().any(|c| stmts_return_value(&c.body)),
        Stmt::Labeled { body, .. } => stmts_return_value(std::slice::from_ref(body.as_ref())),
        _ => false,
    })
}

/// Module-wide structural facts gathered in one walk.
#[derive(Default)]
struct ModuleScan {
    /// Reassignment targets (`LocalSet` / `GlobalSet` / `Update`), any depth.
    writes: HashSet<u32>,
    index_unknown_writers: HashSet<u32>,
    /// Locals referenced (read or written) inside any closure body, plus every
    /// closure capture list entry.
    closure_refs: HashSet<u32>,
    /// `Stmt::Let` occurrence count per id (a sound binding must be unique).
    let_counts: HashMap<u32, u32>,
    /// `Stmt::Let { init: None | Some(Undefined) }` count per id: the `var`
    /// hoisting placeholder that precedes the declaration's own `Let` (both
    /// carry the binding's id, so `let_counts` is 2 for `var f = function(){}`).
    let_hoists: HashMap<u32, u32>,
    /// [`ModuleRebinds::resumed_vars`].
    resumed_vars: HashSet<u32>,
    /// The captures of the closure being walked.
    closure_captures: Vec<u32>,
    /// Uses of a local in any position other than `x[i]` read/write receiver
    /// or `new TypedArray(x)` constructor-argument. Such a use can't reassign
    /// the binding, but CAN change an array's length (`x.push(...)`,
    /// `g(x)`, `x.length = n`), so it only demotes `const_len`, not the
    /// binding proof itself.
    len_unsafe_uses: HashSet<u32>,
    /// Ids listed in `PreallocateBoxes` / `PreallocateTdzBoxes`: the slot (or
    /// module global) holds a BOX pointer, not the value — masking such a slot
    /// value would yield the box address, so these can never be `TaPtr`
    /// bindings.
    boxed_prealloc: HashSet<u32>,
    /// Locals read as the receiver of a `.charCodeAt(..)` call, any depth.
    cca_receivers: HashSet<u32>,
    /// #7170 R1: `Stmt::Let { id, init: Expr::Closure { func_id } }` — the id
    /// the closure literal was bound to, and which function it lowers. Recorded
    /// unconditionally; [`single_binding_closure_locals`] applies the
    /// uniqueness and no-reassignment conditions.
    let_closures: HashMap<u32, u32>,
    /// Object model step 3: `Stmt::Let { mutable: false, init: Expr::New {
    /// class_name } }` — the class a `const` binding is constructed from.
    /// [`single_binding_new_locals`] applies the uniqueness and no-write
    /// conditions.
    let_news: HashMap<u32, String>,
    /// `Stmt::Let { mutable: false, init: Object.create(LocalGet(p)) }` (no
    /// property descriptors): the binding whose prototype is `p`'s object.
    let_ocreates: HashMap<u32, u32>,
    /// `Stmt::Let { mutable: false, init: LocalGet(q) }`: a `const` alias.
    let_aliases: HashMap<u32, u32>,
    /// #7170 R1: ids bound by something that is not a `Stmt::Let` — a function
    /// or closure **parameter**, or a `catch` clause binding. `let_counts`
    /// cannot see either, and `var` hoisting can reuse a parameter's id for a
    /// body `var` (`function f(x) { var x = function(){} }`), so a
    /// single-`Let`-plus-no-writes id can still have held the caller's argument
    /// before that `Let` ran.
    other_bindings: HashSet<u32>,
    /// `with (o) { x = v }` fallback targets. The local receives `v` through a
    /// `WithSetFallback`, never through a `LocalSet` right-hand side, so a
    /// value judgment over `Let` initialisers and `LocalSet`s cannot see it.
    with_fallback_writes: HashSet<u32>,
    /// `x = x + ...` targets (`x += ...` lowers to this): the leftmost leaf of
    /// the left-associated `+` chain is a read of the binding being written.
    self_appends: HashSet<u32>,
    /// Bindings initialised or assigned a string literal somewhere.
    string_literal_writes: HashSet<u32>,
    /// Per write target: the typed-array class every write of it constructs
    /// (`LocalSet(id, new K(..))`, [`typed_array_new_class`]), or `None` once
    /// any write is something else (another class, any other value, a
    /// `GlobalSet`, an `Update`, a `with` fallback).
    write_classes: HashMap<u32, Option<&'static str>>,
    /// `(receiver, key)` for every `recv[key] = v` whose key is a bare local.
    /// A local key is length-safe only if it is provably an integer, which
    /// needs per-body facts this walk does not have; [`collect_spec_abi_facts`]
    /// resolves each pair and demotes the receiver when the key is unproven.
    index_set_local_keys: Vec<(u32, u32)>,
}

/// The leftmost leaf of a left-associated `+` chain.
fn add_chain_head(mut e: &Expr) -> &Expr {
    while let Expr::Binary {
        op: perry_hir::BinaryOp::Add,
        left,
        ..
    } = e
    {
        e = left;
    }
    e
}

fn is_string_literal(e: &Expr) -> bool {
    matches!(e, Expr::String(_) | Expr::WtfString(_))
}

/// How an element-store key relates to the property name `"length"`.
enum StoreKey {
    /// Can never stringify to `"length"` (a numeric literal, or an operator
    /// result that is a Number, BigInt, Boolean or a fixed `typeof` string).
    NeverLength,
    /// A bare local: never `"length"` iff it is provably an integer.
    Local(u32),
    /// Anything else, including every string-valued or unknown expression.
    MayBeLength,
}

/// Classify the key of an `IndexSet`. `a["length"] = n` and `a[k] = n` with
/// `k === "length"` TRUNCATE an array through the element-store node (a
/// for-of/for-in head target lowers to one), so only a key proven not to be a
/// string may be treated as an element index. `+` is excluded: it yields a
/// String for string operands.
fn classify_store_key(index: &Expr) -> StoreKey {
    match index {
        Expr::Integer(_) | Expr::Number(_) => StoreKey::NeverLength,
        Expr::Binary { op, .. } if !matches!(op, perry_hir::BinaryOp::Add) => StoreKey::NeverLength,
        Expr::Unary { .. } | Expr::Compare { .. } | Expr::TypeOf(_) | Expr::Update { .. } => {
            StoreKey::NeverLength
        }
        Expr::LocalGet(k) => StoreKey::Local(*k),
        _ => StoreKey::MayBeLength,
    }
}

fn record_expr_use(e: &Expr, depth: u32, scan: &mut ModuleScan) {
    if let Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } = e {
        if let Expr::PropertyGet {
            object, property, ..
        } = callee.as_ref()
        {
            if let (Expr::LocalGet(id), "charCodeAt") = (object.as_ref(), property.as_str()) {
                scan.cca_receivers.insert(*id);
            }
        }
    }
    match e {
        Expr::LocalGet(id) => {
            scan.len_unsafe_uses.insert(*id);
            if depth > 0 {
                scan.closure_refs.insert(*id);
            }
        }
        Expr::LocalSet(id, value) | Expr::GlobalSet(id, value) => {
            scan.writes.insert(*id);
            let class = match e {
                Expr::LocalSet(..) => typed_array_new_class(value),
                _ => None,
            };
            note_write_class(scan, *id, class);
            if matches!(e, Expr::GlobalSet(..)) {
                scan.index_unknown_writers.insert(*id);
            }
            if matches!(e, Expr::LocalSet(..)) {
                if is_string_literal(value) {
                    scan.string_literal_writes.insert(*id);
                } else if matches!(
                    value.as_ref(),
                    Expr::Binary {
                        op: perry_hir::BinaryOp::Add,
                        ..
                    }
                ) && matches!(add_chain_head(value), Expr::LocalGet(head) if head == id)
                {
                    scan.self_appends.insert(*id);
                }
            }
            if depth > 0 {
                scan.closure_refs.insert(*id);
            }
            record_expr_use(value, depth, scan);
        }
        Expr::Update { id, .. } => {
            scan.writes.insert(*id);
            note_write_class(scan, *id, None);
            scan.index_unknown_writers.insert(*id);
            if depth > 0 {
                scan.closure_refs.insert(*id);
            }
            perry_hir::walker::walk_expr_children(e, &mut |c| record_expr_use(c, depth, scan));
        }
        // Element-access receiver position is length-safe; everything nested
        // below it (index/value) is scanned normally.
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            record_receiver_use(object, depth, scan);
            record_expr_use(index, depth, scan);
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            record_receiver_use(object, depth, scan);
            if let Expr::LocalGet(recv) = object.as_ref() {
                match classify_store_key(index) {
                    StoreKey::NeverLength => {}
                    StoreKey::Local(k) => scan.index_set_local_keys.push((*recv, k)),
                    StoreKey::MayBeLength => {
                        scan.len_unsafe_uses.insert(*recv);
                    }
                }
            }
            record_expr_use(index, depth, scan);
            record_expr_use(value, depth, scan);
        }
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } => {
            // Ordinary [[Set]] can invoke proxies/accessors and otherwise
            // expose either object, so neither position is length-safe.
            record_expr_use(target, depth, scan);
            record_expr_use(receiver, depth, scan);
            record_expr_use(key, depth, scan);
            record_expr_use(value, depth, scan);
        }
        // `with (o) { x = v }` stores into the LOCAL `x` when `o` does not bind
        // the name, so the fallback names a reassignment target. The id lives
        // in `WithSetFallback`, not in a child expression, so the walker below
        // cannot reach it — a hole this scan carried since it was written, and
        // one #7170 R1's callee proof would inherit.
        Expr::WithSet { fallback, .. } => {
            if let perry_hir::WithSetFallback::Local(id)
            | perry_hir::WithSetFallback::SloppyImplicit(id) = fallback
            {
                scan.writes.insert(*id);
                note_write_class(scan, *id, None);
                scan.with_fallback_writes.insert(*id);
                if depth > 0 {
                    scan.closure_refs.insert(*id);
                }
            }
            perry_hir::walker::walk_expr_children(e, &mut |c| record_expr_use(c, depth, scan));
        }
        // `new Int32Array(src)` consumes `src` by COPY (non-view: the arg is
        // not an ArrayBuffer when the binding proof later demands it), so the
        // ctor-arg position cannot change `src`'s length afterwards. Length
        // reads are also safe. `new Uint8Array(src)` copies the same way.
        Expr::TypedArrayNew { arg: Some(arg), .. } | Expr::Uint8ArrayNew(Some(arg)) => {
            if let Expr::LocalGet(id) = arg.as_ref() {
                if depth > 0 {
                    scan.closure_refs.insert(*id);
                }
            } else {
                record_expr_use(arg, depth, scan);
            }
        }
        Expr::Closure {
            body,
            captures,
            params,
            ..
        } => {
            for c in captures {
                scan.closure_refs.insert(*c);
            }
            for p in params {
                // #7170 R1: a parameter is a binding written by the CALLER,
                // which `let_counts` and `writes` both miss.
                scan.other_bindings.insert(p.id);
                if let Some(default) = &p.default {
                    record_expr_use(default, depth + 1, scan);
                }
            }
            let outer = std::mem::replace(&mut scan.closure_captures, captures.clone());
            walk_stmts(body, depth + 1, scan);
            scan.closure_captures = outer;
            // Defaults/keys hidden in the closure expr's other children.
            perry_hir::walker::walk_expr_children(e, &mut |c| {
                // The body statements were walked above; walk_expr_children
                // only yields child *expressions*, so this cannot re-enter the
                // body statement list.
                record_expr_use(c, depth + 1, scan)
            });
        }
        _ => {
            perry_hir::walker::walk_expr_children(e, &mut |c| record_expr_use(c, depth, scan));
        }
    }
}

/// #7170 R1: parameter ids of a top-level function, constructor, method or
/// accessor. A parameter is bound by the caller, which neither `let_counts`
/// nor `writes` records.
fn record_param_bindings(params: &[perry_hir::Param], scan: &mut ModuleScan) {
    for p in params {
        scan.other_bindings.insert(p.id);
    }
}

/// Receiver position of an element access: a bare local read there is
/// length-safe (element loads/stores don't resize typed arrays and can't
/// reassign the binding). Anything more complex is scanned normally.
fn record_receiver_use(object: &Expr, depth: u32, scan: &mut ModuleScan) {
    if let Expr::LocalGet(id) = object {
        if depth > 0 {
            scan.closure_refs.insert(*id);
        }
    } else {
        record_expr_use(object, depth, scan);
    }
}

fn walk_stmts(stmts: &[Stmt], depth: u32, scan: &mut ModuleScan) {
    for s in stmts {
        walk_stmt(s, depth, scan);
    }
}

fn walk_stmt(s: &Stmt, depth: u32, scan: &mut ModuleScan) {
    match s {
        Stmt::Let {
            id,
            init,
            mutable,
            lexical,
            ..
        } => {
            *scan.let_counts.entry(*id).or_insert(0) += 1;
            if matches!(init, None | Some(Expr::Undefined)) {
                *scan.let_hoists.entry(*id).or_insert(0) += 1;
            } else if *mutable && !*lexical && scan.closure_captures.contains(id) {
                scan.resumed_vars.insert(*id);
            }
            if depth > 0 {
                scan.closure_refs.insert(*id);
            }
            // #7170 R1: which closure literal this binding names, if any.
            if let Some(Expr::Closure { func_id, .. }) = init {
                scan.let_closures.insert(*id, *func_id);
            }
            match (*mutable, init) {
                (false, Some(Expr::New { class_name, .. })) => {
                    scan.let_news.insert(*id, class_name.clone());
                }
                (false, Some(Expr::ObjectCreate(proto, None))) => {
                    if let Expr::LocalGet(p) = proto.as_ref() {
                        scan.let_ocreates.insert(*id, *p);
                    }
                }
                (false, Some(Expr::LocalGet(q))) => {
                    scan.let_aliases.insert(*id, *q);
                }
                _ => {}
            }
            if let Some(e) = init {
                if is_string_literal(e) {
                    scan.string_literal_writes.insert(*id);
                }
                record_expr_use(e, depth, scan);
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) => record_expr_use(e, depth, scan),
        Stmt::Return(Some(e), _) => record_expr_use(e, depth, scan),
        Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) | Stmt::ReleaseBoxes(ids) => {
            scan.boxed_prealloc.extend(ids.iter().copied());
        }
        Stmt::Return(None, _)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_) => {}
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            record_expr_use(condition, depth, scan);
            walk_stmts(then_branch, depth, scan);
            if let Some(eb) = else_branch {
                walk_stmts(eb, depth, scan);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            record_expr_use(condition, depth, scan);
            walk_stmts(body, depth, scan);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                walk_stmt(i, depth, scan);
            }
            if let Some(c) = condition {
                record_expr_use(c, depth, scan);
            }
            if let Some(u) = update {
                record_expr_use(u, depth, scan);
            }
            walk_stmts(body, depth, scan);
        }
        Stmt::Labeled { body, .. } => walk_stmt(body, depth, scan),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            walk_stmts(body, depth, scan);
            if let Some(c) = catch {
                // #7170 R1: the catch binding is a binding `let_counts` never
                // sees.
                if let Some((id, _)) = &c.param {
                    scan.other_bindings.insert(*id);
                }
                walk_stmts(&c.body, depth, scan);
            }
            if let Some(f) = finally {
                walk_stmts(f, depth, scan);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            record_expr_use(discriminant, depth, scan);
            for case in cases {
                if let Some(t) = &case.test {
                    record_expr_use(t, depth, scan);
                }
                walk_stmts(&case.body, depth, scan);
            }
        }
    }
}

/// All executable bodies of the module: init, every function, every class
/// member body (constructors, methods, accessors, computed members, field
/// initializers). The write/closure scan must see all of them — a reassignment
/// hiding in a class method must disqualify a binding.
fn scan_whole_module(hir: &Module) -> ModuleScan {
    let mut scan = ModuleScan::default();
    walk_stmts(&hir.init, 0, &mut scan);
    scan_function_bodies(hir, &mut scan);
    scan
}

/// Every local a body other than the module's top level writes: the module's
/// functions and its classes' constructors, methods, accessors, computed
/// members and field initialisers, with the closures inside them. A
/// `with (o) { x = v }` fallback counts as a write.
///
/// An analysis of the top-level body alone judges a module binding by the
/// writes it can see there. These are the ones it cannot.
pub(crate) fn locals_written_by_functions(hir: &Module) -> HashSet<u32> {
    let mut scan = ModuleScan::default();
    scan_function_bodies(hir, &mut scan);
    let mut ids = scan.writes;
    ids.extend(scan.with_fallback_writes);
    ids
}

fn scan_function_bodies(hir: &Module, scan: &mut ModuleScan) {
    for f in &hir.functions {
        record_param_bindings(&f.params, scan);
        walk_stmts(&f.body, 0, scan);
    }
    for c in &hir.classes {
        if let Some(ctor) = &c.constructor {
            record_param_bindings(&ctor.params, scan);
            walk_stmts(&ctor.body, 0, scan);
        }
        for m in c.methods.iter().chain(c.static_methods.iter()) {
            record_param_bindings(&m.params, scan);
            walk_stmts(&m.body, 0, scan);
        }
        for (_, g) in &c.getters {
            record_param_bindings(&g.params, scan);
            walk_stmts(&g.body, 0, scan);
        }
        for (_, s) in &c.setters {
            record_param_bindings(&s.params, scan);
            walk_stmts(&s.body, 0, scan);
        }
        for cm in &c.computed_members {
            record_expr_use(&cm.key_expr, 0, scan);
            record_param_bindings(&cm.function.params, scan);
            walk_stmts(&cm.function.body, 0, scan);
        }
        for field in c.fields.iter().chain(c.static_fields.iter()) {
            if let Some(key) = &field.key_expr {
                record_expr_use(key, 0, scan);
            }
            if let Some(init) = &field.init {
                record_expr_use(init, 0, scan);
            }
        }
    }
}

/// Length of an array-literal expression when every element occupies exactly
/// one slot (no spread).
fn array_literal_len(e: &Expr) -> Option<i64> {
    match e {
        Expr::Array(elements, _) => Some(elements.len() as i64),
        Expr::ArraySpread(elements) => {
            if elements
                .iter()
                .any(|el| matches!(el, perry_hir::ArrayElement::Spread(_)))
            {
                None
            } else {
                Some(elements.len() as i64)
            }
        }
        _ => None,
    }
}

fn is_number_array_literal(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Array(elements, _)
            if elements
                .iter()
                .all(|element| matches!(element, Expr::Integer(_) | Expr::Number(_)))
    )
}

/// A typed-array constructor length literal. Keep this deliberately aligned
/// with the direct-literal arm of [`judge_ctor_arg`].
fn typed_array_length_literal(e: &Expr) -> Option<i64> {
    match e {
        Expr::Integer(n) if (0..=16_000_000).contains(n) => Some(*n),
        Expr::Number(f) if f.is_finite() && f.fract() == 0.0 && *f >= 0.0 && *f <= 16_000_000.0 => {
            Some(*f as i64)
        }
        _ => None,
    }
}

/// Whether `e` is an operator whose result can never be an Object, whatever
/// its operands are: arithmetic and bitwise binaries yield a Number, BigInt or
/// (for `+`) a String; unary operators, comparisons and `typeof` yield a
/// Number, BigInt, Boolean or String; `++`/`--` yield a Number or BigInt. Each
/// either produces that primitive or throws.
///
/// As a typed-array constructor argument such a value is therefore always the
/// LENGTH form (`ToIndex(arg)`), never the view or copy forms, which need an
/// Object: `new Float64Array(rows.length * 7)` allocates fresh inline storage
/// exactly like `new Float64Array(35)`. Its value is not a compile-time
/// constant, so it proves the form, not the length.
pub(crate) fn operator_result_is_never_object(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Binary { .. }
            | Expr::Unary { .. }
            | Expr::Compare { .. }
            | Expr::TypeOf(_)
            | Expr::Update { .. }
    )
}

/// Judge the `new TypedArray(arg)` constructor argument: `Some(const_len)`
/// when the construction is provably NON-VIEW (arg is a length or a plain
/// array — never an ArrayBuffer), `None` when the form is unproven.
fn judge_ctor_arg(
    arg: Option<&Expr>,
    array_literal_locals: &HashMap<u32, Option<i64>>,
    length_locals: &HashMap<u32, Option<i64>>,
) -> Option<Option<i64>> {
    if let Some(len) = arg.and_then(typed_array_length_literal) {
        return Some(Some(len));
    }
    match arg {
        None => Some(Some(0)),
        // An immutable local bound once to a length (literal or computed), or
        // a local whose single binding is an array literal, never reassigned:
        // definitely a plain array (copy construction, non-view). The length
        // is constant only when no use of the source could have resized it.
        Some(Expr::LocalGet(id)) => length_locals
            .get(id)
            .copied()
            .or_else(|| array_literal_locals.get(id).copied()),
        // A computed length: the length form, value unknown.
        Some(e) if operator_result_is_never_object(e) => Some(None),
        _ => None,
    }
}

/// The integer-local facts of one body (see [`judge_sites_in_body`]).
fn body_integer_locals(
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    written_elsewhere: &HashSet<u32>,
) -> HashSet<u32> {
    let binding_types = HashMap::new();
    let numeric_locals = super::collect_numeric_typed_locals(stmts, params, &binding_types);
    let empty = HashSet::new();
    super::integer_locals::collect_integer_locals_with_seeds(
        stmts,
        &empty,
        &empty,
        &empty,
        &numeric_locals,
        &empty,
        &super::not_bigint_locals::NotBigIntFacts::collect(
            stmts,
            params,
            &binding_types,
            written_elsewhere,
        ),
        written_elsewhere,
    )
}

/// One body's sequential site walk: top-level `Stmt::Let`s of proven bindings
/// make the binding "ready"; every direct `FuncRef` call anywhere below a
/// top-level statement is judged against the currently-ready set. Closure
/// bodies are never descended (they run at unknown times).
fn judge_sites_in_body(
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    body: Option<u32>,
    env: &JudgeEnv<'_>,
    out: &mut HashMap<u32, Vec<Vec<SpecParamRep>>>,
) {
    // Use the same transitive, all-writes range proof as canonical i32 slots.
    // Empty auxiliary sets only under-approximate clamp/flat-array cases; they
    // cannot admit a local the integer-local provenance judge would reject.
    let none = HashSet::new();
    let written_elsewhere = if body.is_none() {
        env.written_by_functions
    } else {
        &none
    };
    let mut integer_locals = body_integer_locals(stmts, params, written_elsewhere);
    integer_locals.extend(env.proven_int32.iter().copied());
    let mut ready: HashSet<u32> = ta_ready_at_entry(env.ta, env.definite, body);
    for s in stmts {
        judge_stmt(s, env, env.number_arrays, &integer_locals, &ready, out);
        if let Stmt::Let { id, .. } = s {
            if env.ta.contains_key(id) || env.number_arrays.contains(id) {
                ready.insert(*id);
            }
        }
    }
}

/// What the call-site judge reads module-wide.
pub(crate) struct JudgeEnv<'a> {
    ta: &'a HashMap<u32, SpecTaBinding>,
    number_arrays: &'a HashSet<u32>,
    definite: &'a super::DefiniteInit,
    /// Bindings the whole-program interval proof shows hold only int32
    /// values (`ElisionFacts::int32_inputs`): integer locals beside the
    /// body's own proof, as codegen admits them (`collectors::hir_facts`).
    proven_int32: &'a std::collections::BTreeSet<u32>,
    /// [`locals_written_by_functions`]: what the top-level body's own writes
    /// do not show.
    written_by_functions: &'a HashSet<u32>,
}

/// The `TaPtr` bindings ready when `body` (`None` = module init, else the
/// function or closure id) starts: those `collectors::definite_init` proves
/// hold their typed array at every read in that body (the binding statement
/// runs before any code that can run this body, and the class agrees with
/// the binding's kind). A proven binding has one `Let` and no write, so the
/// value at every read is that `Let`'s one array. The judge seeds a body's
/// sequential `ready` set with it, and codegen seeds `FnCtx::spec_ta_ready`
/// with the same set: the two dominance mirrors stay one rule.
pub(crate) fn ta_ready_at_entry(
    ta: &HashMap<u32, SpecTaBinding>,
    definite: &super::DefiniteInit,
    body: Option<u32>,
) -> HashSet<u32> {
    definite
        .facts_for(body)
        .filter_map(|(id, ty)| {
            let binding = ta.get(&id)?;
            let class = super::pointer_locals::typed_array_class_name_for_kind(binding.kind)?;
            matches!(ty, perry_hir::types::Type::Named(n) if n == class).then_some(id)
        })
        .collect()
}

fn judge_stmt(
    s: &Stmt,
    env: &JudgeEnv<'_>,
    number_arrays: &HashSet<u32>,
    integer_locals: &HashSet<u32>,
    ready: &HashSet<u32>,
    out: &mut HashMap<u32, Vec<Vec<SpecParamRep>>>,
) {
    match s {
        Stmt::Let { init: Some(e), .. } => {
            judge_expr(e, env, number_arrays, integer_locals, ready, out)
        }
        Stmt::Let { init: None, .. } => {}
        Stmt::Expr(e) | Stmt::Throw(e) => {
            judge_expr(e, env, number_arrays, integer_locals, ready, out)
        }
        Stmt::Return(opt, _) => {
            if let Some(e) = opt {
                judge_expr(e, env, number_arrays, integer_locals, ready, out);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            judge_expr(condition, env, number_arrays, integer_locals, ready, out);
            for st in then_branch {
                judge_stmt(st, env, number_arrays, integer_locals, ready, out);
            }
            if let Some(eb) = else_branch {
                for st in eb {
                    judge_stmt(st, env, number_arrays, integer_locals, ready, out);
                }
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            judge_expr(condition, env, number_arrays, integer_locals, ready, out);
            for st in body {
                judge_stmt(st, env, number_arrays, integer_locals, ready, out);
            }
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                judge_stmt(i, env, number_arrays, integer_locals, ready, out);
            }
            if let Some(c) = condition {
                judge_expr(c, env, number_arrays, integer_locals, ready, out);
            }
            if let Some(u) = update {
                judge_expr(u, env, number_arrays, integer_locals, ready, out);
            }
            for st in body {
                judge_stmt(st, env, number_arrays, integer_locals, ready, out);
            }
        }
        Stmt::Labeled { body, .. } => {
            judge_stmt(body, env, number_arrays, integer_locals, ready, out)
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for st in body {
                judge_stmt(st, env, number_arrays, integer_locals, ready, out);
            }
            if let Some(c) = catch {
                for st in &c.body {
                    judge_stmt(st, env, number_arrays, integer_locals, ready, out);
                }
            }
            if let Some(f) = finally {
                for st in f {
                    judge_stmt(st, env, number_arrays, integer_locals, ready, out);
                }
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            judge_expr(discriminant, env, number_arrays, integer_locals, ready, out);
            for case in cases {
                if let Some(t) = &case.test {
                    judge_expr(t, env, number_arrays, integer_locals, ready, out);
                }
                for st in &case.body {
                    judge_stmt(st, env, number_arrays, integer_locals, ready, out);
                }
            }
        }
        _ => {}
    }
}

/// Judge one argument expression. This is the collector twin of the
/// lowering-time per-slot match in `lower_call/func_ref.rs` — both must accept
/// the same shapes (the collector chooses the tuple; the lowering-time check
/// is the one that is load-bearing for soundness).
pub(crate) fn judge_arg(
    arg: &Expr,
    env: &JudgeEnv<'_>,
    number_arrays: &HashSet<u32>,
    integer_locals: &HashSet<u32>,
    ready: &HashSet<u32>,
) -> SpecParamRep {
    match arg {
        Expr::Integer(n) if i32::try_from(*n).is_ok() => SpecParamRep::I32,
        Expr::Integer(_) => SpecParamRep::F64,
        Expr::Number(_) => SpecParamRep::F64,
        Expr::LocalGet(id) => {
            if let Some(binding) = env.ta.get(id).filter(|_| ready.contains(id)) {
                SpecParamRep::TaPtr {
                    kind: binding.kind,
                    const_len: binding.const_len,
                }
            } else if number_arrays.contains(id) && ready.contains(id) {
                SpecParamRep::NumberArray
            } else if integer_locals.contains(id) {
                SpecParamRep::I32
            } else {
                SpecParamRep::Boxed
            }
        }
        _ => SpecParamRep::Boxed,
    }
}

fn judge_expr(
    e: &Expr,
    env: &JudgeEnv<'_>,
    number_arrays: &HashSet<u32>,
    integer_locals: &HashSet<u32>,
    ready: &HashSet<u32>,
    out: &mut HashMap<u32, Vec<Vec<SpecParamRep>>>,
) {
    if let Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } = e {
        if let Expr::FuncRef(fid) = callee.as_ref() {
            let judged: Vec<SpecParamRep> = args
                .iter()
                .map(|a| judge_arg(a, env, number_arrays, integer_locals, ready))
                .collect();
            out.entry(*fid).or_default().push(judged);
        }
    }
    // A closure body runs at an unknown time relative to this body's
    // bindings: it is judged as its own body, ready with only the bindings
    // proven for it at entry ([`ta_ready_at_entry`]), never this body's set.
    if let Expr::Closure {
        func_id,
        params,
        body,
        ..
    } = e
    {
        judge_sites_in_body(body, params, Some(*func_id), env, out);
        return;
    }
    perry_hir::walker::walk_expr_children(e, &mut |c| {
        judge_expr(c, env, number_arrays, integer_locals, ready, out)
    });
}

/// [`collect_spec_abi_facts_with`] over the module's own definite-init facts.
#[cfg(test)]
pub fn collect_spec_abi_facts(hir: &Module) -> SpecAbiModuleFacts {
    collect_spec_abi_facts_with(
        hir,
        &super::definite_init::collect(hir),
        &std::collections::BTreeSet::new(),
        &std::collections::BTreeSet::new(),
        &std::collections::BTreeSet::new(),
    )
}

/// Run the whole pre-pass on a module. `definite` is the module's
/// `collectors::definite_init` result: which typed-array bindings a body may
/// pass as `TaPtr` before its own statements ([`ta_ready_at_entry`]).
pub fn collect_spec_abi_facts_with(
    hir: &Module,
    definite: &super::DefiniteInit,
    proven_int32: &std::collections::BTreeSet<u32>,
    native_member_calls: &dyn crate::read_log::AskedIds,
    store_keys: &dyn crate::read_log::AskedIds,
) -> SpecAbiModuleFacts {
    let mut scan = scan_whole_module(hir);

    // An element store keyed by a local is length-safe only when that local is
    // provably an integer: a string key `"length"` truncates the receiver.
    // Local ids are module-unique, so the per-body integer facts union.
    let written_by_functions = locals_written_by_functions(hir);
    if !scan.index_set_local_keys.is_empty() {
        let mut integer_ids: HashSet<u32> =
            body_integer_locals(&hir.init, &[], &written_by_functions);
        for f in &hir.functions {
            integer_ids.extend(body_integer_locals(&f.body, &f.params, &HashSet::new()));
        }
        let pending = std::mem::take(&mut scan.index_set_local_keys);
        for (recv, key) in pending {
            if !integer_ids.contains(&key) {
                scan.len_unsafe_uses.insert(recv);
            }
        }
    }

    // Array-literal-bound, never-reassigned, non-closure-referenced locals:
    // proven plain arrays. Value is `Some(len)` when additionally no use could
    // have changed the length before/after construction (conservatively: the
    // local has NO uses outside element-access-receiver / TA-ctor-arg
    // positions — `len_unsafe_uses` records everything else).
    let mut array_literal_locals: HashMap<u32, Option<i64>> = HashMap::new();
    let mut number_array_bindings: HashSet<u32> = HashSet::new();
    let mut collect_array_literals = |stmts: &[Stmt]| {
        for s in stmts {
            if let Stmt::Let {
                id, init: Some(e), ..
            } = s
            {
                if scan.let_counts.get(id).copied() == Some(1)
                    && !scan.writes.contains(id)
                    && !scan.closure_refs.contains(id)
                {
                    if let Some(len) = array_literal_len(e) {
                        let exact = !scan.len_unsafe_uses.contains(id);
                        array_literal_locals.insert(*id, exact.then_some(len));
                        if is_number_array_literal(e) {
                            number_array_bindings.insert(*id);
                        }
                    }
                }
            }
        }
    };
    collect_array_literals(&hir.init);
    for f in &hir.functions {
        collect_array_literals(&f.body);
    }

    // Immutable, single-binding constructor lengths. Resolving this one
    // indirection keeps `new Float64Array(nodes)` equivalent to the literal
    // form without treating an arbitrary local as a non-view constructor.
    // `Some(len)` for a literal, `None` for a computed length
    // (`const n = rows.length * 7`): the form is proven, the value is not.
    let mut length_locals: HashMap<u32, Option<i64>> = HashMap::new();
    let mut collect_lengths = |stmts: &[Stmt]| {
        for s in stmts {
            if let Stmt::Let {
                id,
                mutable: false,
                init: Some(e),
                ..
            } = s
            {
                if scan.let_counts.get(id).copied() == Some(1)
                    && !scan.writes.contains(id)
                    && !scan.closure_refs.contains(id)
                    && !scan.boxed_prealloc.contains(id)
                    && !scan.other_bindings.contains(id)
                {
                    if let Some(len) = typed_array_length_literal(e) {
                        length_locals.insert(*id, Some(len));
                    } else if operator_result_is_never_object(e) {
                        length_locals.insert(*id, None);
                    }
                }
            }
        }
    };
    collect_lengths(&hir.init);
    for f in &hir.functions {
        collect_lengths(&f.body);
    }

    // Proven typed-array bindings: single TOP-LEVEL `let`/`const` bound to a
    // provably-non-view `TypedArrayNew` of a numeric kind (or `Uint8ArrayNew`),
    // never reassigned. A closure or function body that names one is ready
    // for it only when `definite_init` proves no reader there can run before
    // the `Let` ([`ta_ready_at_entry`]).
    let mut ta_bindings: HashMap<u32, SpecTaBinding> = HashMap::new();
    // The callee hoists the data pointer and length through the header once,
    // so only a sealed binding may be passed: observing `.buffer` rebinds the
    // storage, and `buffer.transfer()` detaches it.
    let exposed =
        super::sealed_buffers::buffer_exposure_with_keys(hir, native_member_calls, store_keys)
            .exposed;
    let mut collect_ta = |stmts: &[Stmt]| {
        for s in stmts {
            let Stmt::Let {
                id,
                init: Some(init),
                ..
            } = s
            else {
                continue;
            };
            let proven = match init {
                Expr::TypedArrayNew { kind, arg } if spec_ta_kind_is_numeric(*kind) => {
                    judge_ctor_arg(arg.as_deref(), &array_literal_locals, &length_locals)
                        .map(|const_len| (*kind, const_len))
                }
                // `new Uint8Array(x)` lowers to `Uint8ArrayNew`, not
                // `TypedArrayNew`, but births the same non-view byte store:
                // `js_uint8array_alloc` and `typed_array_alloc(UINT8, n)` both
                // brand it `GC_TYPE_BUFFER_UINT8ARRAY` (`store_alloc`, never a
                // view). The judge keeps `new Uint8Array(buffer)` boxed: only a
                // proven length or plain-array source is a copy.
                Expr::Uint8ArrayNew(arg) => {
                    judge_ctor_arg(arg.as_deref(), &array_literal_locals, &length_locals)
                        .map(|const_len| (perry_hir::TYPED_ARRAY_KIND_UINT8, const_len))
                }
                // `Buffer.alloc(size)` births a fresh owning byte cell (a
                // `BufferHeader`: u32 length at +0, inline bytes behind the
                // header, non-movable) for every size, or throws: it is never a
                // view, so its byte layout is a `Uint8Array`'s. The length is
                // constant only for a literal size (directly or through an
                // immutable local bound once to one). A fill or encoding
                // argument is left to the boxed path.
                Expr::BufferAlloc {
                    size,
                    fill: None,
                    encoding: None,
                } => Some((
                    perry_hir::TYPED_ARRAY_KIND_UINT8,
                    typed_array_length_literal(size).or_else(|| match size.as_ref() {
                        Expr::LocalGet(n) => length_locals.get(n).copied().flatten(),
                        _ => None,
                    }),
                )),
                _ => None,
            };
            let Some((kind, const_len)) = proven else {
                continue;
            };
            if exposed.contains(id)
                || scan.let_counts.get(id).copied() != Some(1)
                || scan.writes.contains(id)
                || scan.boxed_prealloc.contains(id)
            {
                continue;
            }
            ta_bindings.insert(id.to_owned(), SpecTaBinding { kind, const_len });
        }
    };
    collect_ta(&hir.init);
    for f in &hir.functions {
        collect_ta(&f.body);
    }

    // Judge every direct call site in init + function bodies, and in the
    // closure bodies they create (each as its own body).
    let mut call_sites: HashMap<u32, Vec<Vec<SpecParamRep>>> = HashMap::new();
    let env = JudgeEnv {
        ta: &ta_bindings,
        number_arrays: &number_array_bindings,
        definite,
        proven_int32,
        written_by_functions: &written_by_functions,
    };
    judge_sites_in_body(&hir.init, &[], None, &env, &mut call_sites);
    for f in &hir.functions {
        judge_sites_in_body(&f.body, &f.params, Some(f.id), &env, &mut call_sites);
    }

    SpecAbiModuleFacts {
        ta_bindings,
        call_sites,
    }
}

/// Whether an entry guard may lend `Array<Number>` to reads from `param_id`.
/// The descriptor proves the initial contents. Keep that proof only when the
/// body has enough work to amortize the walk, cannot call aliasing code, and
/// performs all reads before its first element write. Later writes therefore
/// cannot invalidate any read that consumed the proof.
pub(crate) fn guarded_number_array_param_eligible(stmts: &[Stmt], param_id: u32) -> bool {
    #[derive(Default)]
    struct Uses {
        read: bool,
        write: bool,
        call: bool,
    }

    fn scan_expr(expr: &Expr, param_id: u32, uses: &mut Uses) {
        match expr {
            Expr::Call { .. } | Expr::RegionCall { .. } | Expr::New { .. } => {
                uses.call = true;
                perry_hir::walker::walk_expr_children(expr, &mut |child| {
                    scan_expr(child, param_id, uses)
                });
            }
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } if matches!(object.as_ref(), Expr::LocalGet(id) if *id == param_id) =>
            {
                uses.read = true;
                scan_expr(index, param_id, uses);
            }
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            } if matches!(object.as_ref(), Expr::LocalGet(id) if *id == param_id) => {
                uses.write = true;
                scan_expr(index, param_id, uses);
                scan_expr(value, param_id, uses);
            }
            Expr::LocalGet(id) if *id == param_id => uses.read = true,
            Expr::Closure { .. } => {}
            _ => perry_hir::walker::walk_expr_children(expr, &mut |child| {
                scan_expr(child, param_id, uses)
            }),
        }
    }

    fn scan_stmts(stmts: &[Stmt], param_id: u32, uses: &mut Uses) {
        for stmt in stmts {
            scan_stmt(stmt, param_id, uses);
        }
    }

    fn scan_stmt(stmt: &Stmt, param_id: u32, uses: &mut Uses) {
        match stmt {
            Stmt::Let {
                init: Some(expr), ..
            }
            | Stmt::Expr(expr)
            | Stmt::Throw(expr) => scan_expr(expr, param_id, uses),
            Stmt::Return(Some(expr), _) => scan_expr(expr, param_id, uses),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                scan_expr(condition, param_id, uses);
                scan_stmts(then_branch, param_id, uses);
                if let Some(branch) = else_branch {
                    scan_stmts(branch, param_id, uses);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                scan_expr(condition, param_id, uses);
                scan_stmts(body, param_id, uses);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    scan_stmt(init, param_id, uses);
                }
                if let Some(condition) = condition {
                    scan_expr(condition, param_id, uses);
                }
                if let Some(update) = update {
                    scan_expr(update, param_id, uses);
                }
                scan_stmts(body, param_id, uses);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                scan_stmts(body, param_id, uses);
                if let Some(catch) = catch {
                    scan_stmts(&catch.body, param_id, uses);
                }
                if let Some(finally) = finally {
                    scan_stmts(finally, param_id, uses);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                scan_expr(discriminant, param_id, uses);
                for case in cases {
                    if let Some(test) = &case.test {
                        scan_expr(test, param_id, uses);
                    }
                    scan_stmts(&case.body, param_id, uses);
                }
            }
            Stmt::Labeled { body, .. } => scan_stmt(body, param_id, uses),
            Stmt::Let { init: None, .. }
            | Stmt::Return(None, _)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }

    fn contains_loop(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|stmt| match stmt {
            Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. } => true,
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => contains_loop(then_branch) || else_branch.as_deref().is_some_and(contains_loop),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                contains_loop(body)
                    || catch
                        .as_ref()
                        .is_some_and(|catch| contains_loop(&catch.body))
                    || finally.as_deref().is_some_and(contains_loop)
            }
            Stmt::Switch { cases, .. } => cases.iter().any(|case| contains_loop(&case.body)),
            Stmt::Labeled { body, .. } => contains_loop(std::slice::from_ref(body.as_ref())),
            _ => false,
        })
    }

    if !contains_loop(stmts) {
        return false;
    }
    let mut after_write = false;
    let mut saw_read = false;
    for stmt in stmts {
        let mut uses = Uses::default();
        scan_stmt(stmt, param_id, &mut uses);
        if uses.call || (uses.read && (after_write || uses.write)) {
            return false;
        }
        saw_read |= uses.read;
        after_write |= uses.write;
    }
    saw_read
}

#[cfg(test)]
mod tests;
