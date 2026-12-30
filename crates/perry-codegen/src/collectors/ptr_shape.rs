//! Representation-selection Phase 3b (`internals/representation.md`
//! §12-§14): shape-proven object locals (`Ptr<Shape>`).
//!
//! ## What this proves
//!
//! A function-local `let o = new C(...)` qualifies as a **shape-proven pointer
//! local** when static analysis proves that the object's shape (class identity,
//! key set, field layout, descriptor-free-ness, method table) cannot change for
//! the local's entire lifetime. Every field access on such a local then lowers
//! to the bare fixed-offset form — `load i64` slot, `and` POINTER_MASK, `gep
//! +header`, `gep` index, `load` — with **no per-access guard diamond** (no
//! volatile gate load, no 7-header-load shape check, no
//! `js_typed_feedback_class_field_*_guard` fallback arm, no `phi`), and method
//! calls on it lower to a **direct call with no shape guard**.
//!
//! ## Why it is sound without the runtime invalidators
//!
//! The guarded fast path checks the receiver shape and prototype guards
//! because a receiver at an arbitrary site can be any object. A `Ptr<Shape>`
//! local is instead
//! proven by **provenance + containment**:
//!
//! 1. **Provenance**: the local is initialized by exactly one `Stmt::Let` whose
//!    init is `new C(...)` — its dynamic class is *exactly* `C` (Perry class
//!    constructors cannot return an override object). Anon-shape literals
//!    (`{k: v}` closed shapes) and `{}` builder sites also lower to
//!    `Expr::New { class_name: "__AnonShape_…" }`, so records qualify through
//!    the same test. Since #7034 §4 a direct call to a module function
//!    carrying a **return-shape fact** is provenance of the same strength —
//!    that fact certifies the callee hands back a freshly allocated, unaliased
//!    `C` on every return path (`collectors/ptr_shape_returns.rs`).
//!    **One seed is suppressed** (#7152, `collectors/cjs_scaffolding.rs`):
//!    `cjs_wrap`'s own `const __cjs_module = { exports: {} }`, and only in a
//!    region that also binds the `var module = __cjs_module` alias that denies
//!    it under rule 2 — so it removes a value this walk would disqualify
//!    anyway. It was 31 % of all candidates on real dependency JS.
//! 2. **Containment**: every use of the local is a declared-chain field
//!    read/write/update or a vetted method call. Any other use — reassignment,
//!    closure capture, call argument, array/object element, throw,
//!    `delete`, freeze/seal, aliasing — disqualifies. The object is therefore
//!    unreachable from anywhere except this local, so no §5.2 barrier
//!    (defineProperty / delete / setPrototypeOf / Proxy / mutating Reflect)
//!    can reach it *through an alias*.
//!
//!    **Exception — the array-element position (#7034 §3).** `A.push(<the
//!    local>)` does NOT disqualify when `A` is an **element-shape-proven
//!    local array** (`collectors/ptr_shape_elements.rs`): that analysis bounds
//!    the array's own uses exactly as this rule bounds an object local's, so
//!    the containment region widens from one local to one local array and
//!    everything derived from it. `const r = A[i]` at an in-bounds site is
//!    provenance of the same `new`-strength for the same reason. Group
//!    integrity is enforced at the end of the `'cand` loop: if any member of
//!    an element group fails rule 2, every member is dropped, because one
//!    member adding a property reshapes the objects the others read.
//!
//!    **Exception — the return position (#7034 §4).** `return <the local>`
//!    does NOT disqualify. Containment exists to bound the object's aliases
//!    *while this function still reads it*, and a `return` is a terminator:
//!    every use of the local in this body either precedes it on that path or
//!    is unreachable from it, the sole exception being a `finally` block —
//!    which still runs before the caller resumes, and whose uses this same
//!    walk checks anyway. The caller cannot have touched the object yet, so
//!    no shape transition can have happened at any access this pass licenses.
//!    Returns nested inside a CLOSURE body are not exempt: that value escapes
//!    at an unbounded later time (`UseWalk::in_closure`).
//!    Named accessors on non-exported, non-nested classes without inheritance or
//!    computed members use this same proof. Each property read/write records the
//!    accessor as a method call for rule 3; field/accessor shadowing is excluded.
//!    Accessor call arguments conservatively carry no numeric parameter proof.
//!
//! 3. **`this`-flow containment**: the constructor chain, chain field
//!    initializers, and every method called on the local are walked with a
//!    strict `this`-usage discipline (field access on `this`, vetted
//!    `this.m()` / `super` chains only). Any leak of `this` as a value —
//!    which would create an alias the escape walk cannot see — disqualifies.
//! 4. **Dispatch stability**: method calls additionally require
//!    [`ModuleDispatchFacts::prototype_is_stable`] (the same module-level scan
//!    shipped for scalar-replacement method summaries, #5872) and no
//!    own-property write that could shadow the method (subsumed by rule 2:
//!    writes to non-declared-field names disqualify).
//! 5. **Module-wide unbounded-barrier policy (first increment)**: if the
//!    module contains *any* `Object.defineProperty`-family site, `delete`,
//!    `setPrototypeOf`/`__proto__` write, `Proxy` construction, or mutating
//!    `Reflect.*` call — regardless of target — ALL `Ptr<Shape>` promotion in
//!    the module is disabled (`ModuleDispatchFacts::shape_barrier_sites`).
//!    Rules 1-4 already bound every path to the object, so this module-wide
//!    kill is belt-and-braces against analysis blind spots; it is the
//!    conservative first-increment rule for the §5.2 barriers and
//!    still covers the common barrier-free module. (`eval` needs no kill:
//!    Perry never executes a runtime code string — see
//!    `perry-hir/src/eval_classifier.rs`.) Phase 5a consults this same
//!    per-module fact as a COST HEURISTIC only: its receiver is aliased across
//!    modules by construction, so its call sites carry runtime keys-token
//!    guards instead. Here, rule 2's containment IS the correctness argument
//!    (#7143, `collectors/proven_this.rs`).
//!
//!    **One exemption** (#7139, `collectors/cjs_scaffolding.rs`): the two
//!    `defineProperty` sites every `cjs_wrap`-compiled CommonJS module
//!    carries — Perry's own preamble `Object.defineProperty(require, 'name',
//!    …)` and the transpiler's `Object.defineProperty(exports, "__esModule",
//!    …)` — target module scaffolding whose every binding initializer is a
//!    field read, a function value, or nothing, so rule 1 can never seed it
//!    and rule 2's containment keeps every promoted object out of it. That
//!    initializer test is a whitelist, so widening rule 1's seed set (#7034
//!    §4's return-shape calls) cannot silently widen the exemption. Nothing
//!    else is exempt: any other target, any other key, a computed key, or any
//!    other barrier family still arms the kill.
//!
//! ## Numeric-proven fields
//!
//! For the READ side to keep today's `JsNumber`/`NativeRep::F64` semantics on a
//! bare `load double`, the analysis additionally proves per raw-f64-declared
//! field that **every reachable store** (constructor, chain field initializers,
//! method bodies, and in-function stores — an exhaustive set, by rule 2) is
//! number-producing by construction. Constructor/method parameter stores are
//! resolved through the actual argument expressions at the provenance `new` /
//! call sites. Fields that fail keep the bare load but surface as generic
//! `JsValue` (bit-identical — a NaN-boxed number IS its own double bits).
//! Store-side raw-slot discipline (plain-finite check + boxed-setter side
//! exit) is emitted at the access site regardless, so a NaN/Inf/non-number
//! store can never corrupt a scalar-masked slot the GC does not scan.
//!
//! ## GC contract (tagged-at-rest)
//!
//! The local's storage is untouched: the existing NaN-boxed slot, registered
//! as a rewritable root via `js_shadow_slot_bind` (the GC marks and rewrites
//! **through the bound alloca**, `gc/roots/shadow_stack.rs`). The raw pointer
//! is region-local SSA only: every access re-derives it from the slot, and
//! because the slot address escapes to the shadow-stack registry, LLVM cannot
//! CSE the reload across a safepoint — rebase-after-safepoint (`internals/representation.md` §13) falls
//! out of alias analysis. Raw pointers are never stored at rest.
//!
//! Gated by `PERRY_PTR_SHAPE_LOCALS` (default on; `0`/`off`/`false` disables —
//! keyed into the object cache). `PERRY_REPSEL_DEBUG=1` prints one line per
//! proven local at compile time.

use crate::collectors::proven_args::ArgRoute;
use crate::collectors::ptr_shape::numeric::ConstructionInputs;
use crate::collectors::ptr_shape::numeric::GroupInputs;
use crate::collectors::ptr_shape::numeric::NumericEnv;
use crate::collectors::ptr_shape::numeric::NumericFieldInputs;
use std::collections::{HashMap, HashSet};

use perry_hir::{Class, Expr, Stmt};

use super::ModuleDispatchFacts;
use super::ptr_shape_elements::ElementShapeFacts;
use super::ptr_shape_report as report;
use super::ptr_shape_report::ShapeDenial;
use crate::opt_report;

