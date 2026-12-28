//! Dispatch-stability facts for the scalar-replacement method summary (#5872).
//!
//! [`simple_scalar_method_summary`](super::simple_scalar_method_summary) proves
//! that a method *body* is a numeric expression over `this.<field>`. Scalar
//! replacement of the receiver needs a second, independent proof: that
//! `obj.m(...)` still RESOLVES to that class method at the call site. JS lets
//! user code break the lookup after the object is constructed:
//!
//! * an own-property write shadows the prototype method — `(obj as any).m =
//!   () => 99` wins over `C.prototype.m`;
//! * a prototype mutation replaces the method — `C.prototype.m = fn`,
//!   `Object.defineProperty(C.prototype, "m", …)`, `let p = C.prototype; p.m =
//!   fn` — and it can happen in *another* function, in a constructor, or in a
//!   field initializer, i.e. nowhere near the `new`.
//!
//! Codegen's escape check keeps a summarized receiver scalar-replaced, but the summary only
//! inspects the class *declaration*, so a post-construction shadow is invisible and `obj.m()`
//! would fold to the field value (#5872: `ownMethodWrite()` would return 14, not 99). The
//! perry-transform exact-receiver inliner, the other layer that folds `obj.m()` into a
//! field read, invalidates its facts on exactly those mutations.
//!
//! Two fact sets supply the missing half:
//!
//! * [`ModuleDispatchFacts`] — module-scoped: which classes' prototypes are
//!   named anywhere in the module. Naming is normally enough, because a named
//!   prototype can be aliased and written through. The one exception is a
//!   fully-contained, immutable alias used only by the lowered
//!   `Object.getOwnPropertyNames(proto)` / `typeof proto[key]` /
//!   `proto[key].bind(...)` introspection pattern; that pattern never exposes
//!   or mutates the prototype object. A per-function mutation walk cannot see
//!   this; the mutation typically lives in a helper the constructor calls.
//! * [`collect_candidate_property_writes`] — function-scoped: which property
//!   names are written directly on each scalar-replacement candidate.
//!
//! Both are deliberately narrow: they only ever *remove* a receiver from the
//! scalar-replaced set, and only when it is the target of a summarized method
//! call. Plain field scalar replacement is untouched.

use std::collections::{HashMap, HashSet};

use perry_hir::{Class, Expr, Module, Stmt};

use super::cjs_scaffolding::CjsScaffolding;

/// Everything in a module that can change what `C.prototype.<m>` resolves to.
#[derive(Debug, Clone)]
pub struct ModuleDispatchFacts {
    /// Classes whose prototype object is named — read or written — anywhere in
    /// the module. Reading is normally enough: `let p = C.prototype; p.m = fn`
    /// mutates through an alias, and `<Class>.prototype.<m> = fn` lowers to
    /// `Expr::RegisterPrototypeMethod` only when the recogniser matches. The
    /// contained read-only reflection exception is proved before this set is
    /// populated; see [`read_only_prototype_reads`].
    prototype_touched_classes: HashSet<String>,
    /// A prototype was named through an expression that cannot be attributed to
    /// a declared class (`k.prototype`, `x.constructor.prototype`, …). Nothing
    /// in the module can then be trusted to keep a stable method table.
    opaque_prototype_mutation: bool,
    /// Representation-selection Phase 3b: the module contains at least one
    /// §5.2 shape-barrier site (`Object.defineProperty` family, `delete`,
    /// `setPrototypeOf`/`__proto__` write, `Proxy`, mutating `Reflect.*`).
    /// Under the first-increment conservative policy, any such site disables
    /// ALL `Ptr<Shape>` promotion in the module. See
    /// `collectors/ptr_shape.rs` for the rule's soundness discussion.
    shape_barrier_sites: bool,
    /// Representation-selection Phase 4a.3: the module contains an indexed
    /// write through a `.prototype` object (`Array.prototype[0] = …`). A
    /// polluted prototype changes what a HOLE read observes through the
    /// chain, and the guard-free `Ptr<NumArray>` read cannot consult the
    /// runtime pollution byte — any such site disables all `Ptr<NumArray>`
    /// promotion in the module. See `collectors/ptr_numarray.rs`.
    numarray_prototype_index_barriers: bool,
    /// Representation-selection Phase 5a: the module contains at least one
    /// `Object.freeze` / `Object.seal` / `Object.preventExtensions` site.
    ///
    /// This is deliberately NOT part of `shape_barrier_sites`. For a Phase 3b
    /// `Ptr<Shape>` LOCAL the freeze family needs no module-wide kill: the
    /// containment walk proves no alias to the object exists at all, and a
    /// freeze of the local itself disqualifies it directly
    /// (`ptr_shape.rs`'s `Expr::ObjectFreeze` arm). A proven `this` has no
    /// such containment — the receiver is owned by the CALLER and is
    /// therefore aliased by construction, so `Object.freeze(c)` followed by
    /// `c.m()` would let a guard-free raw store silently succeed where the
    /// spec requires a strict-mode `TypeError`. Any freeze-family site in the
    /// module therefore disables proven-`this` clones **that contain a
    /// `this.field` write**; read-only clones are unaffected.
    freeze_barrier_sites: bool,
    /// Representation-selection Phase 3b, #7034 §4: **return-shape facts**.
    /// `FuncId` -> the exact class every value this module-level function can
    /// return. Populated only for functions that provably hand back a FRESH,
    /// UNALIASED object of one class on every return path
    /// (`collectors/ptr_shape_returns.rs`); a call to such a function is then
    /// a rule-1 provenance seed exactly as `new C(...)` is.
    return_shape_functions: HashMap<u32, String>,
    /// Representation-selection Phase 3b, #7170 R2: `(owning class, method
    /// name, method FuncId)` -> the exact class freshly returned by that
    /// instance method. The caller-side proof additionally requires an exact
    /// shape-proven receiver and stable prototype dispatch before consulting
    /// this table.
    return_shape_methods: HashMap<(String, String, u32), String>,
    /// Representation-selection Phase 3b, #7170 R2: LOCAL imported function
    /// name -> exact anonymous-record class returned by its source body.
    /// Populated by the compile driver from a whole-program pre-pass over
    /// final HIR, after this module's own barrier/producer facts are collected.
    imported_return_shapes: HashMap<String, String>,
    /// #8774: exact-shape argument clones installed after clone eligibility is
    /// known. The containment walk consults this table only for a statically
    /// resolved method call whose tracked argument class exactly matches the
    /// clone's guarded parameter.
    argument_shape_routes: HashMap<(String, String, usize), ArgumentShapeRoute>,
    /// Representation-selection Phase 3b, #7170 R1: `LocalId` -> `FuncId` for
    /// every local that provably names one closure literal, module-wide.
    ///
    /// Perry's own `cjs_wrap` puts every CommonJS module body in an IIFE, so a
    /// module-level `function` declaration lowers to `Stmt::Let { init:
    /// Expr::Closure }` — never a `hir.functions` entry — and a call to it to
    /// `Call { callee: LocalGet(id) }`, never `Expr::FuncRef`, which is all
    /// #7107's caller-side seed accepted. #7170 §6 measured that as 91.6% of
    /// dependency-JS allocation sites.
    ///
    /// The proof is in `collectors/spec_abi_sites.rs`
    /// (`single_binding_closure_locals`), beside the module-wide reassignment
    /// scan it rests on.
    closure_bindings: HashMap<u32, u32>,
    /// Object model step 3: `const` bindings proven to hold exactly an
    /// instance of one class (`spec_abi_sites::single_binding_families`).
    new_bindings: HashMap<u32, String>,
    /// Object model step 3: `const` bindings to `Object.create(P)` -> the
    /// binding id of `P` (`spec_abi_sites::single_binding_families`).
    ocreate_bindings: HashMap<u32, u32>,
    /// Bindings whose typed array or buffer some use could hand to code that
    /// reads its `.buffer` (`collectors/sealed_buffers.rs`). `None` when never
    /// computed, which seals nothing.
    buffer_exposure: Option<super::sealed_buffers::BufferExposure>,
    pub(super) quiet_ta_store_keys:
        crate::read_log::SiteSet<u32, { crate::codegen::FactsTable::quiet_ta_store_keys as u8 }>,
    pub(super) numeric_ta_store_keys:
        crate::read_log::SiteSet<u32, { crate::codegen::FactsTable::numeric_ta_store_keys as u8 }>,
    /// Typed-array element sites by `element_offset`: the kind every receiver
    /// value of the site has that is not `null` or `undefined`
    /// (`ElisionFacts::ta_elements` without its nullish bit).
    pub(super) ta_site_kinds: std::collections::BTreeMap<u32, u8>,
    /// The program's array iteration protocol is unreachable for an ordinary
    /// Array: no iteration member is writable (`expr::array_iteration_facts`
    /// is 0, so `js_array_record_enter` answers the indexed mode for every
    /// array) and `%ArrayIteratorPrototype%` never gains `return`
    /// (`arrayRecordClose` lowers to nothing). A record `for…of` over a
    /// proven Array is then exactly its indexed walk. Installed by codegen
    /// from the whole-program facts; false (keep the iterator mode) when
    /// never installed.
    array_record_protocol_dead: bool,
    /// Locals some function or class body of the module writes
    /// (`spec_abi_sites::locals_written_by_functions`). `None` when never
    /// computed: every module binding then counts as written.
    written_by_functions: Option<HashSet<u32>>,
    /// The module globals among them, selected at the first question.
    globals_written: std::sync::OnceLock<HashSet<u32>>,
}