/// `PERRY_PTR_SHAPE_LOCALS` gate. Enabled by default; `=0`/`off`/`false`
/// disables shape-proven pointer-local selection (every access keeps today's
/// guarded lowering). Keyed into the object cache (`object_cache.rs`).
pub fn ptr_shape_locals_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_PTR_SHAPE_LOCALS"))
}

fn repsel_debug_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| std::env::var("PERRY_REPSEL_DEBUG").as_deref() == Ok("1"))
}

/// A function-local proven to hold exactly one object of `class_name` for its
/// entire lifetime, with a statically-immutable shape. See the module doc for
/// the full proof obligations.
#[derive(Debug, Clone)]
pub struct PtrShapeLocal {
    /// The provenance class — the exact dynamic class of the object.
    pub class_name: String,
    /// Raw-f64-declared chain fields whose every reachable store is proven
    /// number-producing: bare loads may claim `JsNumber`/`F64`. Other fields'
    /// bare loads surface as generic `JsValue` (bit-identical).
    pub numeric_fields: HashSet<String>,
    /// Source binding name, for `--opt-report` only.
    ///
    /// `Some` exclusively when [`crate::opt_report::enabled`] — an ordinary
    /// build allocates nothing for it. It exists because CONSUMPTION is
    /// recorded at property-access sites, which see only an
    /// `Expr::LocalGet(id)`: without the name on the fact the report could say
    /// "some local was consumed" but never "`totals` was **not**", and naming
    /// the value is the entire point of the distinction.
    pub report_name: Option<String>,
    /// Object model step 1: what this local's proof says about its literal
    /// family's added key (`layout_desc::FamilyAdd`), when it uses it.
    pub family: Option<std::sync::Arc<FamilyProof>>,
}

/// A `Ptr<Shape>` local's family-add facts (`expr/family_slot.rs`).
#[derive(Debug, Default)]
pub struct FamilyProof {
    /// Every layout word the object can carry is the family's birth state or
    /// the state holding the added key: born of a `new` whose raw-f64 lanes
    /// receive plain finite constants, and no declared-field store, method
    /// call or accessor can reach it. A store then writes the slot and the
    /// state word with no compare. For a class the program layouts lay out
    /// (`AddPresence::Hole`) there is one such word, its slots are boxed, so
    /// declared-field stores keep it, and a store writes the slot alone.
    pub exact: bool,
    /// Every store of the added key on this local writes a Number by
    /// construction (with `exact` and a present read: a JsNumber).
    pub numeric: bool,
    /// Reads of the added key that a store of it dominates (expression
    /// addresses): the key is present there.
    pub present_reads: HashSet<usize>,
}

/// Compile-time visibility: one stderr line per shape-proven local, plus a
/// process-wide running count. Only under `PERRY_REPSEL_DEBUG=1`.
///
/// Also feeds the `--opt-report` win column (#6952) — the two mechanisms
/// share this one call site so a future proof cannot appear in one and not
/// the other.
fn note_ptr_shape_local(
    id: u32,
    fact: &PtrShapeLocal,
    class: Option<&Class>,
    names: &HashMap<u32, String>,
    depths: &HashMap<u32, u32>,
) {
    // #7034 §4: `report::suppressed()` is set while the return-shape module
    // pre-pass re-runs this proof speculatively — see `SuppressScope`.
    if report::suppressed() {
        return;
    }
    if opt_report::enabled() {
        let fallback = format!("<local {id}>");
        let name = names.get(&id).map(String::as_str).unwrap_or(&fallback);
        opt_report::select_shape(
            name,
            id,
            depths.get(&id).copied().unwrap_or(0),
            format!(
                "class {} ({} numeric field(s) proven)",
                fact.class_name,
                fact.numeric_fields.len()
            ),
            class.and_then(|c| {
                opt_report::shape_ts_type(c, &fact.numeric_fields, fact.family.is_some())
            }),
        );
    }
    if !repsel_debug_enabled() {
        return;
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    eprintln!(
        "repsel: ptr-shape local id {id} class '{}' numeric_fields {:?} (total {n})",
        fact.class_name, fact.numeric_fields
    );
}

#[path = "ptr_shape_entry.rs"]
mod entry;
pub(crate) use entry::{
    collect_guarded_argument_route_locals, collect_shape_proven_ptr_locals,
    collect_shape_proven_ptr_locals_and_element_fields, expr_is_shape_barrier,
};

/// What one region's `Ptr<Shape>` proof established.
#[derive(Default)]
pub(crate) struct ShapeProof {
    /// Locals holding exactly one object of a known class object, with a
    /// statically immutable shape: field accesses lower to bare fixed-offset
    /// loads and method calls to direct calls.
    pub exact: HashMap<u32, PtrShapeLocal>,
    /// Group-wide numeric layouts of proven element arrays.
    pub element_fields: HashMap<u32, HashSet<String>>,
    /// #11759 (c′): locals bound to the guarded `new` of a repeatable class
    /// declaration, proven by every rule above except that the class OBJECT
    /// is not fixed: the instance belongs to whichever evaluation the binding
    /// holds. Every evaluation of one template runs the same constructor
    /// chain, field initializers and methods on the same arguments, and a
    /// later evaluation's captures are values of the same locals the first
    /// evaluation's are, so which fields hold a Number on every reachable
    /// store is a fact of the template (`numeric_fields`). The slot layout
    /// and the method table are not proven for a later evaluation's
    /// instance, so these locals never take the bare-load or direct-call
    /// forms: the facts feed only the Number-by-construction proof of values
    /// read from them.
    pub lineage: HashMap<u32, PtrShapeLocal>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CollectionPurpose {
    UnguardedRepresentation,
    GuardedArgumentRoute,
}

/// What the shape proof reads beside the body.
#[derive(Clone, Copy)]
pub(crate) struct ShapeInputs<'a> {
    pub(crate) boxed_vars: &'a HashSet<u32>,
    pub(crate) module_globals: &'a HashMap<u32, String>,
    pub(crate) classes: &'a HashMap<String, &'a Class>,
    pub(crate) module_dispatch: &'a ModuleDispatchFacts,
    pub(crate) not_bigint_locals: &'a HashSet<u32>,
    pub(crate) element_facts: &'a ElementShapeFacts,
    pub(crate) numeric_param_seeds: &'a HashSet<u32>,
}

fn collect_shape_proven_ptr_locals_impl(
    stmts: &[Stmt],
    ShapeInputs {
        boxed_vars,
        module_globals,
        classes,
        module_dispatch,
        not_bigint_locals,
        element_facts,
        numeric_param_seeds,
    }: ShapeInputs<'_>,
    purpose: CollectionPurpose,
) -> ShapeProof {
    // #7152: Perry's own `cjs_wrap` preamble, recognised once for this region.
    // One scan of the top-level statement list on anything else, then a
    // `Default` that suppresses nothing. See `cjs_scaffolding.rs`.
    let preamble = super::cjs_scaffolding::preamble_in_region(stmts);
    let bail = if !ptr_shape_locals_enabled() {
        Some(report::GATE_DISABLED)
    } else if purpose == CollectionPurpose::UnguardedRepresentation
        && module_dispatch.has_shape_barrier_sites()
    {
        Some(report::MODULE_BARRIER)
    } else {
        None
    };
    if let Some(denial) = bail {
        report::early_bail(stmts, boxed_vars, module_globals, &preamble, denial);
        return ShapeProof::default();
    }
    // `--opt-report` (#6952): binding names and loop depths for the values
    // this pass is about to accept or deny. Both walks are skipped entirely
    // when the report is off.
    let (names, depths) = if opt_report::enabled() {
        (report::local_names(stmts), report::loop_depths(stmts))
    } else {
        (HashMap::new(), HashMap::new())
    };
    if opt_report::enabled() {
        // Allocations that are never bound to a local — rule 1 can never see
        // them, and on real code they are the majority (#7034 §4).
        for site in report::unbound_new_sites(stmts, &preamble) {
            report::deny_alloc_site(&site);
        }
    }
    // Pass 1: `Stmt::Let { init: New }` candidates, same seed as scalar
    // replacement (excludes boxed and module-global locals — which also
    // excludes async/generator bodies, whose locals are boxed by the
    // async-to-generator transform), minus #7152's CommonJS module record.
    // Shared with `report::early_bail` so the collector and the report can
    // never disagree about what a candidate is.
    let mut candidates = report::candidate_seeds(stmts, boxed_vars, module_globals, &preamble);
    // #7034 §4: `const r = producer(...)` where `producer` carries a
    // return-shape fact is provenance of `new`-strength (module doc, rule 1).
    let return_seeds = super::ptr_shape_returns::find_return_shape_candidates(
        stmts,
        boxed_vars,
        module_globals,
        classes,
        module_dispatch,
        &mut candidates,
    );
    let return_seeded = &return_seeds.seeded;
    // #7034 §3: `const r = A[i]` at an in-bounds site on an element-shape-
    // proven local array is provenance of `new C(...)` strength (module doc,
    // rule 2's array-element exception). The seeds are already filtered for
    // boxed / module-global / multi-`Let` ids and for the GC rooting
    // obligation by `collectors/ptr_shape_elements.rs`.
    let mut element_seeded: HashSet<u32> = HashSet::new();
    for (id, class_name) in super::ptr_shape_elements::element_read_seeds(stmts, element_facts) {
        candidates.insert(id, class_name);
        element_seeded.insert(id);
    }
    // #8103: a direct inline array callback's element parameter is the same
    // provenance route as a licensed indexed read. Unlike every other seed it
    // is a parameter binding, so the use walk expects zero `Let` sites.
    let mut callback_seeded: HashSet<u32> = HashSet::new();
    for (id, class_name) in element_facts.callback_param_seeds() {
        candidates.insert(id, class_name.to_owned());
        callback_seeded.insert(id);
    }
    if candidates.is_empty() && element_facts.is_empty() {
        return ShapeProof::default();
    }
    // Class-level admission BEFORE the use walk so the walk's chain-field
    // membership tests are meaningful.
    candidates.retain(|id, class_name| {
        match report::admission_cause(classes, class_name, &chain_classes(classes, class_name)) {
            None => true,
            Some(cause)
                if chain_classes(classes, class_name)
                    .iter()
                    .any(|c| !c.getters.is_empty() || !c.setters.is_empty()) =>
            {
                let chain = chain_classes(classes, class_name);
                // Widen only contained, direct-new locals. Return/element and
                // routed-this proofs retain their existing accessor refusal.
                let admitted = purpose == CollectionPurpose::UnguardedRepresentation
                    && !module_dispatch.has_shape_barrier_sites()
                    && !chain.is_empty()
                    && !super::this_as_value::class_chain_extends_builtin_error(chain[0], classes)
                    && !super::this_as_value::class_chain_has_unmodeled_base(chain[0], classes)
                    && chain.iter().all(|c| {
                        !c.is_imported_stub()
                            && c.aliases.is_empty()
                            && c.extends_expr.is_none()
                            && c.native_extends.is_none()
                            && !c.heritage_lexically_shadowed
                            && !c.has_evaluated_members()
                            && c.fields.iter().all(|f| f.key_expr.is_none())
                            && named_accessors_are_disjoint(c)
                    })
                    && {
                        let data: HashSet<_> = chain
                            .iter()
                            .flat_map(|c| {
                                c.fields
                                    .iter()
                                    .map(|f| f.name.as_str())
                                    .chain(c.methods.iter().map(|m| m.name.as_str()))
                            })
                            .collect();
                        chain.iter().all(|c| {
                            c.getters
                                .iter()
                                .chain(&c.setters)
                                .all(|(p, _)| !data.contains(p.as_str()))
                        })
                    };
                if !admitted {
                    report::deny_local(*id, &names, &depths, Some(class_name), cause);
                }
                admitted
            }
            Some(cause) => {
                report::deny_local(*id, &names, &depths, Some(class_name), cause);
                false
            }
        }
    });
    if candidates.is_empty() && element_facts.is_empty() {
        return ShapeProof::default();
    }

    // Alias pre-pass: `const alias = candidate` (the exact-receiver inliner
    // materializes compound-assign receivers this way — `__cmpd_base_N`).
    // A non-mutable Let whose init is a bare LocalGet of a candidate (or of
    // another alias) tracks the SAME object; its uses follow the same rules
    // and attribute to the root. Mutable, boxed, or module-global aliases
    // stay untracked — a bare reference to the candidate through them then
    // disqualifies via the use walk, which is the sound default.
    let mut alias_edges: Vec<(u32, u32)> = Vec::new();
    collect_alias_edges(stmts, &mut alias_edges);
    let mut roots: HashMap<u32, u32> = candidates.keys().map(|id| (*id, *id)).collect();
    loop {
        let mut changed = false;
        for (alias, src) in &alias_edges {
            if candidates.contains_key(alias)
                || boxed_vars.contains(alias)
                || module_globals.contains_key(alias)
                || roots.contains_key(alias)
            {
                continue;
            }
            if let Some(&root) = roots.get(src) {
                roots.insert(*alias, root);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Pass 2: strict use walk.
    let mut walk = UseWalk {
        candidates: &candidates,
        roots: &roots,
        classes,
        module_dispatch,
        disqualified: HashSet::new(),
        let_counts: HashMap::new(),
        lineage_seeded: HashSet::new(),
        field_stores: HashMap::new(),
        method_calls: HashMap::new(),
        new_args: HashMap::new(),
        element_pushes: HashMap::new(),
        const_local_inits: HashMap::new(),
        disq_reasons: HashMap::new(),
        family_stores: HashMap::new(),
        family_reads: HashSet::new(),
        family_present: HashMap::new(),
        family_frames: Vec::new(),
        field_reads: HashSet::new(),
        escape_ctx: report::ESC_BARE_REFERENCE,
        return_seeded,
        element_seeded: &element_seeded,
        element_facts,
        in_closure: false,
        purpose,
    };
    walk.walk_stmts(stmts);
    let UseWalk {
        disqualified,
        let_counts,
        field_stores,
        method_calls,
        new_args,
        element_pushes,
        const_local_inits,
        disq_reasons,
        field_reads,
        lineage_seeded,
        family_stores,
        family_reads,
        family_present,
        ..
    } = walk;
    // An Array literal of numbers is numeric storage only while nothing but
    // element and `length` reads use it.
    let mut const_local_inits = const_local_inits;
    numeric::retain_unwritten_literal_arrays(stmts, &[], &mut const_local_inits);
    // #7770: locals whose every write is number-producing by construction —
    // they let a provenance `new C(i, i + 1)` resolve its parameters.
    let mut numeric_locals = collect_numeric_by_construction_locals(
        stmts,
        ConstructionInputs {
            boxed_vars,
            module_globals,
            not_bigint_locals,
            const_local_inits: &const_local_inits,
            // #8619: this is the `Ptr<Shape>` provenance pass (feeds `is_numeric_expr`),
            // not the local rooting proof; it has no specialized `TaPtr` context, so
            // no view binding is spec-proven here.
            numeric_ta_views: &HashSet::new(),
            // #10777: the per-receiver proof supplies its own `members` /
            // `numeric_fields`; this locals fixpoint feeds it, so it must stay
            // empty here or the two would be mutually recursive.
            shape_members: &HashSet::new(),
            shape_numeric_fields: &HashSet::new(),
            written_elsewhere: module_dispatch.globals_written_by_functions(module_globals),
        },
    );
    // A spec entry has validated these parameters before entering this body.
    // Unlike a TypeScript annotation, that is runtime evidence, so derived
    // object-literal values such as `base + i` are numeric by construction in
    // this clone while the public fallback remains conservative.
    numeric_locals.extend(numeric_param_seeds.iter().copied());
    // #7770: one numeric-field verdict per element group, computed from the
    // union of every member's stores and the meet over every push's `new`
    // arguments (see `ptr_shape_numeric.rs`). Consulted by the `'cand` loop
    // in place of the per-member proof, which cannot see sibling stores. The
    // claim is honest even though member verdicts are not in yet: group
    // integrity below drops EVERY member's fact when any member fails, and a
    // dropped fact takes its claim with it.
    let groups = element_facts.group_members();
    let mut group_numeric = prove_group_numeric_fields(
        classes,
        module_dispatch,
        element_facts,
        GroupInputs {
            groups: &groups,
            roots: &roots,
            field_stores: &field_stores,
            method_calls: &method_calls,
            new_args: &new_args,
            element_pushes: &element_pushes,
            not_bigint_locals,
            const_local_inits: &const_local_inits,
            numeric_locals: &numeric_locals,
        },
    );
    let mut out = HashMap::new();
    let mut lineage = HashMap::new();
    // `--opt-report`: one closure so every `continue` below has a matching
    // one-line recording. Behaviour is unchanged — `deny` is a no-op when
    // the report is off.
    let deny = |id: &u32, class_name: &String, why: ShapeDenial| {
        report::deny_local(*id, &names, &depths, Some(class_name), why);
    };
    'cand: for (id, class_name) in &candidates {
        if disqualified.contains(id) {
            deny(
                id,
                class_name,
                disq_reasons
                    .get(id)
                    .copied()
                    .unwrap_or(report::ESC_BARE_REFERENCE),
            );
            continue;
        }
        let expected_let_count = if callback_seeded.contains(id) { 0 } else { 1 };
        if let_counts.get(id).copied().unwrap_or(0) != expected_let_count {
            deny(id, class_name, report::MULTIPLE_LET);
            continue;
        }
        // Every alias of this root must itself be single-Let (a re-declared
        // alias id would leave a second binding the proof does not cover).
        if roots
            .iter()
            .any(|(m, r)| r == id && m != id && let_counts.get(m).copied().unwrap_or(0) != 1)
        {
            deny(id, class_name, report::ALIAS_NOT_SINGLE_LET);
            continue;
        }
        let chain = chain_classes(classes, class_name);
        let fields = chain_field_names(&chain);
        let methods = chain_method_map(&chain);
        let called = method_calls.get(id);
        // Constructor chain + field initializers must not leak `this`. All
        // methods called on the local must be `this`-flow safe and the module
        // must prove the method table stable. ONE implementation, shared with
        // the group-scope numeric proof (#7770) — this gate licenses a bare
        // unchecked `load double`, so two drifting copies would be a
        // miscompile waiting to happen, not a missed optimization.
        let mut analysis = match chain_this_flow_verdict(
            classes,
            module_dispatch,
            class_name,
            &chain,
            &fields,
            &methods,
            called,
        ) {
            Ok(analysis) => analysis,
            Err(why) => {
                deny(id, class_name, why);
                continue 'cand;
            }
        };
        let store_records = std::mem::take(&mut analysis.store_records);
        let super_call_args = std::mem::take(&mut analysis.super_call_args);
        let internally_invoked = std::mem::take(&mut analysis.internally_invoked);
        let members: HashSet<u32> = roots
            .iter()
            .filter(|(_, r)| *r == id)
            .map(|(m, _)| *m)
            .collect();
        // #7034 §4: a return-shape-seeded candidate NEVER claims numeric
        // fields. The numeric proof is an EXHAUSTIVE-reachable-store proof,
        // and the producer's own stores (`acc.weight = …` inside the callee)
        // are not in this region at all — claiming `JsNumber` off the
        // constructor's stores alone would let a guard-free `load double` in
        // a number context read a slot the producer had put a string in. The
        // shape proof by itself still retires the whole guard diamond; this
        // is the same stand-down `collectors/proven_this.rs` makes, for the
        // same reason.
        let numeric_fields = if return_seeded.contains(id) {
            HashSet::new()
        } else if let Some(group_root) = element_facts.member_group_root(*id) {
            // #7034 §3 / #7770: an element-group member cannot discharge the
            // exhaustive-reachable-store obligation from its own stores — a
            // sibling's `r.score = "s"` is a store this proof never sees.
            // The GROUP can: containment bounds every reference to the
            // group's objects to its members and provenance `new`s, and
            // `prove_group_numeric_fields` unions exactly those. Every
            // member carries the group verdict or nothing.
            group_numeric.get(&group_root).cloned().unwrap_or_default()
        } else {
            let single_new_list: [&[Expr]; 1] = [new_args.get(id).copied().unwrap_or(&[])];
            prove_numeric_fields(
                &chain,
                NumericFieldInputs {
                    members: &members,
                    this_stores: &store_records,
                    local_stores: field_stores.get(id).map(Vec::as_slice).unwrap_or(&[]),
                    new_arg_lists: &single_new_list,
                    method_calls: called,
                    super_call_args: &super_call_args,
                    internally_invoked: &internally_invoked,
                    not_bigint_locals,
                    const_local_inits: &const_local_inits,
                    numeric_locals: &numeric_locals,
                },
            )
        };
        if lineage_seeded.contains(id) {
            // A field-representation fact of the template, never a layout or
            // dispatch fact of one class object: see [`ShapeProof::lineage`].
            let fact = PtrShapeLocal {
                family: None,
                class_name: class_name.clone(),
                numeric_fields,
                report_name: None,
            };
            for (member, root) in &roots {
                if root == id {
                    lineage.insert(*member, fact.clone());
                }
            }
            continue;
        }
        let family = (family_stores.contains_key(id) || family_reads.contains(id)).then(|| {
            let stores = family_stores.get(id).map(Vec::as_slice).unwrap_or(&[]);
            let exact = !return_seeded.contains(id)
                && (!field_stores.contains_key(id) || family_word_is_fixed(class_name))
                && !method_calls.contains_key(id)
                && family_birth_is_exact(class_name, new_args.get(id).copied());
            let numeric = !stores.is_empty()
                && stores.iter().all(|v| {
                    expr_numeric_by_construction(
                        v,
                        NumericEnv {
                            param_env: &ParamEnv::None,
                            members: &members,
                            numeric_fields: &HashSet::new(),
                            not_bigint_locals,
                            const_local_inits: &const_local_inits,
                            numeric_locals: &numeric_locals,
                            numeric_ta_views: &HashSet::new(),
                        },
                        0,
                    )
                });
            let present_reads = if exact {
                family_present.get(id).cloned().unwrap_or_default()
            } else {
                HashSet::new()
            };
            std::sync::Arc::new(FamilyProof {
                exact,
                numeric,
                present_reads,
            })
        });
        let fact = PtrShapeLocal {
            family,
            class_name: class_name.clone(),
            numeric_fields,
            // Only when the report is on; an ordinary build allocates nothing.
            report_name: opt_report::enabled().then(|| {
                names
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| format!("<local {id}>"))
            }),
        };
        note_ptr_shape_local(
            *id,
            &fact,
            classes.get(class_name).copied(),
            &names,
            &depths,
        );
        // #10793. Beside the `select()` it annuls, so the two cannot drift.
        let accessed = field_reads.contains(id)
            || field_stores.contains_key(id)
            || method_calls.contains_key(id);
        report::note_no_access_site(*id, &fact, accessed);
        // Aliases carry the same fact: they hold the same object, their slots
        // are equally shadow-bound, and access sites key on the local they
        // actually reference.
        for (member, root) in &roots {
            if root == id && member != id {
                out.insert(*member, fact.clone());
            }
        }
        out.insert(*id, fact);
    }
    // #7034 §3 group integrity. Every member of an element group references
    // an object the OTHER members also reach, so a member that failed rule 2
    // — `r.extra = 1`, a closure capture, an opaque call — can transition the
    // shape of objects the surviving members would then read guard-free. The
    // group is therefore all-or-nothing. Dropping is the conservative
    // direction and needs no fixpoint: removing members never admits one.
    if !element_facts.is_empty() {
        for members in groups.values() {
            if members.iter().any(|m| !out.contains_key(m)) {
                // The insert loop above gives every ALIAS of a promoted root
                // the same fact, because an alias holds the same object. The
                // removal has to follow: dropping `row` while `const a = row`
                // keeps a guard-free proof of a shape a sibling just
                // transitioned is exactly the hole all-or-nothing exists to
                // close. (CodeRabbit, PR #7149.)
                let doomed: Vec<u32> = members
                    .iter()
                    .copied()
                    .chain(
                        roots
                            .iter()
                            .filter(|(_, r)| members.contains(r))
                            .map(|(m, _)| *m),
                    )
                    .collect();
                for m in &doomed {
                    if out.remove(m).is_some() {
                        report::deny_local(
                            *m,
                            &names,
                            &depths,
                            candidates.get(m).map(String::as_str),
                            report::ESC_ELEMENT_GROUP,
                        );
                    }
                }
            }
        }
    }
    // #7170 R2: a dynamic method call names one implementation only while
    // its receiver keeps the exact shape/containment fact that licensed the
    // resolution. Candidate discovery runs before the full use, constructor,
    // and method-body proofs, so enforce that dependency after every ordinary
    // rejection (including element-group all-or-nothing). Iterate to a
    // fixpoint for chains such as `a.makeB().makeC()` represented by bound
    // intermediate locals.
    loop {
        let doomed_roots: Vec<u32> = return_seeds
            .method_receivers
            .iter()
            .filter_map(|(result, receiver)| {
                (out.contains_key(result) && !out.contains_key(receiver)).then_some(*result)
            })
            .collect();
        if doomed_roots.is_empty() {
            break;
        }
        for root in doomed_roots {
            let doomed: Vec<u32> = roots
                .iter()
                .filter_map(|(member, member_root)| (*member_root == root).then_some(*member))
                .collect();
            for member in doomed {
                if out.remove(&member).is_some() {
                    report::deny_local(
                        member,
                        &names,
                        &depths,
                        candidates.get(&member).map(String::as_str),
                        report::RETURN_METHOD_RECEIVER_UNPROVEN,
                    );
                }
            }
        }
    }
    // A group-wide layout claim is usable only when every reference-bearing
    // member survived the exact-shape proof. Direct `A[i].field` groups have
    // no members, so their all-inline provenance verdict survives vacuously.
    group_numeric.retain(|root, _| {
        groups
            .get(root)
            .is_some_and(|members| members.iter().all(|member| out.contains_key(member)))
    });
    let element_fields = element_facts.proven_array_numeric_fields(&group_numeric);
    // Object model step 1: the surviving proofs' Number-valued family reads.
    for fact in out.values() {
        if let Some(family) = fact.family.as_ref().filter(|f| f.exact && f.numeric) {
            crate::layout_desc::note_family_numeric_reads(family.present_reads.iter().copied());
        }
    }
    ShapeProof {
        exact: out,
        element_fields,
        lineage,
    }
}

/// Object model step 1: a direct literal birth whose layout word is the
/// family's birth state: every raw-f64 lane of the family's birth receives a
/// finite numeric constant, so the birth never takes the downgrading
/// constructor path.
fn family_birth_is_exact(class_name: &str, args: Option<&[Expr]>) -> bool {
    let (Some(args), Some(add)) = (args, crate::layout_desc::family_add_of(class_name)) else {
        return false;
    };
    let rep = add.birth_rep;
    if args.len() != add.birth_keys as usize {
        return false;
    }
    // A literal with a function value may be born complete on a layout of its
    // own (`static_constfn::birth_literal`), which has no slot for the add.
    if matches!(add.presence, crate::layout_desc::AddPresence::Hole { .. })
        && args
            .iter()
            .any(|a| matches!(a, Expr::Closure { .. } | Expr::FuncRef(_)))
    {
        return false;
    }
    args.iter().enumerate().all(|(i, a)| {
        let lane = if i < 32 { (rep >> (2 * i)) & 3 } else { 0 };
        lane != 1
            || match a {
                Expr::Number(n) => n.is_finite(),
                Expr::Integer(_) => true,
                _ => false,
            }
    })
}

/// Whether no store to a declared field can move an object of the family off
/// its layout word (`AddPresence::Hole`: the layout's slots are boxed).
fn family_word_is_fixed(class_name: &str) -> bool {
    crate::layout_desc::family_add_of(class_name)
        .is_some_and(|add| matches!(add.presence, crate::layout_desc::AddPresence::Hole { .. }))
}

#[path = "ptr_shape_aliases.rs"]
mod aliases;
pub(super) use aliases::collect_alias_edges;

// ── Class-level admission ──────────────────────────────────────────────────

/// The chain (self first) when every link is a modeled, accessor-free,
/// computed-free, statically-extended user class; `None`-equivalent (empty)
/// otherwise.
pub(super) fn chain_classes<'a>(
    classes: &HashMap<String, &'a Class>,
    class_name: &str,
) -> Vec<&'a Class> {
    let mut out = Vec::new();
    let mut current = Some(class_name.to_string());
    let mut seen = HashSet::new();
    while let Some(name) = current {
        if !seen.insert(name.clone()) || out.len() > 64 {
            return Vec::new();
        }
        let Some(class) = classes.get(&name).copied() else {
            return Vec::new();
        };
        out.push(class);
        current = class.extends_name.clone();
    }
    out
}