#[derive(Debug, Clone)]
struct ArgumentShapeRoute {
    class_name: String,
    preserves_containment: bool,
}

impl Default for ModuleDispatchFacts {
    /// Fail safe: a fact set that was never populated must not license the
    /// scalar-method summary (nor any `Ptr<Shape>` promotion).
    fn default() -> Self {
        Self {
            prototype_touched_classes: HashSet::new(),
            opaque_prototype_mutation: true,
            shape_barrier_sites: true,
            numarray_prototype_index_barriers: true,
            freeze_barrier_sites: true,
            return_shape_functions: HashMap::new(),
            return_shape_methods: HashMap::new(),
            imported_return_shapes: HashMap::new(),
            argument_shape_routes: HashMap::new(),
            closure_bindings: HashMap::new(),
            new_bindings: HashMap::new(),
            ocreate_bindings: HashMap::new(),
            buffer_exposure: None,
            quiet_ta_store_keys: Default::default(),
            numeric_ta_store_keys: Default::default(),
            ta_site_kinds: Default::default(),
            array_record_protocol_dead: false,
            written_by_functions: None,
            globals_written: Default::default(),
        }
    }
}

impl ModuleDispatchFacts {
    /// The module bindings a body other than the top level writes. An
    /// analysis that judges a binding by the writes of one body must not
    /// judge these.
    pub(crate) fn globals_written_by_functions(
        &self,
        module_globals: &HashMap<u32, String>,
    ) -> &HashSet<u32> {
        // Passes that run before the globals exist ask with none. Their answer
        // must not stand for the later ones.
        static NONE: std::sync::LazyLock<HashSet<u32>> = std::sync::LazyLock::new(HashSet::new);
        if module_globals.is_empty() {
            return &NONE;
        }
        self.globals_written.get_or_init(|| {
            let mut ids: HashSet<u32> = module_globals.keys().copied().collect();
            if let Some(written) = &self.written_by_functions {
                ids.retain(|id| written.contains(id));
            }
            ids
        })
    }

    /// True when no use of binding `id` can reach its array's `.buffer`, so
    /// nothing can rebind its storage or detach it. Fail safe: false when the
    /// module was never scanned.
    pub(crate) fn buffer_binding_is_sealed(&self, id: u32) -> bool {
        self.buffer_exposure
            .as_ref()
            .is_some_and(|e| !e.exposed.contains(&id))
    }

    /// True when binding `id` is exposed only by statements of its own body,
    /// so its view stays trusted until the first statement that may expose it
    /// (`sealed_buffers::stmt_may_expose`).
    pub(crate) fn buffer_binding_is_late_exposed(&self, id: u32) -> bool {
        self.buffer_exposure
            .as_ref()
            .is_some_and(|e| e.exposed.contains(&id) && !e.remote.contains(&id))
    }