/// Class-level admission. Delegates to
/// [`super::ptr_shape_report::admission_cause`], which enumerates the same
/// disqualifiers and additionally *names* the first one that fired so
/// `--opt-report` can report it. Keeping one implementation means the gate
/// and the explanation can never disagree.
///
/// The disqualifiers are: an empty/unresolvable chain, a getter or setter, a
/// computed member or computed field key, a dynamic or lexically-shadowed
/// `extends`, an `extends` ClassId with no resolvable `extends_name`, a
/// native base, and (from the shipped scalar-replacement rejections) a
/// built-in Error base or an unmodeled base — the latter two install fields
/// or stamp their method surface as own properties at run time.
pub(super) fn chain_admissible(classes: &HashMap<String, &Class>, class_name: &str) -> bool {
    let chain = chain_classes(classes, class_name);
    super::ptr_shape_report::admission_cause(classes, class_name, &chain).is_none()
}

pub(super) fn chain_field_names(chain: &[&Class]) -> HashSet<String> {
    let mut out = HashSet::new();
    for class in chain {
        out.extend(class.fields.iter().map(|f| f.name.clone()));
    }
    out
}

/// Named accessors can share the existing containment proof when no own
/// field/method shadows them. Static accessors remain excluded.
pub(super) fn named_accessors_are_disjoint(class: &Class) -> bool {
    let mut names: HashSet<&str> = class.fields.iter().map(|f| f.name.as_str()).collect();
    names.extend(class.methods.iter().map(|f| f.name.as_str()));
    let mut get = HashSet::new();
    let mut set = HashSet::new();
    !class.is_exported
        && !class.is_nested
        && class.decorators.is_empty()
        && class.fields.iter().all(|f| f.decorators.is_empty())
        && class
            .constructor
            .as_ref()
            .is_none_or(|f| f.params.iter().all(|p| p.default.is_none()))
        && class
            .methods
            .iter()
            .all(|f| f.params.iter().all(|p| p.default.is_none()))
        && class.getters.iter().all(|(_, f)| f.params.is_empty())
        && class.setters.iter().all(|(_, f)| {
            f.params.len() == 1
                && f.params
                    .iter()
                    .all(|p| !p.is_rest && p.default.is_none() && p.decorators.is_empty())
        })
        && class.getters.iter().chain(&class.setters).all(|(n, f)| {
            f.captures.is_empty()
                && f.decorators.is_empty()
                && !names.contains(format!("__get_{n}").as_str())
                && !names.contains(format!("__set_{n}").as_str())
        })
        && class.static_accessor_names.is_empty()
        && class
            .getters
            .iter()
            .all(|(n, _)| !n.starts_with('#') && !names.contains(n.as_str()) && get.insert(n))
        && class
            .setters
            .iter()
            .all(|(n, _)| !n.starts_with('#') && !names.contains(n.as_str()) && set.insert(n))
}

/// Whether one class in the resolved chain declares the same instance method
/// name more than once. Overrides in different classes are intentional and
/// remain resolvable by the prototype chain; duplicate declarations within a
/// single class are different because JavaScript selects the last declaration
/// while several Perry symbol/collector paths still select the first.
pub(super) fn chain_has_duplicate_method_names(chain: &[&Class]) -> bool {
    chain.iter().any(|class| {
        let mut names = HashSet::new();
        class
            .methods
            .iter()
            .any(|method| !names.insert(method.name.as_str()))
    })
}

/// name -> (owning class name, method function), first (most-derived) wins —
/// matching JS prototype-chain resolution for an exact-class instance.
pub(super) fn chain_method_map<'a>(
    chain: &[&'a Class],
) -> HashMap<String, (String, &'a perry_hir::Function)> {
    let mut out: HashMap<String, (String, &perry_hir::Function)> = HashMap::new();
    for class in chain {
        for method in &class.methods {
            out.entry(method.name.clone())
                .or_insert_with(|| (class.name.clone(), method));
        }
        for (name, function) in &class.getters {
            out.entry(format!("__get_{name}"))
                .or_insert_with(|| (class.name.clone(), function));
        }
        for (name, function) in &class.setters {
            out.entry(format!("__set_{name}"))
                .or_insert_with(|| (class.name.clone(), function));
        }
    }
    out
}

// ── Pass 2: strict use walk ────────────────────────────────────────────────

/// A recorded store into a candidate's field, with enough context to resolve
/// parameter-mediated values later.
#[derive(Clone, Copy)]
enum StoreValue<'a> {
    /// Value expression in function scope (a direct `o.f = expr` store).
    Direct(&'a Expr),
    /// `++`/`--` — always numeric when the old value is numeric (recorded as
    /// unconditionally numeric: ToNumeric of a proven-number field is that
    /// number; non-proven fields are not claimed numeric anyway).
    Update,
}

/// #7770: one provenance record per push into an element-shape-proven array,
/// feeding the group-wide numeric proof
/// (`ptr_shape_numeric.rs::prove_group_numeric_fields`).
enum ElementPush<'a> {
    /// `A.push(new C(...))` — the inline argument list.
    Inline(&'a [Expr]),
    /// `A.push(v)` — a vetted producer local; its argument list is the one
    /// `UseWalk::new_args` records at its `Let`.
    Producer(u32),
    /// A value shape E2 admits into no proven array. Unreachable while the
    /// element walk and this walk see the same tree; recorded (rather than
    /// skipped) so drift between them forfeits the group's numeric claim
    /// instead of silently narrowing the provenance meet.
    Opaque,
}