    /// The module bindings one statement of an async module body stores a
    /// fresh typed array in, and nothing else writes
    /// (`BufferExposure::stored_once`).
    pub(crate) fn buffer_bindings_stored_once(&self) -> impl Iterator<Item = u32> + '_ {
        self.buffer_exposure
            .iter()
            .flat_map(|e| e.stored_once.iter().copied())
    }

    /// True when nothing in the module can rewrite the method table of
    /// `class_name` or of any class it inherits from.
    pub(crate) fn prototype_is_stable(
        &self,
        classes: &HashMap<String, &Class>,
        class_name: &str,
    ) -> bool {
        if self.opaque_prototype_mutation {
            return false;
        }
        let mut current = Some(class_name.to_string());
        let mut seen = HashSet::new();
        let mut depth = 0usize;
        while let Some(name) = current {
            depth += 1;
            if depth > 64 || !seen.insert(name.clone()) {
                return false;
            }
            if self.prototype_touched_classes.contains(&name) {
                return false;
            }
            let Some(class) = classes.get(&name).copied() else {
                return false;
            };
            if class.extends_expr.is_some() || class.native_extends.is_some() {
                return false;
            }
            current = class.extends_name.clone();
        }
        true
    }

    /// Representation-selection Phase 3b: does the module contain any §5.2
    /// shape-barrier site (first-increment module-wide kill rule)?
    /// Install the whole-program array iteration verdict (see the field).
    pub(crate) fn install_array_record_protocol_dead(&mut self, dead: bool) {
        self.array_record_protocol_dead = dead;
    }

    pub(crate) fn array_record_protocol_dead(&self) -> bool {
        self.array_record_protocol_dead
    }

    pub(crate) fn has_shape_barrier_sites(&self) -> bool {
        self.shape_barrier_sites
    }

    /// Representation-selection Phase 4a.3: does the module contain an
    /// indexed write through any `.prototype` object?
    pub(crate) fn has_numarray_prototype_index_barriers(&self) -> bool {
        self.numarray_prototype_index_barriers
    }

    /// Representation-selection Phase 5a: does the module contain any
    /// `Object.freeze`/`seal`/`preventExtensions` site? Gates guard-free
    /// STORES through a proven `this` (see the field's doc comment).
    pub(crate) fn has_freeze_barrier_sites(&self) -> bool {
        self.freeze_barrier_sites
    }

    /// Does the module NAME a prototype object it cannot attribute to a
    /// declared class (`const p = Array.prototype`, `x.constructor.prototype`,
    /// …)? Such a reference can be aliased into a local and written through
    /// later, so `Ptr<NumArray>` promotion (whose guard-free reads cannot
    /// consult the runtime prototype-pollution byte) must stand down.
    pub(crate) fn has_opaque_prototype_mutation(&self) -> bool {
        self.opaque_prototype_mutation
    }

    /// Representation-selection Phase 3b, #7034 §4: the exact class a call to
    /// module function `func_id` provably returns, when that call is a rule-1
    /// provenance seed. `None` for every other function — including every
    /// function in a module that carries a §5.2 barrier.
    pub(crate) fn return_shape_class(&self, func_id: u32) -> Option<&str> {
        self.return_shape_functions
            .get(&func_id)
            .map(String::as_str)
    }

    /// The exact fresh class returned by one declared instance method body.
    /// This fact alone does not license a caller seed: the caller must also
    /// prove the receiver's exact class and stable method dispatch.
    pub(crate) fn return_shape_method_class(
        &self,
        owner_class: &str,
        method_name: &str,
        func_id: u32,
    ) -> Option<&str> {
        self.return_shape_methods
            .get(&(owner_class.to_string(), method_name.to_string(), func_id))
            .map(String::as_str)
    }

    /// The anonymous-record class returned by one statically-resolved native
    /// import, if the whole-program pre-pass proved that source body.
    pub(crate) fn imported_return_shape_class(&self, local_name: &str) -> Option<&str> {
        self.imported_return_shapes
            .get(local_name)
            .map(String::as_str)
    }

    /// Install the driver-resolved import whitelist after the module-local
    /// barrier and producer scan has finished. Keeping this out of
    /// [`collect_module_dispatch_facts`] preserves its module-only contract
    /// for unit tests and producer pre-passes.
    pub(crate) fn install_imported_return_shapes(&mut self, shapes: HashMap<String, String>) {
        self.imported_return_shapes = shapes;
    }

    /// Install the guarded argument-clone capabilities emitted by this
    /// module. Clone admission depends on typed-ABI family selection performed
    /// by codegen, while ordinary region facts are collected later during
    /// artifact emission.
    pub(crate) fn install_argument_shape_routes(
        &mut self,
        routes: impl IntoIterator<Item = ((String, String), Vec<(usize, String, bool)>)>,
    ) {
        self.argument_shape_routes.clear();
        for ((owner, method), args) in routes {
            for (index, class_name, preserves_containment) in args {
                self.argument_shape_routes.insert(
                    (owner.clone(), method.clone(), index),
                    ArgumentShapeRoute {
                        class_name,
                        preserves_containment,
                    },
                );
            }
        }
    }

    /// Expected exact argument class and post-call containment contract for one
    /// emitted `$pshape_args` route.
    pub(crate) fn argument_shape_route(
        &self,
        owner_class: &str,
        method_name: &str,
        param_index: usize,
    ) -> Option<(&str, bool)> {
        self.argument_shape_routes
            .get(&(
                owner_class.to_string(),
                method_name.to_string(),
                param_index,
            ))
            .map(|route| (route.class_name.as_str(), route.preserves_containment))
    }

    /// Expected argument class when every emitted clone for this method name
    /// and position agrees.  This is used only by the guarded-route
    /// containment query for a receiver such as `this`, whose concrete class
    /// is selected later by method lowering.  A missing or conflicting route
    /// stands down.
    pub(crate) fn unique_argument_shape_class(
        &self,
        method_name: &str,
        param_index: usize,
    ) -> Option<(&str, bool)> {
        let mut matches = self
            .argument_shape_routes
            .iter()
            .filter(|((_, method, index), _)| method == method_name && *index == param_index)
            .map(|(_, route)| (route.class_name.as_str(), route.preserves_containment));
        let first = matches.next()?;
        let mut all_preserve = first.1;
        for route in matches {
            if route.0 != first.0 {
                return None;
            }
            all_preserve &= route.1;
        }
        Some((first.0, all_preserve))
    }

    pub(crate) fn has_argument_shape_routes(&self) -> bool {
        !self.argument_shape_routes.is_empty()
    }

    /// Representation-selection Phase 3b, #7170 R1: the `FuncId` that
    /// `LocalGet(local_id)` in callee position provably names, or `None`.
    ///
    /// `None` is the safe direction everywhere it is read: the seed is simply
    /// not taken, exactly as before R1.
    pub(crate) fn closure_binding_func(&self, local_id: u32) -> Option<u32> {
        self.closure_bindings.get(&local_id).copied()
    }

    /// Object model step 3: the `const` bindings that hold exactly an
    /// instance of one class.
    pub(crate) fn new_bindings(&self) -> &HashMap<u32, String> {
        &self.new_bindings
    }

    /// Object model step 3: `const` bindings to `Object.create(P)` -> `P`.
    pub(crate) fn ocreate_bindings(&self) -> &HashMap<u32, u32> {
        &self.ocreate_bindings
    }
}