struct UseWalk<'a> {
    candidates: &'a HashMap<u32, String>,
    /// Tracked member id (candidate or const alias) -> root candidate id.
    roots: &'a HashMap<u32, u32>,
    classes: &'a HashMap<String, &'a Class>,
    module_dispatch: &'a ModuleDispatchFacts,
    disqualified: HashSet<u32>,
    let_counts: HashMap<u32, u32>,
    /// root candidate -> (field name, store value) for in-function stores.
    field_stores: HashMap<u32, Vec<(String, StoreValue<'a>)>>,
    /// root candidate -> method name -> per-call-site argument lists.
    method_calls: HashMap<u32, HashMap<String, Vec<&'a [Expr]>>>,
    /// root candidate -> the provenance `new C(...)` argument list.
    new_args: HashMap<u32, &'a [Expr]>,
    /// #7770: proven element-array root -> one [`ElementPush`] per push.
    element_pushes: HashMap<u32, Vec<ElementPush<'a>>>,
    /// Non-tracked `const` locals' init expressions (single-Let only; a
    /// re-declared id is poisoned to `None`). Lets the numeric-field proof
    /// chase one level through `const v = i * 0.5`-style temps.
    const_local_inits: HashMap<u32, Option<&'a Expr>>,
    /// `--opt-report` (#6952): root candidate -> the FIRST use that
    /// disqualified it. Purely observational — `disqualified` is the set the
    /// proof consults; this only records why.
    disq_reasons: HashMap<u32, ShapeDenial>,
    /// Object model step 1: root -> the values its family-add stores write.
    family_stores: HashMap<u32, Vec<&'a Expr>>,
    /// Roots with any family-add read.
    family_reads: HashSet<u32>,
    /// Family-add reads a store of the key dominates (expression addresses).
    family_present: HashMap<u32, HashSet<usize>>,
    /// One frame per enclosing statement list: the roots whose family key a
    /// completed earlier statement of that list stored.
    family_frames: Vec<HashSet<u32>>,
    /// `--opt-report` (#10793): roots with a declared-field READ. The other
    /// four access shapes already land in `field_stores`/`method_calls`, so
    /// together they decide `report::note_no_access_site`.
    field_reads: HashSet<u32>,
    /// The escape kind a bare `LocalGet` in the current position implies.
    /// Parent arms narrow it (`return`, call argument, array element, …) so
    /// the report can say *how* the object escaped, not just that it did.
    escape_ctx: ShapeDenial,
    /// #7034 §4: candidates whose provenance is a return-shape-carrying CALL
    /// rather than a `new`. Their `Let` init is an `Expr::Call`, which rule 1
    /// would otherwise reject as `LET_INIT_NOT_NEW`.
    return_seeded: &'a HashSet<u32>,
    /// #7034 §3: candidates whose provenance is an in-bounds `A[i]` element
    /// read. Their `Let` init is an `Expr::IndexGet`, which rule 1 would
    /// otherwise reject as `LET_INIT_NOT_NEW`.
    element_seeded: &'a HashSet<u32>,
    /// #11759 (c′): candidates whose provenance is a class declaration's
    /// guarded `new` (`ClassIsFirstEvaluation ? new C(..) : new <binding>(..)`).
    /// The object is an instance of SOME evaluation of `C`'s template, not
    /// necessarily of the shared class: see [`ShapeProof::lineage`].
    lineage_seeded: HashSet<u32>,
    /// #7034 §3: the element-shape-proven arrays of this region. Consulted to
    /// decide whether a `push` is a contained element position.
    element_facts: &'a ElementShapeFacts,
    /// #7034 §4: are we inside a closure body? A `return <candidate>` there
    /// escapes at an unbounded later time, so the return exemption (module
    /// doc, rule 2) does NOT apply — only the enclosing function's own
    /// returns are terminators for this local's lifetime.
    in_closure: bool,
    /// Whether this walk is proving the broad guard-free representation or
    /// only a fresh-object route protected by an exact argument guard.
    purpose: CollectionPurpose,
}

impl<'a> UseWalk<'a> {
    /// Root candidate for a tracked member id (candidate or alias).
    fn tracked_root(&self, id: u32) -> Option<u32> {
        self.roots.get(&id).copied()
    }

    fn disq(&mut self, id: u32, why: ShapeDenial) {
        if let Some(root) = self.tracked_root(id) {
            self.disqualified.insert(root);
            self.note_reason(root, why);
        }
    }

    /// Disqualify a root that has already been resolved.
    fn disq_root(&mut self, root: u32, why: ShapeDenial) {
        self.disqualified.insert(root);
        self.note_reason(root, why);
    }

    /// First reason wins: it is the use the developer will find first, and
    /// later uses are usually consequences of the same escape.
    fn note_reason(&mut self, root: u32, why: ShapeDenial) {
        if !opt_report::enabled() {
            return;
        }
        self.disq_reasons.entry(root).or_insert(why);
    }

    /// #10793; report-only. See [`Self::field_reads`].
    fn note_field_read(&mut self, root: u32) {
        if opt_report::enabled() {
            self.field_reads.insert(root);
        }
    }

    /// Run `f` with the bare-reference escape kind narrowed to `why`.
    fn with_ctx(&mut self, why: ShapeDenial, f: impl FnOnce(&mut Self)) {
        let previous = self.escape_ctx;
        self.escape_ctx = why;
        f(self);
        self.escape_ctx = previous;
    }

    fn candidate_chain_has_field(&self, root: u32, property: &str) -> bool {
        let Some(class_name) = self.candidates.get(&root) else {
            return false;
        };
        let chain = chain_classes(self.classes, class_name);
        chain
            .iter()
            .any(|c| c.fields.iter().any(|f| f.name == property))
    }

    /// Object model step 1: `property` is the first key the root's literal
    /// family adds after birth (`layout_desc::FamilyAdd`). Its uses are not
    /// a shape change this proof must forbid: the family is born with its
    /// slot and the birth keys keep theirs. An access compares the layout
    /// word against the two family states unless [`FamilyProof::exact`]
    /// proves the word is one of them (`expr/family_slot.rs`). Element
    /// groups and callback parameters share their objects with siblings, so
    /// they keep the old rule.
    fn family_add_use(&self, root: u32, property: &str) -> bool {
        self.purpose == CollectionPurpose::UnguardedRepresentation
            && !self.element_seeded.contains(&root)
            && self.element_facts.member_group_root(root).is_none()
            && !self
                .element_facts
                .callback_param_seeds()
                .any(|(id, _)| id == root)
            && self.candidates.get(&root).is_some_and(|class_name| {
                crate::layout_desc::family_add(class_name, property).is_some()
            })
    }

    fn walk_stmts(&mut self, stmts: &'a [Stmt]) {
        self.family_frames.push(HashSet::new());
        for s in stmts {
            self.walk_stmt(s);
            // A completed `o.k = v;` statement dominates every later
            // statement of this list and everything nested in them.
            if let Some(root) = self.family_store_stmt_root(s)
                && let Some(frame) = self.family_frames.last_mut()
            {
                frame.insert(root);
            }
        }
        self.family_frames.pop();
    }

    /// The root of `s` when it is exactly a family-add store statement.
    fn family_store_stmt_root(&self, s: &Stmt) -> Option<u32> {
        let Stmt::Expr(e) = s else {
            return None;
        };
        let (object, property) = match e {
            Expr::PropertySet {
                object, property, ..
            } => (object.as_ref(), property.as_str()),
            Expr::PutValueSet {
                target,
                key,
                receiver,
                ..
            } => match (target.as_ref(), receiver.as_ref(), key.as_ref()) {
                (Expr::LocalGet(a), Expr::LocalGet(b), Expr::String(k)) if a == b => {
                    (target.as_ref(), k.as_str())
                }
                _ => return None,
            },
            _ => return None,
        };
        let Expr::LocalGet(id) = object else {
            return None;
        };
        let root = self.tracked_root(*id)?;
        self.family_add_use(root, property).then_some(root)
    }

    fn walk_stmt(&mut self, s: &'a Stmt) {
        match s {
            Stmt::Let { id, init, .. } => {
                if self.candidates.contains_key(id) {
                    *self.let_counts.entry(*id).or_insert(0) += 1;
                    if let Some(Expr::New { args, .. }) = init.as_ref() {
                        self.new_args.insert(*id, args.as_slice());
                        for a in args {
                            self.walk_expr(a);
                        }
                        return;
                    }
                    // #11759 (c′): `new C(..)` through a repeatable class
                    // declaration's binding. Both arms construct with the same
                    // arguments through the same template constructor; the
                    // later-evaluation arm's arguments are the same
                    // expressions, so walking that arm alone covers them.
                    if let Some(Expr::Conditional {
                        condition,
                        then_expr,
                        else_expr,
                        ..
                    }) = init.as_ref()
                        && let (
                            Expr::ClassIsFirstEvaluation { .. },
                            Expr::New { args, .. },
                            Expr::NewDynamic { .. },
                        ) = (condition.as_ref(), then_expr.as_ref(), else_expr.as_ref())
                    {
                        self.lineage_seeded.insert(*id);
                        self.new_args.insert(*id, args.as_slice());
                        self.walk_expr(condition);
                        self.walk_expr(else_expr);
                        return;
                    }
                    // #7034 §4: a return-shape-seeded candidate's provenance
                    // is the CALL. It records no `new_args` — the constructor
                    // ran in the callee, so the numeric-field proof stands
                    // down for these candidates entirely (see the `'cand`
                    // loop). Walk the complete call so OTHER candidates passed
                    // as arguments still escape and a tracked method receiver
                    // records the call for pass 3's `this`-flow audit.
                    if self.return_seeded.contains(id)
                        && let Some(call @ (Expr::Call { .. } | Expr::RegionCall { .. })) =
                            init.as_ref()
                    {
                        self.walk_expr(call);
                        return;
                    }
                    // #7034 §3: an element-read seed's provenance is the
                    // `A[i]` read. Both operands are bare `LocalGet`s of the
                    // array and its proven induction variable — neither is a
                    // `Ptr<Shape>` candidate, so there is nothing to walk. A
                    // `for…of` record binds the element through its private
                    // value local (`const r = __iterator_value`), which the
                    // element walk licensed at the record's binding prefix.
                    if self.element_seeded.contains(id)
                        && matches!(
                            init.as_ref(),
                            Some(
                                Expr::IndexGet { .. } | Expr::RegionOut { .. } | Expr::LocalGet(_)
                            )
                        )
                    {
                        return;
                    }
                    // A candidate whose Let init is not the New (var-redecl
                    // seed) is not provenance-stable.
                    self.disq(*id, report::LET_INIT_NOT_NEW);
                } else if !self.roots.contains_key(id) {
                    // Plain local: remember single-Let const inits for the
                    // numeric proof; poison re-declared ids.
                    if let Stmt::Let {
                        mutable: false,
                        init: Some(init),
                        ..
                    } = s
                    {
                        match self.const_local_inits.entry(*id) {
                            std::collections::hash_map::Entry::Vacant(e) => {
                                e.insert(Some(init));
                            }
                            std::collections::hash_map::Entry::Occupied(mut e) => {
                                e.insert(None);
                            }
                        }
                    } else {
                        self.const_local_inits.insert(*id, None);
                    }
                    if let Some(e) = init {
                        self.walk_expr(e);
                    }
                    return;
                } else if let Some(root) = self.tracked_root(*id) {
                    // Alias binding: `const alias = <member of same root>` is
                    // the tracked edge itself — count it, don't treat the
                    // init's LocalGet as an escape. Any other init shape for
                    // an alias id disqualifies the root (re-declared alias).
                    *self.let_counts.entry(*id).or_insert(0) += 1;
                    match init.as_ref() {
                        Some(Expr::LocalGet(src)) if self.tracked_root(*src) == Some(root) => {
                            return;
                        }
                        _ => self.disq_root(root, report::ALIAS_NOT_SINGLE_LET),
                    }
                }
                if let Some(e) = init {
                    self.walk_expr(e);
                }
            }
            Stmt::Expr(e) => self.walk_expr(e),
            Stmt::Throw(e) => self.with_ctx(report::ESC_THROWN, |w| w.walk_expr(e)),
            Stmt::Return(opt, _) => {
                if let Some(e) = opt {
                    // #7034 §4: `return <tracked local>` is exempt — see the
                    // module doc, rule 2. Only the bare form: `return {a: o}`
                    // or `return f(o)` embeds the object in a value whose
                    // other references this walk has not bounded, and a
                    // return inside a closure body is not a terminator for
                    // the enclosing function's local.
                    if !self.in_closure
                        && let Expr::LocalGet(id) = e
                        && let Some(root) = self.tracked_root(*id)
                    {
                        let class = self.classes[&self.candidates[&root]];
                        if class.getters.is_empty() && class.setters.is_empty() {
                            return;
                        }
                        // Returning an accessor instance exposes its
                        // class prototype to later calls of this birth.
                        self.disq_root(root, report::ESC_RETURN);
                        return;
                    }
                    self.with_ctx(report::ESC_RETURN, |w| w.walk_expr(e));
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.walk_expr(condition);
                self.walk_stmts(then_branch);
                if let Some(eb) = else_branch {
                    self.walk_stmts(eb);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.walk_expr(condition);
                self.walk_stmts(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    self.walk_stmt(init.as_ref());
                }
                if let Some(c) = condition {
                    self.walk_expr(c);
                }
                if let Some(u) = update {
                    self.walk_expr(u);
                }
                self.walk_stmts(body);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.walk_stmts(body);
                if let Some(c) = catch {
                    self.walk_stmts(&c.body);
                }
                if let Some(f) = finally {
                    self.walk_stmts(f);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.walk_expr(discriminant);
                for case in cases {
                    if let Some(t) = &case.test {
                        self.walk_expr(t);
                    }
                    self.walk_stmts(&case.body);
                }
            }
            Stmt::Labeled { body, .. } => self.walk_stmt(body.as_ref()),
            Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }

    fn note_accessor(&mut self, root: u32, property: &str, setter: bool) {
        let class_name = &self.candidates[&root];
        let key = format!("__{}_{property}", if setter { "set" } else { "get" });
        let chain = chain_classes(self.classes, class_name);
        if chain_method_map(&chain).contains_key(&key) {
            // Empty arguments conservatively deny parameter-mediated numeric
            // stores while still vetting the accessor's complete this-flow.
            self.method_calls
                .entry(root)
                .or_default()
                .entry(key)
                .or_default()
                .push(&[]);
        } else {
            self.disq_root(root, report::ESC_UNDECLARED_PROPERTY);
        }
    }

    fn walk_expr(&mut self, e: &'a Expr) {
        match e {
            // Safe: declared-chain field read on a tracked member.
            Expr::PropertyGet {
                object, property, ..
            } => {
                if let Expr::LocalGet(id) = object.as_ref()
                    && let Some(root) = self.tracked_root(*id)
                {
                    self.note_field_read(root);
                    if self.family_add_use(root, property)
                        && !self.candidate_chain_has_field(root, property)
                    {
                        self.family_reads.insert(root);
                        if self.family_frames.iter().any(|f| f.contains(&root)) {
                            self.family_present
                                .entry(root)
                                .or_default()
                                .insert(e as *const Expr as usize);
                        }
                    } else if !self.candidate_chain_has_field(root, property) {
                        self.note_accessor(root, property, false);
                    }
                    return;
                }
                self.walk_expr(object);
            }
            // Safe: declared-chain field write on a tracked member (value must
            // not reference the same object — that would embed an untracked
            // alias reachable through a field read).
            Expr::PropertySet {
                object,
                property,
                value,
                ..
            } => {
                if let Expr::LocalGet(id) = object.as_ref()
                    && let Some(root) = self.tracked_root(*id)
                {
                    if self.family_add_use(root, property) {
                        // A family-slot store: not a declared field.
                        self.family_stores.entry(root).or_default().push(value);
                    } else if !self.candidate_chain_has_field(root, property) {
                        self.note_accessor(root, property, true);
                    } else {
                        self.field_stores
                            .entry(root)
                            .or_default()
                            .push((property.clone(), StoreValue::Direct(value)));
                    }
                    // The value walk is position-aware: a field read of the
                    // same object is safe; a BARE reference to it (e.g.
                    // `o.self = o`) hits the LocalGet arm and escapes.
                    self.with_ctx(report::ESC_ELEMENT, |w| w.walk_expr(value));
                    return;
                }
                self.walk_expr(object);
                self.walk_expr(value);
            }
            Expr::PropertyUpdate {
                object, property, ..
            } => {
                if let Expr::LocalGet(id) = object.as_ref()
                    && let Some(root) = self.tracked_root(*id)
                {
                    if !self.candidate_chain_has_field(root, property) {
                        self.disq_root(root, report::ESC_UNDECLARED_PROPERTY);
                    } else {
                        self.field_stores
                            .entry(root)
                            .or_default()
                            .push((property.clone(), StoreValue::Update));
                    }
                    return;
                }
                self.walk_expr(object);
            }
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } => {
                if let (Expr::LocalGet(id), Expr::LocalGet(rid), Expr::String(property)) =
                    (target.as_ref(), receiver.as_ref(), key.as_ref())
                    && id == rid
                    && let Some(root) = self.tracked_root(*id)
                {
                    if self.family_add_use(root, property) {
                        // A family-slot store: not a declared field.
                        self.family_stores.entry(root).or_default().push(value);
                    } else if !self.candidate_chain_has_field(root, property) {
                        self.note_accessor(root, property, true);
                    } else {
                        self.field_stores
                            .entry(root)
                            .or_default()
                            .push((property.clone(), StoreValue::Direct(value)));
                    }
                    self.with_ctx(report::ESC_ELEMENT, |w| w.walk_expr(value));
                    return;
                }
                self.walk_expr(target);
                self.walk_expr(key);
                self.walk_expr(value);
                self.walk_expr(receiver);
            }
            // Method call on a tracked member: receiver-position use is safe
            // when the method is chain-resolvable; `this`-flow safety is
            // vetted in pass 3. Tracked references in ARGS still escape.
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
                if let Expr::PropertyGet {
                    object, property, ..
                } = callee.as_ref()
                {
                    if let Expr::LocalGet(id) = object.as_ref()
                        && let Some(root) = self.tracked_root(*id)
                    {
                        let class_name = &self.candidates[&root];
                        let chain = chain_classes(self.classes, class_name);
                        let resolvable = chain_method_map(&chain).contains_key(property);
                        if !resolvable {
                            self.disq_root(root, report::ESC_UNRESOLVED_METHOD);
                        } else {
                            self.method_calls
                                .entry(root)
                                .or_default()
                                .entry(property.clone())
                                .or_default()
                                .push(args.as_slice());
                        }
                        for (param_index, a) in args.iter().enumerate() {
                            // An audited exact-class argument clone may
                            // preserve this position only when the tracked
                            // argument is distinct from the receiver and
                            // every other source argument.
                            if resolvable
                                && super::proven_args::route_preserves_argument_containment(
                                    self.module_dispatch,
                                    self.candidates,
                                    self.roots,
                                    Some(root),
                                    Some(class_name),
                                    ArgRoute {
                                        method: property,
                                        param_index,
                                        arg: a,
                                        call_args: args,
                                    },
                                )
                            {
                                continue;
                            }
                            self.with_ctx(report::ESC_CALL_ARGUMENT, |w| w.walk_expr(a));
                        }
                        return;
                    }

                    // In the route-only proof, method lowering may establish
                    // the receiver class after this analysis (notably for
                    // `this.m(fresh)`). Preserve the fresh argument only when
                    // all emitted clones with this method name and position
                    // agree on its class AND preserve containment. The fact is
                    // invisible to ordinary field/method lowering and is
                    // consumed only beside the live class+ShapeId guard.
                    if self.purpose == CollectionPurpose::GuardedArgumentRoute
                        && matches!(object.as_ref(), Expr::This | Expr::LocalGet(_))
                    {
                        self.walk_expr(object);
                        for (param_index, arg) in args.iter().enumerate() {
                            if super::proven_args::route_preserves_argument_containment(
                                self.module_dispatch,
                                self.candidates,
                                self.roots,
                                None,
                                None,
                                ArgRoute {
                                    method: property,
                                    param_index,
                                    arg,
                                    call_args: args,
                                },
                            ) {
                                continue;
                            }
                            self.with_ctx(report::ESC_CALL_ARGUMENT, |walk| walk.walk_expr(arg));
                        }
                        return;
                    }
                }
                self.walk_expr(callee);
                for a in args {
                    self.with_ctx(report::ESC_CALL_ARGUMENT, |w| w.walk_expr(a));
                }
            }
            // `o.m(...xs)` hands `o` to the member as `this`, as `o.m(x)`
            // does (ECMA-262 13.3.6.2): the callee is no plain field read.
            Expr::CallSpread { callee, .. } => {
                if let Expr::PropertyGet { object, .. } = callee.as_ref()
                    && let Expr::LocalGet(id) = object.as_ref()
                    && let Some(root) = self.tracked_root(*id)
                {
                    self.disq_root(root, report::ESC_UNRESOLVED_METHOD);
                }
                perry_hir::walker::walk_expr_children(e, &mut |c| self.walk_expr(c));
            }
            // A tracked member passed to a constructor escapes as an argument.
            Expr::New { args, .. } => {
                for a in args {
                    self.with_ctx(report::ESC_CALL_ARGUMENT, |w| w.walk_expr(a));
                }
            }
            // Container literals: a tracked member becomes an element.
            Expr::Array(items, _) => {
                for i in items {
                    self.with_ctx(report::ESC_ELEMENT, |w| w.walk_expr(i));
                }
            }
            // Barriers / hard escapes on a tracked member itself.
            Expr::Delete(inner) => {
                match inner.as_ref() {
                    Expr::PropertyGet { object, .. }
                    | Expr::IndexGet { object, .. }
                    | Expr::RegionOut { object, .. } => {
                        if let Expr::LocalGet(id) = object.as_ref()
                            && self.tracked_root(*id).is_some()
                        {
                            self.disq(*id, report::ESC_DELETE);
                            return;
                        }
                    }
                    _ => {}
                }
                self.walk_expr(inner);
            }
            Expr::ObjectFreeze(t) | Expr::ObjectSeal(t) | Expr::ObjectPreventExtensions(t) => {
                if let Expr::LocalGet(id) = t.as_ref()
                    && self.tracked_root(*id).is_some()
                {
                    self.disq(*id, report::ESC_FREEZE);
                    return;
                }
                self.walk_expr(t);
            }
            // Reassignment / bare reference / numeric update = escape.
            Expr::LocalSet(id, v) => {
                self.disq(*id, report::ESC_REASSIGNED);
                self.walk_expr(v);
            }
            Expr::LocalGet(id) => {
                let why = self.escape_ctx;
                self.disq(*id, why);
            }
            Expr::Update { id, .. } => {
                self.disq(*id, report::ESC_REASSIGNED);
            }
            // #7034 §3: `A.push(<tracked local>)` is a contained element
            // position when `A` is element-shape-proven — the array's own uses
            // are bounded by `collectors/ptr_shape_elements.rs` exactly as
            // rule 2 bounds an object local's, so no alias escapes the region.
            // Any other array, any other value shape, keeps today's escape.
            Expr::ArrayPush {
                array_id, value, ..
            } => {
                self.disq(*array_id, report::ESC_CONTAINER_MUTATOR);
                // #7770: record the provenance argument list for the
                // group-wide numeric proof. Only pushes into a PROVEN array
                // are recorded — for any other array no group exists to
                // consume them.
                if let Some(root) = self.element_facts.proven_array_root(*array_id) {
                    let push = match value.as_ref() {
                        Expr::New { args, .. } => ElementPush::Inline(args.as_slice()),
                        Expr::LocalGet(v)
                            if self.element_facts.push_is_contained(*v, *array_id) =>
                        {
                            ElementPush::Producer(*v)
                        }
                        _ => ElementPush::Opaque,
                    };
                    self.element_pushes.entry(root).or_default().push(push);
                }
                if let Expr::LocalGet(v) = value.as_ref()
                    && self.element_facts.push_is_contained(*v, *array_id)
                {
                    return;
                }
                self.with_ctx(report::ESC_ELEMENT, |w| w.walk_expr(value));
            }
            // Id-keyed variants the child walker cannot see.
            Expr::ArrayPushSpread { array_id, .. }
            | Expr::ArrayUnshift { array_id, .. }
            | Expr::ArraySplice { array_id, .. }
            | Expr::ArrayCopyWithin { array_id, .. } => {
                self.disq(*array_id, report::ESC_CONTAINER_MUTATOR);
                self.with_ctx(report::ESC_ELEMENT, |w| {
                    perry_hir::walker::walk_expr_children(e, &mut |c| w.walk_expr(c))
                });
            }
            Expr::ArrayPop(id) | Expr::ArrayShift(id) => {
                self.disq(*id, report::ESC_CONTAINER_MUTATOR);
            }
            Expr::SetAdd { set_id, .. } => {
                self.disq(*set_id, report::ESC_CONTAINER_MUTATOR);
                self.with_ctx(report::ESC_ELEMENT, |w| {
                    perry_hir::walker::walk_expr_children(e, &mut |c| w.walk_expr(c))
                });
            }
            Expr::WithSet { fallback, .. } => {
                if let perry_hir::WithSetFallback::Local(id) = fallback {
                    self.disq(*id, report::ESC_BARE_REFERENCE);
                }
                perry_hir::walker::walk_expr_children(e, &mut |c| self.walk_expr(c));
            }
            // Closures: captured or body-referenced tracked members escape
            // (capture machinery + frame lifetime).
            Expr::Closure {
                body,
                captures,
                mutable_captures,
                ..
            } => {
                for c in captures.iter().chain(mutable_captures.iter()) {
                    self.disq(*c, report::ESC_CLOSURE_CAPTURE);
                }
                let outer = self.in_closure;
                self.in_closure = true;
                self.walk_stmts(body);
                self.in_closure = outer;
            }
            // Everything else: recurse into children; a bare LocalGet of a
            // candidate in any unhandled position hits the LocalGet arm above
            // and escapes. Note: closure BODIES are Vec<Stmt>, handled above;
            // walk_expr_children yields only Expr children.
            _ => {
                perry_hir::walker::walk_expr_children(e, &mut |c| self.walk_expr(c));
            }
        }
    }
}

#[path = "ptr_shape_this_flow.rs"]
mod this_flow;
pub(super) use this_flow::ThisFlowAnalysis;
use this_flow::ThisStoreRecord;
use this_flow::chain_this_flow_verdict;

/// Pass 4 — the numeric-field machinery: the number-by-construction expression
/// proof, the per-candidate and per-element-group (#7770) reachable-store
/// proofs, and the numeric-by-construction locals fixpoint. Split out to stay
/// under the 2000-line CI gate; still a child module, so `use super::*`
/// reaches the collector's private items.
#[path = "ptr_shape_numeric.rs"]
pub(crate) mod numeric;
use numeric::{
    ParamEnv, collect_numeric_by_construction_locals, expr_numeric_by_construction,
    prove_group_numeric_fields, prove_numeric_fields,
};
pub(crate) use numeric::{
    RegionNumberAssumptions, collect_numeric_by_construction_locals_in_region,
    region_number_flow_reads, region_store_value_is_number,
};
// #8105: the same locals fixpoint, consumed outside the `Ptr<Shape>` pass by
// `collectors/number_by_construction.rs`.
pub(in crate::collectors) use numeric::collect_numeric_by_construction_locals as collect_numeric_by_construction_locals_for_type_analysis;

/// `--opt-report` (#6952) end-to-end tests. Kept in a sibling file for the
/// file-size gate; still a child module, so `use super::*` reaches the
/// collector's private items.
#[cfg(test)]
#[path = "ptr_shape_opt_report_tests.rs"]
mod opt_report_tests;

/// #7770 group-wide numeric proof tests. Same sibling-file arrangement.
#[cfg(test)]
#[path = "ptr_shape_group_numeric_tests.rs"]
mod group_numeric_tests;