/// Exact `Class.prototype` expression nodes whose value is held by one
/// immutable local and used only for the read-only reflection pattern emitted
/// by libraries' `bind()` helpers:
///
/// ```text
/// const proto = C.prototype;
/// Object.getOwnPropertyNames(proto);
/// typeof proto[key];
/// proto[key].bind(receiver);
/// ```
///
/// Merely seeing the first line is not enough: every reference to the local is
/// counted with HIR's exhaustive local-reference walker, and every one must be
/// the exact `LocalGet` consumed by one of the three read-only forms above.
/// The class must also have a plain method-only prototype; otherwise the
/// indexed reads could invoke an accessor with arbitrary side effects. Any
/// write, return, call argument, alias, specialized local-id operation, or
/// unrecognised use keeps the historical conservative prototype kill.
fn read_only_prototype_reads(hir: &Module) -> HashSet<usize> {
    let plain_prototype_classes: HashSet<&str> = hir
        .classes
        .iter()
        .filter(|class| {
            class.getters.is_empty() && class.setters.is_empty() && !class.has_evaluated_members()
        })
        .map(|class| class.name.as_str())
        .collect();
    let mut reads = HashSet::new();

    let mut inspect_scope = |stmts: &[Stmt]| {
        for stmt in stmts {
            let Stmt::Let {
                id,
                mutable: false,
                init: Some(init),
                ..
            } = stmt
            else {
                continue;
            };
            let Expr::PropertyGet {
                object, property, ..
            } = init
            else {
                continue;
            };
            let Expr::ClassRef(class_name) = object.as_ref() else {
                continue;
            };
            if !is_prototype_key(property) || !plain_prototype_classes.contains(class_name.as_str())
            {
                continue;
            }

            let mut allowed_local_gets = HashSet::new();
            let mut saw_names = false;
            let mut saw_typeof_index = false;
            let mut saw_bound_index = false;
            for_each_expr_in_stmts(stmts, &mut |expr| match expr {
                Expr::ObjectGetOwnPropertyNames(value) if matches!(value.as_ref(), Expr::LocalGet(local) if local == id) =>
                {
                    allowed_local_gets.insert(value.as_ref() as *const Expr as usize);
                    saw_names = true;
                }
                Expr::TypeOf(value) => {
                    if let Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. } =
                        value.as_ref()
                    {
                        if matches!(object.as_ref(), Expr::LocalGet(local) if local == id) {
                            allowed_local_gets.insert(object.as_ref() as *const Expr as usize);
                            saw_typeof_index = true;
                        }
                    }
                }
                Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => {
                    if let Expr::PropertyGet {
                        object, property, ..
                    } = callee.as_ref()
                    {
                        if property == "bind" {
                            if let Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. } =
                                object.as_ref()
                            {
                                if matches!(object.as_ref(), Expr::LocalGet(local) if local == id) {
                                    allowed_local_gets
                                        .insert(object.as_ref() as *const Expr as usize);
                                    saw_bound_index = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            });

            let mut refs = Vec::new();
            let mut visited = HashSet::new();
            for stmt in stmts {
                perry_hir::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut visited);
            }
            let reference_count = refs.iter().filter(|local| *local == id).count();
            if saw_names
                && saw_typeof_index
                && saw_bound_index
                && reference_count == allowed_local_gets.len()
            {
                reads.insert(init as *const Expr as usize);
            }
        }
    };

    inspect_scope(&hir.init);
    for function in &hir.functions {
        inspect_scope(&function.body);
    }
    for class in &hir.classes {
        if let Some(ctor) = &class.constructor {
            inspect_scope(&ctor.body);
        }
        for method in class
            .methods
            .iter()
            .chain(class.static_methods.iter())
            .chain(class.getters.iter().map(|(_, f)| f))
            .chain(class.setters.iter().map(|(_, f)| f))
            .chain(class.computed_members.iter().map(|m| &m.function))
        {
            inspect_scope(&method.body);
        }
    }
    reads
}

/// Scan a whole module — top-level init, every function, and every class body
/// (constructor, field initializers, methods, accessors, computed members) —
/// for expressions that can rewrite a class's prototype.
pub fn collect_module_dispatch_facts(hir: &Module) -> ModuleDispatchFacts {
    collect_module_dispatch_facts_with(hir, &Default::default())
}

/// [`collect_module_dispatch_facts`] with the module's proven method sites
/// (`ElisionFacts::native_member_calls`): a proven Buffer read keeps its
/// buffer sealed (`sealed_buffers::buffer_exposure`).
pub fn collect_module_dispatch_facts_with(
    hir: &Module,
    sites: &crate::codegen::ElisionFacts,
) -> ModuleDispatchFacts {
    let mut facts = ModuleDispatchFacts {
        prototype_touched_classes: HashSet::new(),
        opaque_prototype_mutation: false,
        shape_barrier_sites: false,
        numarray_prototype_index_barriers: false,
        freeze_barrier_sites: false,
        return_shape_functions: HashMap::new(),
        return_shape_methods: HashMap::new(),
        imported_return_shapes: HashMap::new(),
        argument_shape_routes: HashMap::new(),
        // #7170 R1. Purely structural — no barrier flag feeds it, and it is
        // read only through `closure_binding_func`, whose every consumer treats
        // `None` as "take no seed". Computed here rather than lazily so the one
        // module-wide walk it needs happens once.
        closure_bindings: super::spec_abi_sites::single_binding_closure_locals(hir),
        new_bindings: HashMap::new(),
        ocreate_bindings: HashMap::new(),
        buffer_exposure: Some(super::sealed_buffers::buffer_exposure_with_keys(
            hir,
            &sites.native_member_calls,
            &sites.quiet_ta_store_keys,
        )),
        quiet_ta_store_keys: sites.quiet_ta_store_keys.clone(),
        numeric_ta_store_keys: sites.numeric_ta_store_keys.clone(),
        ta_site_kinds: sites
            .ta_elements
            .iter()
            .filter(|(offset, _)| **offset != 0)
            .map(|(offset, fact)| (*offset, fact & 0x7f))
            .collect(),
        array_record_protocol_dead: false,
        written_by_functions: Some(super::spec_abi_sites::locals_written_by_functions(hir)),
        globals_written: Default::default(),
    };

    // #7139: resolve the CommonJS wrap's `exports` / `require` scaffolding
    // bindings first — the barrier classifier below consults them to skip the
    // two `defineProperty` sites every `cjs_wrap`-compiled module contains.
    let cjs = super::cjs_scaffolding::collect(hir);
    let read_only_prototype_reads = read_only_prototype_reads(hir);
    (facts.new_bindings, facts.ocreate_bindings) =
        super::spec_abi_sites::single_binding_families(hir);

    note_stmts(&hir.init, &mut facts, &cjs, &read_only_prototype_reads);
    for function in &hir.functions {
        note_stmts(&function.body, &mut facts, &cjs, &read_only_prototype_reads);
    }
    for class in &hir.classes {
        if let Some(ctor) = &class.constructor {
            note_stmts(&ctor.body, &mut facts, &cjs, &read_only_prototype_reads);
        }
        for method in class
            .methods
            .iter()
            .chain(class.static_methods.iter())
            .chain(class.getters.iter().map(|(_, f)| f))
            .chain(class.setters.iter().map(|(_, f)| f))
            .chain(class.computed_members.iter().map(|m| &m.function))
        {
            note_stmts(&method.body, &mut facts, &cjs, &read_only_prototype_reads);
        }
        for field in class.fields.iter().chain(class.static_fields.iter()) {
            if let Some(init) = &field.init {
                note_expr_tree(init, &mut facts, &cjs, &read_only_prototype_reads);
            }
            if let Some(key) = &field.key_expr {
                note_expr_tree(key, &mut facts, &cjs, &read_only_prototype_reads);
            }
        }
        for member in &class.computed_members {
            note_expr_tree(
                &member.key_expr,
                &mut facts,
                &cjs,
                &read_only_prototype_reads,
            );
        }
    }

    // A named-accessor local needs a private class binding as well as a
    // contained instance: handing the constructor to another module could
    // expose its prototype without naming `.prototype` in this module.
    // Reuse the existing dispatch-stability fact; no new proof table.
    if hir
        .classes
        .iter()
        .any(|c| !c.getters.is_empty() || !c.setters.is_empty())
    {
        // Member/parameter decorator arguments are not expression children in
        // the binding walk. They may hand ANY class to opaque user code, even
        // when the decorated member belongs to a different class.
        let decorated_function = |f: &perry_hir::Function| {
            !f.decorators.is_empty() || f.params.iter().any(|p| !p.decorators.is_empty())
        };
        let decorator_exposure = hir.functions.iter().any(&decorated_function)
            || hir.classes.iter().any(|c| {
                !c.decorators.is_empty()
                    || c.fields
                        .iter()
                        .chain(&c.static_fields)
                        .any(|f| !f.decorators.is_empty())
                    || c.constructor.as_ref().is_some_and(&decorated_function)
                    || c.methods
                        .iter()
                        .chain(&c.static_methods)
                        .chain(c.getters.iter().chain(&c.setters).map(|(_, f)| f))
                        .chain(c.computed_members.iter().map(|m| &m.function))
                        .any(&decorated_function)
            });
        let mut births: HashMap<String, usize> = HashMap::new();
        let mut note_binding =
            |expr: &Expr| match expr {
                Expr::ClassRef(name) => {
                    if hir.classes.iter().any(|c| {
                        c.name == *name && (!c.getters.is_empty() || !c.setters.is_empty())
                    }) {
                        facts.prototype_touched_classes.insert(name.clone());
                    }
                }
                Expr::New { class_name, .. } => {
                    *births.entry(class_name.clone()).or_default() += 1;
                }
                _ => {}
            };
        perry_hir::tdz_check::for_each_module_expr(hir, &mut note_binding);
        for global in &hir.globals {
            if let Some(init) = &global.init {
                for_each_expr(init, &mut note_binding);
            }
        }
        // A derived construction is also an instance of each modeled
        // ancestor. Expand the existing birth counts once, then consume the
        // same single-provenance stability rule for accessor containment.
        let class_by_name: HashMap<_, _> =
            hir.classes.iter().map(|c| (c.name.as_str(), c)).collect();
        let direct_births = std::mem::take(&mut births);
        for (name, count) in direct_births {
            let mut current = Some(name.as_str());
            let mut seen = HashSet::new();
            while let Some(name) = current {
                if !seen.insert(name) || seen.len() > 64 {
                    break;
                }
                *births.entry(name.to_string()).or_default() += count;
                current = class_by_name
                    .get(name)
                    .and_then(|c| c.extends_name.as_deref());
            }
        }
        // One contained birth covers every instance. Another birth can expose
        // this class's prototype through an alias outside that proof.
        for class in &hir.classes {
            if (!class.getters.is_empty() || !class.setters.is_empty())
                && (decorator_exposure || births.get(&class.name) != Some(&1))
            {
                facts.prototype_touched_classes.insert(class.name.clone());
            }
        }
    }

    // Representation-selection Phase 3b, #7034 §4. Computed LAST, and read
    // through the partially-built `facts` — the barrier flags above must
    // already be final, because a §5.2 barrier anywhere in the module denies
    // every return-shape fact. `facts.return_shape_functions` is still empty
    // while this runs, so the per-function proof (which re-enters
    // `collect_shape_proven_ptr_locals`) can never seed itself recursively.
    let return_shape_functions =
        super::ptr_shape_returns::collect_return_shape_functions(&facts, hir);
    let return_shape_methods = super::ptr_shape_returns::collect_return_shape_methods(&facts, hir);
    facts.return_shape_functions = return_shape_functions;
    facts.return_shape_methods = return_shape_methods;

    facts
}

fn note_stmts(
    stmts: &[Stmt],
    facts: &mut ModuleDispatchFacts,
    cjs: &CjsScaffolding,
    read_only_prototype_reads: &HashSet<usize>,
) {
    for_each_expr_in_stmts(stmts, &mut |expr| {
        note_expr(expr, facts, cjs, read_only_prototype_reads)
    });
}

fn note_expr_tree(
    expr: &Expr,
    facts: &mut ModuleDispatchFacts,
    cjs: &CjsScaffolding,
    read_only_prototype_reads: &HashSet<usize>,
) {
    for_each_expr(expr, &mut |node| {
        note_expr(node, facts, cjs, read_only_prototype_reads)
    });
}

/// Classify one already-visited expression node.
fn note_expr(
    expr: &Expr,
    facts: &mut ModuleDispatchFacts,
    cjs: &CjsScaffolding,
    read_only_prototype_reads: &HashSet<usize>,
) {
    note_prototype_effect(expr, facts, read_only_prototype_reads);
    // #7139: the CommonJS wrap's own `defineProperty(require, 'name', …)`
    // preamble and the transpiled-CJS `defineProperty(exports, "__esModule",
    // …)` marker target module scaffolding that can never be a `Ptr<Shape>`
    // local, so they do not arm the rule-5 module-wide kill. Every other
    // barrier family and every other target still does. See
    // `collectors/cjs_scaffolding.rs` for the predicate and its soundness
    // argument.
    if super::ptr_shape::expr_is_shape_barrier(expr) && !cjs.exempts_shape_barrier(expr) {
        facts.shape_barrier_sites = true;
    }
    if super::ptr_numarray::expr_is_numarray_prototype_index_barrier(expr) {
        facts.numarray_prototype_index_barriers = true;
    }
    if super::proven_this::expr_is_freeze_barrier(expr) {
        facts.freeze_barrier_sites = true;
    }
}

/// Record what a single expression node does to some class's prototype.
///
/// Only the node itself is classified — [`for_each_expr`] supplies every node
/// in the tree, including closure bodies.
fn note_prototype_effect(
    expr: &Expr,
    facts: &mut ModuleDispatchFacts,
    read_only_prototype_reads: &HashSet<usize>,
) {
    match expr {
        // `<Class>.prototype.<m> = fn` (and its aliased `let p = C.prototype`
        // shape) — issue #838's recogniser resolves the class by name.
        Expr::RegisterPrototypeMethod { class_name, .. }
        | Expr::RegisterClassParentDynamic { class_name, .. } => {
            facts.prototype_touched_classes.insert(class_name.clone());
        }
        // Function-classic prototypes are keyed by a synthetic class id derived
        // from the closure value, and `new <func>()` lowers to `NewDynamic`, so
        // these cannot rewrite a declared class's table.
        Expr::RegisterFunctionPrototypeMethod { .. } => {}
        // #9365: this node also performs ordinary stores on arbitrary receivers.
        Expr::SetFunctionPrototype { func, .. } => note_prototype_holder(func, facts),
        // Any expression that so much as NAMES a prototype object: the value
        // can be aliased into a local and written through later.
        Expr::PropertyGet {
            object, property, ..
        } if is_prototype_key(property)
            && !read_only_prototype_reads.contains(&(expr as *const Expr as usize)) =>
        {
            note_prototype_holder(object, facts);
        }
        Expr::PropertySet {
            object, property, ..
        }
        | Expr::PropertyUpdate {
            object, property, ..
        } if is_prototype_key(property) => {
            note_prototype_holder(object, facts);
        }
        Expr::IndexGet { object, index, .. }
        | Expr::RegionOut { object, index, .. }
        | Expr::IndexSet { object, index, .. } => {
            if matches!(index.as_ref(), Expr::String(key) if is_prototype_key(key)) {
                note_prototype_holder(object, facts);
            }
        }
        Expr::PutValueSet { target, key, .. } => {
            if matches!(key.as_ref(), Expr::String(k) if is_prototype_key(k)) {
                note_prototype_holder(target, facts);
            }
        }
        _ => {}
    }
}

/// Attribute a prototype-holding expression to the class that owns it.
fn note_prototype_holder(object: &Expr, facts: &mut ModuleDispatchFacts) {
    match object {
        Expr::ClassRef(name) => {
            facts.prototype_touched_classes.insert(name.clone());
        }
        // `function F() {}; F.prototype.m = …` — not a declared class (see the
        // `RegisterFunctionPrototypeMethod` arm above).
        Expr::FuncRef(_) => {}
        // Anything else (`k.prototype`, `x.constructor.prototype`, a local
        // holding a class value, …) cannot be pinned to a class name.
        _ => facts.opaque_prototype_mutation = true,
    }
}

fn is_prototype_key(key: &str) -> bool {
    key == "prototype" || key == "__proto__"
}

/// Property names written directly on each scalar-replacement candidate.
///
/// Writes through an alias, a computed key, or a call already escape the
/// candidate in `check_escapes_in_expr`; this only has to catch the writes that
/// the escape check deliberately treats as plain field stores.
fn collect_candidate_property_writes(
    stmts: &[Stmt],
    candidates: &HashMap<u32, String>,
) -> HashMap<u32, HashSet<String>> {
    let mut writes: HashMap<u32, HashSet<String>> = HashMap::new();
    let mut record = |object: &Expr, property: &str| {
        if let Expr::LocalGet(id) = object {
            if candidates.contains_key(id) {
                writes.entry(*id).or_default().insert(property.to_string());
            }
        }
    };
    for_each_expr_in_stmts(stmts, &mut |expr| match expr {
        Expr::PropertySet {
            object, property, ..
        }
        | Expr::PropertyUpdate {
            object, property, ..
        } => record(object, property),
        Expr::PutValueSet { target, key, .. } => {
            if let Expr::String(property) = key.as_ref() {
                record(target, property);
            }
        }
        Expr::IndexSet {
            object,
            index,
            value: _,
            ..
        } => {
            if let Expr::String(property) = index.as_ref() {
                record(object, property);
            }
        }
        _ => {}
    });
    writes
}

/// Escape every candidate whose summarized method call could dispatch to
/// something other than the class method the summary would inline.
///
/// This is the guard #5466 was missing (#5872). It runs after the main escape
/// walk and can only *add* to `escaped`, so a receiver it rejects falls back to
/// the ordinary heap-allocate + dispatch path — which observes the own-property
/// shadow / mutated prototype exactly like Node does.
pub fn mark_unstable_scalar_method_receivers(
    stmts: &[Stmt],
    candidates: &HashMap<u32, String>,
    classes: &HashMap<String, &Class>,
    module: &ModuleDispatchFacts,
    escaped: &mut HashSet<u32>,
) {
    if candidates.is_empty() {
        return;
    }
    let writes = collect_candidate_property_writes(stmts, candidates);

    for_each_expr_in_stmts(stmts, &mut |expr| {
        let (Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }) = expr else {
            return;
        };
        let Expr::PropertyGet {
            object, property, ..
        } = callee.as_ref()
        else {
            return;
        };
        let Expr::LocalGet(id) = object.as_ref() else {
            return;
        };
        let Some(class_name) = candidates.get(id) else {
            return;
        };
        if escaped.contains(id) {
            return;
        }
        // Only summarized calls keep the receiver scalar-replaced; every other
        // method call already escapes it in `check_escapes_in_expr`.
        if super::simple_scalar_method_summary(classes, class_name, property, args.len()).is_none()
        {
            return;
        }
        let own_write_shadows_method = writes
            .get(id)
            .is_some_and(|written| written.contains(property));
        if own_write_shadows_method || !module.prototype_is_stable(classes, class_name) {
            escaped.insert(*id);
        }
    });
}

// ── Generic HIR walking ────────────────────────────────────────────────────
//
// `walk_expr_children` only yields an expression's *direct* children and does
// not descend into closure bodies (they are `Vec<Stmt>`), so both are wired up
// here.

pub(super) fn for_each_expr(expr: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(expr);
    perry_hir::walker::walk_expr_children(expr, &mut |child| for_each_expr(child, f));
    if let Expr::Closure { body, .. } = expr {
        for_each_expr_in_stmts(body, f);
    }
}

pub(crate) fn for_each_expr_in_stmts(stmts: &[Stmt], f: &mut dyn FnMut(&Expr)) {
    for stmt in stmts {
        for_each_expr_in_stmt(stmt, f);
    }
}

fn for_each_expr_in_stmt(stmt: &Stmt, f: &mut dyn FnMut(&Expr)) {
    match stmt {
        Stmt::Expr(expr) | Stmt::Throw(expr) => for_each_expr(expr, f),
        Stmt::Return(Some(expr), _) => for_each_expr(expr, f),
        Stmt::Let {
            init: Some(expr), ..
        } => for_each_expr(expr, f),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            for_each_expr(condition, f);
            for_each_expr_in_stmts(then_branch, f);
            if let Some(branch) = else_branch {
                for_each_expr_in_stmts(branch, f);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
            for_each_expr(condition, f);
            for_each_expr_in_stmts(body, f);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(init) = init {
                for_each_expr_in_stmt(init, f);
            }
            if let Some(condition) = condition {
                for_each_expr(condition, f);
            }
            if let Some(update) = update {
                for_each_expr(update, f);
            }
            for_each_expr_in_stmts(body, f);
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for_each_expr_in_stmts(body, f);
            if let Some(catch) = catch {
                for_each_expr_in_stmts(&catch.body, f);
            }
            if let Some(finally) = finally {
                for_each_expr_in_stmts(finally, f);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            for_each_expr(discriminant, f);
            for case in cases {
                if let Some(test) = &case.test {
                    for_each_expr(test, f);
                }
                for_each_expr_in_stmts(&case.body, f);
            }
        }
        Stmt::Labeled { body, .. } => for_each_expr_in_stmt(body, f),
        Stmt::Return(None, _)
        | Stmt::Let { init: None, .. }
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::types::Type;
    use perry_hir::{ClassField, Function};

    const RECEIVER: u32 = 1;

    /// `class C { value = 14; getValue(): number { return this.value; } }` —
    /// the exact shape `simple_scalar_method_summary` accepts.
    fn summarizable_class(name: &str) -> Class {
        Class {
            id: 1,
            name: name.to_string(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: vec![ClassField {
                byte_offset: 0,
                origin: perry_hir::ClassFieldOrigin::Definition,
                name: "value".to_string(),
                key_expr: None,
                ty: Type::Number,
                init: Some(Expr::Number(14.0)),
                is_private: false,
                is_readonly: false,
                decorators: Vec::new(),
            }],
            constructor: None,
            methods: vec![Function {
                byte_offset: 0,
                id: 2,
                name: "getValue".to_string(),
                type_params: Vec::new(),
                params: Vec::new(),
                return_type: Type::Number,
                body: vec![Stmt::Return(
                    Some(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::This),
                        property: "value".to_string(),
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            }],
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            computed_members: Vec::new(),
            decorators: Vec::new(),
            is_exported: false,
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
            aliases: Vec::new(),
        }
    }

    fn new_receiver_stmt(class_name: &str) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: RECEIVER,
            name: "obj".to_string(),
            ty: Type::Named(class_name.to_string()),
            mutable: false,
            init: Some(Expr::New {
                byte_end: 0,
                class_name: class_name.to_string(),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
            }),
        }
    }

    fn call_method_stmt(method: &str) -> Stmt {
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(RECEIVER)),
                    property: method.to_string(),
                }),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )
    }

    /// `(obj as any).<key> = () => 99` — lowers to `PutValueSet` (#4126).
    fn own_write_stmt(key: &str) -> Stmt {
        Stmt::Expr(Expr::PutValueSet {
            target: Box::new(Expr::LocalGet(RECEIVER)),
            key: Box::new(Expr::String(key.to_string())),
            value: Box::new(Expr::Number(99.0)),
            receiver: Box::new(Expr::LocalGet(RECEIVER)),
            strict: false,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })
    }

    fn escaped_receivers(
        stmts: &[Stmt],
        class: &Class,
        facts: &ModuleDispatchFacts,
    ) -> HashSet<u32> {
        let classes = HashMap::from([(class.name.clone(), class)]);
        let candidates = HashMap::from([(RECEIVER, class.name.clone())]);
        let mut escaped = HashSet::new();
        mark_unstable_scalar_method_receivers(stmts, &candidates, &classes, facts, &mut escaped);
        escaped
    }

    fn stable_facts() -> ModuleDispatchFacts {
        ModuleDispatchFacts {
            prototype_touched_classes: HashSet::new(),
            opaque_prototype_mutation: false,
            shape_barrier_sites: false,
            numarray_prototype_index_barriers: false,
            freeze_barrier_sites: false,
            return_shape_functions: HashMap::new(),
            return_shape_methods: HashMap::new(),
            imported_return_shapes: HashMap::new(),
            argument_shape_routes: HashMap::new(),
            closure_bindings: HashMap::new(),
            new_bindings: HashMap::new(),
            ocreate_bindings: HashMap::new(),
            buffer_exposure: None,
            quiet_ta_store_keys: Default::default(),
            numeric_ta_store_keys: Default::default(),
            ta_site_kinds: Default::default(),
            array_record_protocol_dead: false,
            written_by_functions: Some(HashSet::new()),
            globals_written: Default::default(),
        }
    }

    #[test]
    fn an_early_question_without_globals_does_not_answer_the_later_ones() {
        let facts = ModuleDispatchFacts {
            written_by_functions: Some(HashSet::from([3, 9])),
            ..stable_facts()
        };
        assert!(
            facts
                .globals_written_by_functions(&HashMap::new())
                .is_empty()
        );
        let globals = HashMap::from([(3, "a".to_string()), (4, "b".to_string())]);
        assert_eq!(
            facts.globals_written_by_functions(&globals),
            &HashSet::from([3])
        );
    }

    #[test]
    fn summarized_receiver_stays_scalar_replaced_when_lookup_is_stable() {
        let class = summarizable_class("C");
        let stmts = vec![new_receiver_stmt("C"), call_method_stmt("getValue")];
        assert!(escaped_receivers(&stmts, &class, &stable_facts()).is_empty());
    }

    /// #5872: `const obj = new C(); (obj as any).getValue = () => 99;
    /// return obj.getValue();` must NOT fold to the field value.
    #[test]
    fn own_property_write_shadowing_the_method_escapes_the_receiver() {
        let class = summarizable_class("C");
        let stmts = vec![
            new_receiver_stmt("C"),
            own_write_stmt("getValue"),
            call_method_stmt("getValue"),
        ];
        assert!(escaped_receivers(&stmts, &class, &stable_facts()).contains(&RECEIVER));
    }

    /// A write to a *different* own property is a plain field store and must
    /// keep the receiver scalar-replaced.
    #[test]
    fn own_property_write_to_another_name_keeps_scalar_replacement() {
        let class = summarizable_class("C");
        let stmts = vec![
            new_receiver_stmt("C"),
            own_write_stmt("value"),
            call_method_stmt("getValue"),
        ];
        assert!(escaped_receivers(&stmts, &class, &stable_facts()).is_empty());
    }

    /// The shadowing write can be nested anywhere in the body (#5872's
    /// `loopMutationReceiverMethod`).
    #[test]
    fn own_property_write_inside_a_loop_escapes_the_receiver() {
        let class = summarizable_class("C");
        let stmts = vec![
            new_receiver_stmt("C"),
            Stmt::While {
                condition: Expr::Bool(true),
                body: vec![own_write_stmt("getValue")],
            },
            call_method_stmt("getValue"),
        ];
        assert!(escaped_receivers(&stmts, &class, &stable_facts()).contains(&RECEIVER));
    }

    /// `C.prototype.getValue = fn` in an unrelated function — invisible to a
    /// per-function walk, which is why the fact set is module-scoped.
    #[test]
    fn prototype_mutation_anywhere_in_the_module_escapes_the_receiver() {
        let class = summarizable_class("C");
        let mut module = Module::new("m.ts");
        module.functions.push(Function {
            byte_offset: 0,
            id: 9,
            name: "mutate".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Void,
            body: vec![Stmt::Expr(Expr::RegisterPrototypeMethod {
                class_name: "C".to_string(),
                method_name: "getValue".to_string(),
                value: Box::new(Expr::Number(114.0)),
            })],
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
        module.classes.push(class.clone());

        let facts = collect_module_dispatch_facts(&module);
        let classes = HashMap::from([(class.name.clone(), &class)]);
        assert!(!facts.prototype_is_stable(&classes, "C"));

        let stmts = vec![new_receiver_stmt("C"), call_method_stmt("getValue")];
        assert!(escaped_receivers(&stmts, &class, &facts).contains(&RECEIVER));
    }

    /// Merely NAMING a prototype is enough — `Object.defineProperty(C.prototype,
    /// …)` and `let p = C.prototype; p.m = fn` both go through a `PropertyGet`.
    #[test]
    fn naming_a_class_prototype_marks_it_unstable() {
        let class = summarizable_class("C");
        let mut module = Module::new("m.ts");
        module.init.push(Stmt::Expr(Expr::ObjectDefineProperty(
            Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::ClassRef("C".to_string())),
                property: "prototype".to_string(),
            }),
            Box::new(Expr::String("getValue".to_string())),
            Box::new(Expr::Undefined),
        )));
        module.classes.push(class.clone());

        let facts = collect_module_dispatch_facts(&module);
        let classes = HashMap::from([(class.name.clone(), &class)]);
        assert!(!facts.prototype_is_stable(&classes, "C"));
    }

    fn read_only_bind_introspection_stmts() -> Vec<Stmt> {
        const PROTO: u32 = 41;
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: PROTO,
                name: "proto".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 77,
                    object: Box::new(Expr::ClassRef("C".to_string())),
                    property: "prototype".to_string(),
                }),
            },
            Stmt::Expr(Expr::ObjectGetOwnPropertyNames(Box::new(Expr::LocalGet(
                PROTO,
            )))),
            Stmt::Expr(Expr::TypeOf(Box::new(Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: Box::new(Expr::LocalGet(PROTO)),
                index: Box::new(Expr::String("getValue".to_string())),
            }))),
            Stmt::Expr(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 78,
                    object: Box::new(Expr::IndexGet {
                        element_offset: 0,
                        byte_offset: 0,
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(PROTO)),
                        index: Box::new(Expr::String("getValue".to_string())),
                    }),
                    property: "bind".to_string(),
                }),
                args: vec![Expr::Undefined],
                type_args: Vec::new(),
                byte_offset: 78,
                callee_text: None,
            }),
        ]
    }

    #[test]
    fn contained_bind_introspection_does_not_mark_the_prototype_unstable() {
        let class = summarizable_class("C");
        let mut module = Module::new("m.ts");
        module.init = read_only_bind_introspection_stmts();
        module.classes.push(class.clone());

        let facts = collect_module_dispatch_facts(&module);
        let classes = HashMap::from([(class.name.clone(), &class)]);
        assert!(facts.prototype_is_stable(&classes, "C"));
    }

    #[test]
    fn a_write_through_the_introspection_alias_keeps_the_prototype_unstable() {
        const PROTO: u32 = 41;
        let class = summarizable_class("C");
        let mut module = Module::new("m.ts");
        module.init = read_only_bind_introspection_stmts();
        module.init.push(Stmt::Expr(Expr::PropertySet {
            object: Box::new(Expr::LocalGet(PROTO)),
            property: "getValue".to_string(),
            value: Box::new(Expr::Number(9.0)),
            byte_offset: 0,
            byte_end: 0,
        }));
        module.classes.push(class.clone());

        let facts = collect_module_dispatch_facts(&module);
        let classes = HashMap::from([(class.name.clone(), &class)]);
        assert!(!facts.prototype_is_stable(&classes, "C"));
    }

    /// A prototype named through something other than a class ref can't be
    /// attributed, so nothing in the module may be summarized.
    #[test]
    fn unattributable_prototype_access_marks_the_module_opaque() {
        let class = summarizable_class("C");
        let mut module = Module::new("m.ts");
        module.init.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 7,
            name: "p".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::LocalGet(6)),
                property: "prototype".to_string(),
            }),
        });
        module.classes.push(class.clone());

        let facts = collect_module_dispatch_facts(&module);
        let classes = HashMap::from([(class.name.clone(), &class)]);
        assert!(!facts.prototype_is_stable(&classes, "C"));
    }

    /// An untouched class in a module that mutates a *different* prototype
    /// keeps its fast path.
    #[test]
    fn unrelated_prototype_mutation_leaves_other_classes_stable() {
        let class = summarizable_class("C");
        let mut module = Module::new("m.ts");
        module.init.push(Stmt::Expr(Expr::RegisterPrototypeMethod {
            class_name: "Other".to_string(),
            method_name: "getValue".to_string(),
            value: Box::new(Expr::Number(1.0)),
        }));
        module.classes.push(class.clone());

        let facts = collect_module_dispatch_facts(&module);
        let classes = HashMap::from([(class.name.clone(), &class)]);
        assert!(facts.prototype_is_stable(&classes, "C"));
    }

    #[test]
    fn default_facts_are_conservative() {
        let class = summarizable_class("C");
        let classes = HashMap::from([(class.name.clone(), &class)]);
        assert!(!ModuleDispatchFacts::default().prototype_is_stable(&classes, "C"));
    }
}
