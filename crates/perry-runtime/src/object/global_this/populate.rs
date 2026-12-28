use super::*;

/// Apply the builtin's declared identity and its members' declared permanent
/// images to the finished holder. No public name participates in either fact.
fn finish_builtin_prototype(
    declaration: &BuiltinConstructorDeclaration,
    proto_obj: *mut ObjectHeader,
) {
    // These ordinary native receivers carry CLASS identities, just
    // like declared-class instances. Publish the intrinsic holder in
    // the identity's GC-traced word when it becomes available.
    if let Some(class) = declaration.prototype_class {
        crate::object::shapes::write_identity_word(
            crate::object::shapes::PROTO_ID_CLASS | u64::from(class),
            crate::value::js_nanbox_pointer(proto_obj as i64).to_bits(),
        );
    }
    // Every builtin prototype, after the fit (its live-bound
    // transition keeps no ConstFn lane): the shape names the body of
    // each member whose function info declares a permanent image
    // (`FN_PERMANENT_IMAGE`), as an ordinary key-add of that function
    // object would. The declaration on the member decides, never the
    // prototype's name; a store or delete of the member revokes its
    // lane (a new ShapeId).
    // A prototype born on its declared layout keeps that layout id: its
    // members are its layout's slots, never lanes of a new id.
    // SAFETY: the live, just-populated prototype.
    unsafe {
        let learn = |obj: *mut ObjectHeader| {
            if !crate::object::runtime_layouts::on_declared_prototype_layout(obj) {
                learn_prototype_lanes(obj);
            }
        };
        if crate::value::addr_class::try_read_gc_header(proto_obj as usize)
            .is_some_and(|h| crate::gc_type_is_object!(h.obj_type))
        {
            learn(proto_obj);
        } else {
            learn_prototype_lanes(proto_obj);
        }
        // Some native prototypes own symbol slots through an ordinary
        // descriptor holder. Its members carry the same declarations.
        match crate::object::shaped_symbols::owner(proto_obj as usize) {
            Some(crate::object::descriptor_state::KeyTarget::Object(holder))
                if holder != proto_obj =>
            {
                learn(holder)
            }
            Some(crate::object::descriptor_state::KeyTarget::Function(p)) => {
                crate::closure::props::fn_learn_constfn(p)
            }
            _ => {}
        }
    }
}

/// Every member of a native prototype's key holder `obj` that declares a
/// permanent image gets its ConstFn lane: the prototype, its symbol holder
/// and a prototype function's own store all learn through this one body.
#[inline(never)]
pub(crate) unsafe fn learn_prototype_lanes(obj: *mut ObjectHeader) {
    crate::object::shapes::learn_object_constfn_lanes(obj, |_, _| true);
}

#[path = "layout_births.rs"]
mod layout_births;

#[cfg(test)]
#[path = "declaration_tests.rs"]
mod declaration_tests;

#[cfg(test)]
#[path = "decl_call_tests.rs"]
mod decl_call_tests;
#[cfg(test)]
#[path = "declaration_keys_tests.rs"]
mod declaration_keys_tests;
#[cfg(test)]
#[path = "lazy_family_tests.rs"]
mod lazy_family_tests;
#[cfg(all(test, feature = "native-host-objects"))]
#[path = "lazy_host_birth_tests.rs"]
mod lazy_host_birth_tests;
#[cfg(test)]
#[path = "two_phase_tests.rs"]
mod two_phase_tests;
#[cfg(test)]
#[path = "unborn_call_tests.rs"]
mod unborn_call_tests;

#[cfg(test)]
#[path = "global_slot_tests.rs"]
mod global_slot_tests;

/// Populate the freshly-allocated globalThis singleton with built-in
/// constructor / namespace properties. Called exactly once from the CAS
/// winner in `js_get_global_this`. Constructors get a ClosureHeader-
/// backed value so `typeof globalThis.Array === "function"`; namespaces
/// (`Math`, `JSON`, `Reflect`) get a plain ObjectHeader (`typeof ===
/// "object"`). Both shapes carry a `prototype` dynamic property pointing
/// at an empty object so `<Builtin>.prototype` reads return a real
/// pointer instead of undefined, which is what unblocks lodash's
/// `var arrayProto = Array.prototype` chained read inside
/// `runInContext`.
///
/// The population has two phases (`perry_abi::realm_phase`): phase A, the
/// core, then phase B, the rest. This runs both in ONE pass, every row in its
/// declared place: the complete realm, for the thread's realm when the
/// program is not compiled for a two-phase realm, and for a global that is
/// not the thread's own (a `vm` context, an eval realm, the Rust tests).
// Out of line and listed in the default hot-text order
// (`hot_text_order.txt`), so that its builtin-definition scope is inlined
// here and nowhere else, whichever callers the realm has.
#[inline(never)]
pub(crate) fn populate_global_this_builtins(singleton_at_entry: *mut ObjectHeader) {
    // Every install below is a builtin definition, which arms the own-override
    // guard only on a Map, Set or Date owner (#10697).
    populate_trapped(|| populate_global_this_builtins_inner(singleton_at_entry))
}

/// Run one population pass under a trap, as a lazy birth runs
/// (`birth_lazy_family`). A population runs no program code, so nothing is
/// expected to throw inside one, but the JS throw transport runs no Rust
/// cleanups: a throw out of a `vm` realm's eager births would leave the
/// no-move window open (GC suppressed for the rest of the thread), the
/// builtin-definition flag set (the own-override guard would stop arming for
/// user installs) and the foreign-realm birth flag set. Here those guards
/// are opened outside the trap, so they close normally (the pass's own are
/// nested in them); the value is rooted across the collection the window
/// owes and thrown on.
#[inline(always)]
fn populate_trapped(populate: impl FnOnce()) {
    let thrown = crate::gc::RuntimeHandleScope::new();
    let value = thrown.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    let threw = {
        let _no_move = crate::gc::GcSuppressScope::new();
        let _realm = crate::array::RealmBirthScope::keep();
        super::super::own_override::as_builtin_definition(
            || match crate::exception::catch_js_throw(populate) {
                Ok(()) => false,
                Err(v) => {
                    value.set_nanbox_f64(v);
                    true
                }
            },
        )
    };
    if threw {
        crate::exception::rethrow_caught(crate::exception::throw_leaf::Caught::mint(
            value.get_nanbox_f64(),
        ));
    }
}

/// Phase A alone: the rows of `perry_abi::realm_phase` phase B does not bind.
/// Linked only into a program compiled for a two-phase realm.
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.populate_realm_core")
)]
#[inline(never)]
pub(crate) fn populate_realm_core(singleton_at_entry: *mut ObjectHeader) {
    populate_trapped(|| populate_realm_phase(singleton_at_entry, RealmPhases::Core))
}

/// Phase B alone, on a realm global phase A populated: the rows it left
/// unbound (`REALM_REST_GLOBALS`). Each keeps its declared slot (the global's
/// layout is static, so no key is added and none moves) and its family's
/// declaration order (the same `birth_family`). Runs inside the caller's
/// no-move window, and no program code runs inside it.
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.populate_realm_rest")
)]
#[cold]
#[inline(never)]
pub(crate) fn populate_realm_rest(singleton_at_entry: *mut ObjectHeader) {
    populate_trapped(|| populate_realm_phase(singleton_at_entry, RealmPhases::Rest))
}

/// Which phase(s) of the population one pass over the rows runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RealmPhases {
    /// Every row, in declaration order.
    Both,
    /// Phase A.
    Core,
    /// Phase B.
    Rest,
}

impl RealmPhases {
    /// Does this pass run the rows that are not a declared phase-B name?
    #[inline(always)]
    fn core(self) -> bool {
        self != RealmPhases::Rest
    }
    /// Select a row whose phase is fixed by the ABI declaration at compile time.
    #[inline(always)]
    fn binds(self, in_rest: bool) -> bool {
        match self {
            RealmPhases::Both => true,
            RealmPhases::Core => !in_rest,
            RealmPhases::Rest => in_rest,
        }
    }
}
crate::realm_decl! { Infinity, value = Infinity; NaN, value = NaN; crypto, attrs = 6, get = "crypto.<get>", births = [ArrayBuffer, Crypto, CryptoKey, Promise, SubtleCrypto]; global, attrs = 7, alias = "%Global%"; globalThis, alias = "%Global%"; localStorage, attrs = 4, get = "localStorage.<get>", set = "localStorage.<set>"; sessionStorage, attrs = 6, get = "sessionStorage.<get>", set = "sessionStorage.<set>"; undefined, value = undefined; }
// Compact the once-per-realm installer, not the methods it installs. Blanket
// Oz also shrinks/outlines hot array and iterator helpers (#13662).
//
// The one-pass population: every row, in declaration order. Its body is
// `populate_rows` specialized for `RealmPhases::Both`, so no row tests a
// phase: the code of the population as it was before the realm had phases.
#[optimize(size)]
#[inline(never)]
fn populate_global_this_builtins_inner(singleton_at_entry: *mut ObjectHeader) {
    populate_rows(singleton_at_entry, RealmPhases::Both)
}

/// One phase of a two-phase realm: the same rows, each behind its phase test
/// (`RealmPhases::binds`). A second copy of the population, linked only into
/// a program compiled for a two-phase realm.
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.populate_realm_phase")
)]
#[optimize(size)]
#[inline(never)]
fn populate_realm_phase(singleton_at_entry: *mut ObjectHeader, phases: RealmPhases) {
    populate_rows(singleton_at_entry, phases)
}

/// The rows of the population. Inlined into its two callers: with the
/// constant `Both` every phase test folds away.
#[inline(always)]
fn populate_rows(singleton_at_entry: *mut ObjectHeader, phases: RealmPhases) {
    if singleton_at_entry.is_null() {
        return;
    }
    // The realm is the runtime's, whichever init first asks for it.
    let _realm = crate::snap_census::runtime_scope();
    // #6982: this function installs several hundred builtins, and nearly every
    // step allocates (name strings, constructor closures, prototype objects).
    // Any of those allocations can trigger a collection, and an *evacuating*
    // minor relocates the globalThis singleton itself — it is an ordinary
    // nursery object at this point, not pinned.
    //
    // `js_get_global_this` registers the two slots that cache the singleton
    // (`THREAD_GLOBAL_THIS` and `GLOBAL_THIS_PTR`) as mutable roots precisely so
    // the collector rewrites them on a move, but the raw pointer handed to this
    // function is a plain by-value argument that nothing rewrites. After a move
    // every later `js_object_set_field_by_name(singleton, ..)` /
    // `set_builtin_property_attrs(singleton as usize, ..)` addressed the dead
    // from-space copy, whose bytes had already been recycled for freshly
    // relocated objects — the observed crashes read string payload where an
    // ArrayHeader/descriptor was expected (faulting addresses whose high half
    // was ASCII: 0x434c4f53_00000010 = "CLOS", 0x004e614e_00000008 = "NaN").
    //
    // Root the singleton in a `RuntimeHandleScope` and re-read it through the
    // handle at every use, so each use observes the post-move address. Binding
    // `singleton` as a closure rather than a value makes this exhaustive by
    // construction: any use that was not converted fails to compile.
    //
    // Only reachable when the conservative native-stack scan is off, which is
    // production's `Auto -> SkipDisabled` resolution; the scan was masking this
    // by pinning the argument register.
    //
    // #7217: rooting the singleton is necessary but NOT sufficient, and the
    // difference is the whole point of the allocation-point route.
    //
    // The singleton is one pointer. The bootstrap it drives is a *graph*:
    // `install_intl_namespace` -> `install_constructor` -> `install_function`
    // holds `ctor`, `proto` and `ns_obj` as raw `*mut ObjectHeader` locals
    // across dozens of allocating installs, and so do the error, typed-array,
    // generator, Reflect, Atomics, WebAssembly, … installers, in a dozen files
    // and several hundred call sites. Every one of those is a slot the
    // collector does not rewrite.
    //
    // On the SAFEPOINT route none of them can be exposed: a collection reached
    // from a loop back-edge poll only happens while user JS is running, and the
    // bootstrap runs no user JS. On the ALLOCATION-POINT route every one of the
    // bootstrap's own ~1.15 MB of allocations is a collection point, so the
    // whole graph is exposed at once. That is why three separate rooting fixes
    // verified green on `PERRY_GC_MOVING_LOOP_POLLS=1` were still red under
    // `PERRY_GC_HEAP_LIMIT=8 PERRY_GC_INCREMENTAL=0
    // PERRY_CONSERVATIVE_STACK_SCAN=off`: the collection they were failing on
    // was not in the code they had fixed, it was minor #0 landing inside this
    // bootstrap. `PERRY_GC_PROTECT_FROMSPACE=1` names it exactly —
    // `set_builtin_property_attrs` <- `intl::install_function` <-
    // `install_constructor` <- `install_intl_namespace` <- here, on an address
    // `retired_by_minor=#0`.
    //
    // THE INVARIANT: a bootstrap that builds an IMMORTAL object graph through
    // raw pointers held across its own allocations must run in a NO-MOVE
    // WINDOW. Rooting each holder individually is unbounded (hundreds of sites
    // across a dozen installer modules) and ungateable (no checker can prove
    // the set complete), while the window is one line and provably enough. It
    // costs nothing a collection would have recovered: every object born here
    // is reachable from `globalThis` for the life of the process, so a
    // collection inside the window frees nothing. Measured footprint of the
    // whole window: ~1.15 MB allocated, ~410 KB of it live afterwards, once per
    // thread.
    let _no_move = crate::gc::GcSuppressScope::new();
    let bootstrap_started = crate::gc::diagnostic_hooks::enabled().then(std::time::Instant::now);
    let scope = crate::gc::RuntimeHandleScope::new();
    let singleton_handle = scope.root_raw_mut_ptr(singleton_at_entry);
    let singleton = || singleton_handle.get_raw_mut_ptr::<ObjectHeader>();
    // R-GLOBAL-SLOT (LAZY2 step 4): a global born on its declared layout
    // (`GLOBAL_OBJECT`) is bound by slot stores; a pass on a realm the
    // program may already observe (phase B) defines, as any other global.
    let on_layout = phases != RealmPhases::Rest && global_on_declared_layout(singleton());
    const ALL_ATTRS: super::super::PropertyAttrs =
        super::super::PropertyAttrs::new(true, true, true);
    if phases.core() {
        let name = b"globalThis";
        let key = super::global_name_key(name);
        let value = crate::value::js_nanbox_pointer(singleton() as i64);
        bind_global(
            singleton(),
            on_layout,
            key,
            value,
            b"globalThis",
            super::super::PropertyAttrs::new(true, false, true),
        );
    }
    if phases.core() {
        // #4511: Node exposes the global object as `global` too
        // (`global === globalThis`). Install the same self-reference so bare
        // `global` / `(global as any).x` reads resolve to the real singleton
        // instead of the unknown-identifier sentinel.
        let name = b"global";
        let key = super::global_name_key(name);
        let value = crate::value::js_nanbox_pointer(singleton() as i64);
        bind_global(
            singleton(),
            on_layout,
            key,
            value,
            b"global",
            super::super::PropertyAttrs::new(true, true, true),
        );
    }
    // #2145: the shared `%TypedArray%` intrinsic is built by the first
    // typed-array birth (`birth_family`), not here: the typed arrays are
    // born at their first observation (LAZY2 step 2), and a realm that
    // births them eagerly (a `vm` context) builds it with its first kind.
    // The async / generator / async-generator towers are born at their first
    // observation (`ensure_function_kind_tower`), not here: an unborn tower is
    // unwritten by construction. Those born earlier are wired below.
    // Constructors: ClosureHeader-backed so typeof is "function".
    // #4533: native error subclasses must link to `Error` / `Error.prototype`.
    // `Error` is listed before its subclasses in GLOBAL_THIS_BUILTIN_CONSTRUCTORS,
    // so these are populated before the subclass iterations consume them.
    let mut birth = FamilyBirthState {
        error_ctor_bits: None,
        error_proto_bits: None,
        typed_array_intrinsic_ctor: std::ptr::null_mut(),
    };
    if phases == RealmPhases::Rest {
        // Phase A bound `Error`: a phase-B family reads it as a lazy birth does.
        birth = FamilyBirthState::of_bound_realm();
    }
    let owns_thread_entries = super::fetch_globals::is_thread_realm_global(singleton());
    for declaration in GLOBAL_THIS_BUILTIN_CONSTRUCTORS {
        let name = declaration.name;
        if !phases.binds(declaration.phase_b) {
            continue;
        }
        if name == "Buffer" {
            if !owns_thread_entries {
                // A `vm` context has no `Buffer` global (node: `typeof
                // Buffer` is "undefined" there), and minting the agent's
                // node:buffer constructor would birth the thread's
                // Uint8Array (R-V).
                continue;
            }
            let name_bytes = name.as_bytes();
            let name_key = super::global_name_key(name_bytes);
            let ctor_value = super::super::native_module::buffer_constructor_value();

            // #9173 / #11239: `class Buffer extends Uint8Array`. The mint
            // (`buffer_constructor_value`, Buffer's own birth, shared with the
            // `node:buffer` import) links both edges; this row only binds the
            // name. It still runs only with phase B: a realm whose phase B
            // never runs never mints Buffer and never births Uint8Array for it.
            bind_global(
                singleton(),
                on_layout,
                name_key,
                ctor_value,
                name.as_bytes(),
                super::super::PropertyAttrs::new(true, false, true),
            );
            continue;
        }
        if name == "Object" {
            // %Object% / %Object.prototype% are built on their own (a class
            // prototype needs them without the realm global); the thread's
            // realm global adopts them, a `vm`/eval realm gets its own pair.
            let (object_ctor, _) = object_intrinsics_for_realm(singleton());
            if !object_ctor.is_null() {
                let name_key = super::global_name_key(b"Object");
                bind_global(
                    singleton(),
                    on_layout,
                    name_key,
                    crate::value::js_nanbox_pointer(object_ctor as i64),
                    name.as_bytes(),
                    super::super::PropertyAttrs::new(true, false, true),
                );
            }
            continue;
        }
        if name == "Function" && owns_thread_entries {
            // %Function% / %Function.prototype% are born on their own (a
            // class value needs them without the realm global,
            // `ensure_function_intrinsics`); the thread's realm global adopts
            // them. A `vm`/eval realm births its own family below.
            let _ = super::function_intrinsic::ensure_function_intrinsics();
            let ctor = crate::array::intrinsic_constructor_addr_if_bound(declaration.identity);
            if ctor != 0 {
                let name_key = super::global_name_key(b"Function");
                bind_global(
                    singleton(),
                    on_layout,
                    name_key,
                    crate::value::js_nanbox_pointer(ctor as i64),
                    name.as_bytes(),
                    super::super::PropertyAttrs::new(true, false, true),
                );
            }
            continue;
        }
        if declaration.lazy && owns_thread_entries {
            // A lazy family born before this realm global existed
            // (`birth_without_realm_global`): the global adopts its
            // constructor, so there is one per realm whichever side asks first.
            let bound = crate::array::intrinsic_constructor_addr_if_bound(declaration.identity);
            if bound != 0 {
                if name == "Storage" {
                    // The accessors bound ahead of `Storage` (below), also when
                    // a storage read before the global birthed the family.
                    crate::web_storage::install_global_accessors(singleton());
                }
                let name_key = super::global_name_key(name.as_bytes());
                bind_global(
                    singleton(),
                    on_layout,
                    name_key,
                    crate::value::js_nanbox_pointer(bound as i64),
                    name.as_bytes(),
                    super::super::PropertyAttrs::new(true, false, true),
                );
                continue;
            }
        }
        let closure_ptr =
            super::super::global_this_tables::alloc_builtin_constructor(declaration.identity);
        if closure_ptr.is_null() {
            continue;
        }
        // A lazy family keeps only its constructor at setup: the realm's
        // [[Intrinsics]] entry holds it (prototype half 0) and the global
        // binds it below; `birth_lazy_family` births the rest on first ask.
        // Only the thread's realm defers (R-V): any other realm on the
        // thread (a `vm` context) births its families here, into its own
        // global, and never writes the thread's entries.
        let ctor_value = if declaration.lazy && owns_thread_entries {
            bind_lazy_constructor(declaration, closure_ptr);
            crate::value::js_nanbox_pointer(closure_ptr as i64)
        } else {
            birth_family(declaration, closure_ptr, owns_thread_entries, &mut birth)
        };
        if phases == RealmPhases::Rest {
            // The replace-lock of a phase-B family prototype is set here,
            // before the global's slot can name its constructor: phase A's
            // realm seal has already run and will not come back for it.
            if declaration.realm_seals_prototype {
                crate::object::builtin_proto::seal_realm_family_of(declaration);
            }
            // A constructor that is also a builtin namespace (`Date`): its
            // member holder (the constructor's bag) is sealed with it.
            if declaration.realm_seals_namespace {
                super::super::builtin_namespace::seal_namespace_value(name, ctor_value.to_bits());
            }
        }
        if name == "Storage" {
            // Node: `localStorage` / `sessionStorage` are accessors whose
            // getters make the areas; bound here, ahead of `Storage`.
            crate::web_storage::install_global_accessors(singleton());
        }
        let name_bytes = name.as_bytes();
        let name_key = super::global_name_key(name_bytes);
        bind_global(
            singleton(),
            on_layout,
            name_key,
            ctor_value,
            name.as_bytes(),
            super::super::PropertyAttrs::new(true, false, true),
        );
        super::super::native_module::publish_worker_messaging_constructor(
            singleton(),
            name,
            ctor_value,
        );
    }
    // Interface inheritance carries prototype methods. DOMException has
    // Error.prototype as its instance parent, but no Error constructor parent.
    // In the thread's realm a lazy child links in its own birth
    // (`link_interface_parent`). A `vm` realm is eager: every child links
    // here, to the parent its own global holds (R-V: its population reads
    // and births nothing of the thread's realm).
    for (child, parent, constructor_inherits) in INTERFACE_PARENTS {
        let Some(identity) = crate::object::BuiltinConstructorIdentity::for_name(child) else {
            continue;
        };
        let declaration = identity.declaration();
        if (declaration.lazy && owns_thread_entries) || !phases.binds(declaration.phase_b) {
            continue;
        }
        let (child_ctor, parent_ctor, child_proto, parent_proto) = if owns_thread_entries {
            (
                js_get_global_this_builtin_value(child.as_ptr(), child.len()),
                js_get_global_this_builtin_value(parent.as_ptr(), parent.len()),
                builtin_prototype_value(child),
                builtin_prototype_value(parent),
            )
        } else {
            let (child_ctor, child_proto) = realm_own_family(singleton(), child);
            let (parent_ctor, parent_proto) = realm_own_family(singleton(), parent);
            (child_ctor, parent_ctor, child_proto, parent_proto)
        };
        if constructor_inherits
            && JSValue::from_bits(child_ctor.to_bits()).is_pointer()
            && JSValue::from_bits(parent_ctor.to_bits()).is_pointer()
        {
            crate::closure::closure_set_static_prototype(
                crate::value::js_nanbox_get_pointer(child_ctor) as usize,
                parent_ctor.to_bits(),
            );
        }
        if JSValue::from_bits(child_proto.to_bits()).is_pointer()
            && JSValue::from_bits(parent_proto.to_bits()).is_pointer()
        {
            super::super::prototype_chain::object_set_static_prototype(
                crate::value::js_nanbox_get_pointer(child_proto) as usize,
                parent_proto.to_bits(),
            );
        }
    }
    // The hidden async/generator towers are allocated before the constructor
    // loop, but their parents are the `Function` values installed by that
    // loop. Complete those links now that both are available.
    if phases.core() {
        wire_function_intrinsic_parents();
    }
    // Callable global functions: ClosureHeader-backed values with real
    // dispatch so direct property reads and rebound calls match bare calls.
    const FUNCTIONS_IN_REST: u64 = super::phase_rows::rest_mask(GLOBAL_THIS_BUILTIN_FUNCTIONS);
    for (index, name) in GLOBAL_THIS_BUILTIN_FUNCTIONS.iter().copied().enumerate() {
        if !phases.binds((FUNCTIONS_IN_REST >> index) & 1 != 0) {
            continue;
        }
        let (info, arity, enumerable) = match name {
            "eval" => (
                crate::fn_info!(#[realm(eval)] export crate::object::global_this::fetch_globals::global_this_eval_thunk, 1; with_name("eval"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            "fetch" => (
                crate::fn_info!(#[realm(fetch, effects = { coerce(arg(0), ToPrimitive); reads(field(arg(1), method), field(arg(1), headers), field(arg(1), body), field(arg(1), referrer), field(arg(1), referrerPolicy), field(arg(1), mode), field(arg(1), credentials), field(arg(1), cache), field(arg(1), redirect), field(arg(1), integrity), field(arg(1), keepalive), field(arg(1), signal), field(arg(1), duplex), field(arg(1), priority), field(arg(1), window), field(arg(1), dispatcher)); coerce(field(arg(1), method), ToPrimitive); coerce(field(arg(1), referrer), ToPrimitive); coerce(field(arg(1), referrerPolicy), ToPrimitive); coerce(field(arg(1), mode), ToPrimitive); coerce(field(arg(1), credentials), ToPrimitive); coerce(field(arg(1), cache), ToPrimitive); coerce(field(arg(1), redirect), ToPrimitive); coerce(field(arg(1), integrity), ToPrimitive); coerce(field(arg(1), duplex), ToPrimitive); coerce(field(arg(1), priority), ToPrimitive); coerce(field(arg(1), headers), OwnKeys); coerce(iterated(iterated(field(arg(1), headers))), ToPrimitive); coerce(values(field(arg(1), headers)), ToPrimitive); coerce(field(arg(1), body), ToPrimitive); coerce(field(arg(1), body), AsyncIterate); stores(fresh); returns(promise(fresh(Response.prototype, slots = {bodyError: islot(field(arg(1), signal), reason) | islot(islot(arg(0), signal), reason)}), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype) | islot(field(arg(1), signal), reason) | islot(islot(arg(0), signal), reason))) })] export crate::object::global_fetch::global_this_fetch_thunk, 2; with_name("fetch"), with_rest(1)),
                1,
                true,
            ),
            "structuredClone" => (
                crate::fn_info!(#[realm(structuredClone, births = [ArrayBuffer, DOMException, Date, Uint8Array])] export crate::object::global_this::builtin_thunks::global_this_structured_clone_thunk, 2; with_name("structuredClone"), with_declared(2)),
                2,
                true,
            ),
            "atob" => (
                crate::fn_info!(#[realm(atob, births = [DOMException])] export crate::object::global_this::builtin_thunks::global_this_atob_thunk, 1; with_name("atob"), with_declared(1)),
                1,
                true,
            ),
            "btoa" => (
                crate::fn_info!(#[realm(btoa, births = [DOMException])] export crate::object::global_this::builtin_thunks::global_this_btoa_thunk, 1; with_name("btoa"), with_declared(1)),
                1,
                true,
            ),
            "setTimeout" => (
                crate::fn_info!(#[realm(setTimeout)] export crate::object::global_this::array_error::global_this_set_timeout_thunk, 3; with_name("setTimeout"), with_rest(2)),
                2,
                true,
            ),
            "clearTimeout" => (
                crate::fn_info!(#[realm(clearTimeout)] export crate::object::global_this::array_error::global_this_clear_timeout_thunk, 1; with_name("clearTimeout"), with_declared(1)),
                1,
                true,
            ),
            "setInterval" => (
                crate::fn_info!(#[realm(setInterval)] export crate::object::global_this::array_error::global_this_set_interval_thunk, 3; with_name("setInterval"), with_rest(2)),
                2,
                true,
            ),
            "clearInterval" => (
                crate::fn_info!(#[realm(clearInterval)] export crate::object::global_this::array_error::global_this_clear_interval_thunk, 1; with_name("clearInterval"), with_declared(1)),
                1,
                true,
            ),
            "setImmediate" => (
                crate::fn_info!(#[realm(setImmediate)] export crate::object::global_this::array_error::global_this_set_immediate_thunk, 2; with_name("setImmediate"), with_rest(1)),
                1,
                true,
            ),
            "clearImmediate" => (
                crate::fn_info!(#[realm(clearImmediate)] export crate::object::global_this::array_error::global_this_clear_immediate_thunk, 1; with_name("clearImmediate"), with_declared(1)),
                1,
                true,
            ),
            "queueMicrotask" => (
                crate::fn_info!(#[realm(queueMicrotask)] export crate::object::global_this::array_error::global_this_queue_microtask_thunk, 1; with_name("queueMicrotask"), with_declared(1)),
                1,
                true,
            ),
            // `gc([force])` — value form of the bare `gc()` call-intrinsic.
            // Non-enumerable (a debug/diagnostic global). The optional `force`
            // arg is accepted (arity 1) but ignored — Perry's gc is full.
            "gc" => (
                crate::fn_info!(#[realm(gc)] export crate::object::global_this::builtin_thunks::global_this_gc_thunk, 1; with_name("gc"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            // #2905: standard global helper functions.
            "parseInt" => (
                crate::fn_info!(#[realm(parseInt)] export crate::object::global_this::builtin_thunks::global_this_parse_int_thunk, 2; with_name("parseInt"), with_declared(2), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                2,
                false,
            ),
            "parseFloat" => (
                crate::fn_info!(#[realm(parseFloat)] export crate::object::global_this::builtin_thunks::global_this_parse_float_thunk, 1; with_name("parseFloat"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            "isNaN" => (
                crate::fn_info!(#[realm(isNaN)] export crate::object::global_this::builtin_thunks::global_this_is_nan_thunk, 1; with_name("isNaN"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            "isFinite" => (
                crate::fn_info!(#[realm(isFinite)] export crate::object::global_this::builtin_thunks::global_this_is_finite_thunk, 1; with_name("isFinite"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            "encodeURI" => (
                crate::fn_info!(#[realm(encodeURI)] export crate::object::global_this::builtin_thunks::global_this_encode_uri_thunk, 1; with_name("encodeURI"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            "decodeURI" => (
                crate::fn_info!(#[realm(decodeURI)] export crate::object::global_this::builtin_thunks::global_this_decode_uri_thunk, 1; with_name("decodeURI"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            "encodeURIComponent" => (
                crate::fn_info!(#[realm(encodeURIComponent)] export crate::object::global_this::builtin_thunks::global_this_encode_uri_component_thunk, 1; with_name("encodeURIComponent"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            "decodeURIComponent" => (
                crate::fn_info!(#[realm(decodeURIComponent)] export crate::object::global_this::builtin_thunks::global_this_decode_uri_component_thunk, 1; with_name("decodeURIComponent"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            // #4511: legacy escape/unescape (ES Annex B).
            // #4511: legacy escape/unescape (ES Annex B).
            "escape" => (
                crate::fn_info!(#[realm(escape)] export crate::object::global_this::builtin_thunks::global_this_escape_thunk, 1; with_name("escape"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            "unescape" => (
                crate::fn_info!(#[realm(unescape)] export crate::object::global_this::builtin_thunks::global_this_unescape_thunk, 1; with_name("unescape"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
                false,
            ),
            _ => continue,
        };
        let closure_ptr = crate::closure::js_closure_alloc(info, 0);
        if closure_ptr.is_null() {
            continue;
        }
        super::super::native_module::set_builtin_closure_length(closure_ptr as usize, arity);
        // The ECMA-262 global functions (eval, parseInt/parseFloat/isNaN/
        // isFinite/{en,de}codeURI{,Component}, Annex B escape/unescape) and
        // `gc` are built-in *non-constructor* functions: no `.prototype`
        // (reads back `undefined`) and `new fn()` throws a TypeError (test262
        // built-ins/{decodeURI,isNaN,parseFloat,…}/A5.6/A5.7/A2.6/A2.7/A7.6/
        // A7.7). Their declarations carry FN_NON_CONSTRUCTOR, and the closure
        // takes the non-constructor shape from that record. Node's host
        // functions (setTimeout, queueMicrotask, structuredClone, fetch, …)
        // are ordinary functions there, each with its own `prototype`; their
        // declarations do not carry the flag.
        // SAFETY: `info` is the declaration's static image record.
        if unsafe { (*info).flags } & crate::closure::FN_NON_CONSTRUCTOR != 0 {
            super::super::native_module::set_builtin_closure_non_constructable(
                closure_ptr as usize,
            );
        }
        let name_bytes = name.as_bytes();
        let name_key = super::global_name_key(name_bytes);
        let fn_value = crate::value::js_nanbox_pointer(closure_ptr as i64);
        bind_global(
            singleton(),
            on_layout,
            name_key,
            fn_value,
            name.as_bytes(),
            super::super::PropertyAttrs::new(true, enumerable, true),
        );
        if owns_thread_entries {
            crate::array::note_realm_function(name, closure_ptr as usize);
        }
    }
    // ECMA-262 21.1.2.12 / 21.1.2.13: `Number.parseFloat` and `Number.parseInt`
    // are the SAME function objects as the global `parseFloat` / `parseInt`
    // (`Number.parseFloat === parseFloat`). The Number constructor statics were
    // installed above with fresh thunks — before the global helpers existed —
    // so re-point them now at the global closures we just created on the
    // singleton. A value-read of `Number.parseFloat` resolves to the Number
    // constructor's own `parseFloat` field (see expr_member.rs reroute-undo),
    // which now holds the identical closure the bare `parseFloat` resolves to.
    if phases.core() {
        alias_number_static_to_global_function(singleton(), "parseFloat");
        alias_number_static_to_global_function(singleton(), "parseInt");
    }
    // Namespaces: plain ObjectHeader so typeof is "object" per spec.
    const NAMESPACES_IN_REST: u64 = super::phase_rows::rest_mask(GLOBAL_THIS_BUILTIN_NAMESPACES);
    for (index, name) in GLOBAL_THIS_BUILTIN_NAMESPACES.iter().copied().enumerate() {
        if !phases.binds(NAMESPACES_IN_REST & (1 << index) != 0) {
            continue;
        }
        let name_bytes = name.as_bytes();
        let name_key = super::global_name_key(name_bytes);
        let early = if owns_thread_entries && realm_built_namespace(name).is_some() {
            crate::array::realm_namespace_value(name)
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
        let ns_value = if JSValue::from_bits(early.to_bits()).is_pointer() {
            // Born before this realm global existed
            // (`namespace_without_realm_global`): the global adopts it.
            early
        } else if matches!(name, "console" | "process") {
            // #6230: dynamic method calls on the namespace *value* (`const p =
            // process; p.exit(1)`, `process["exit"](1)`, dynamic `console.log`)
            // need the module's runtime dispatch bucket. It is NOT installed
            // here: this function is statically reachable from core property
            // paths, so installing here linked both buckets (and `process`'s
            // stdio stream objects) into every binary. Codegen instead emits
            // `js_nm_install_process` / `js_nm_install_console` /
            // `js_install_global_value_surfaces` at every site that can yield
            // one of these values (see perry-codegen `global_value_installs`).
            js_create_native_module_namespace(name_bytes.as_ptr(), name_bytes.len())
        } else if let Some(create) = realm_built_namespace(name) {
            crate::value::js_nanbox_pointer(create() as i64)
        } else if name == "WebAssembly" {
            super::global_this_webassembly::create_webassembly_namespace()
        } else {
            let ns_obj = crate::realm_decl! { birth js_object_alloc(0, 0); realm { Temporal, kind = namespace, members = { Duration; Instant; PlainDate; PlainTime; PlainDateTime; PlainYearMonth; PlainMonthDay; ZonedDateTime; Now; [Symbol.toStringTag] = "Temporal"; }, births = [Array, BigInt, Error, Number, RangeError, String, TypeError]; Intl, kind = namespace, members = { getCanonicalLocales; supportedValuesOf; Locale; NumberFormat; DateTimeFormat; Collator; Segmenter; ListFormat; RelativeTimeFormat; PluralRules; DurationFormat; DisplayNames; }, births = [Array, String]; Atomics, kind = namespace, members = { load; isLockFree; store; add; sub; and; or; xor; exchange; compareExchange; notify; wait; waitAsync; [Symbol.toStringTag] = "Atomics"; }, births = [ArrayBuffer, Int32Array, Promise]; } };
            if ns_obj.is_null() {
                continue;
            }
            // #4139 + #4149: reify each namespace's own members as real
            // properties so the reflection APIs (`getOwnPropertyDescriptor`,
            // `getOwnPropertyNames`) observe them. Call sites (`Math.max(...)`,
            // `JSON.stringify(...)`, `Reflect.get(...)`) are codegen intrinsics
            // gated on the AST shape and never read these fields. Complete
            // Math/JSON/Reflect namespaces are constructed above.
            match name {
                "Atomics" => {
                    super::web_hooks::atomics_members(ns_obj);
                    set_intrinsic_to_string_tag(ns_obj, "Atomics");
                }
                "Intl" => crate::intl::install_intl_namespace(ns_obj),
                // Members come from the `temporal` install (see
                // `crate::temporal::hooked`); without it the namespace stays a
                // plain empty object, as in a build without the feature.
                "Temporal" => {
                    if crate::temporal::hooked::install_namespace(ns_obj) {
                        set_intrinsic_to_string_tag(ns_obj, "Temporal");
                    }
                }
                _ => {}
            }
            crate::value::js_nanbox_pointer(ns_obj as i64)
        };
        // The thread's cells are the thread realm's (R-V), whichever realm
        // binds a namespace first.
        if owns_thread_entries
            && ns_value.to_bits() & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        {
            crate::array::note_realm_namespace(
                name,
                (ns_value.to_bits() & crate::value::POINTER_MASK) as usize,
            );
        }
        if phases == RealmPhases::Rest {
            // As for a phase-B family prototype: sealed before the global's
            // slot can name it.
            super::super::builtin_namespace::seal_namespace_value(name, ns_value.to_bits());
        }
        bind_global(
            singleton(),
            on_layout,
            name_key,
            ns_value,
            name.as_bytes(),
            super::super::PropertyAttrs::new(true, false, true),
        );
    }
    // node:perf_hooks `performance` global: as in node, a replaceable
    // accessor (`get performance` / `set performance`, enumerable,
    // configurable). Its getter answers the one singleton the named import
    // resolves to, so `globalThis.performance === require("perf_hooks")
    // .performance` (#1327); the singleton, `Performance.prototype` and
    // `EventTarget.prototype` are born at that first read, not here (lazy
    // realm step 3: Performance is a lazy family).
    if phases.binds(const { super::phase_rows::in_rest("performance") }) {
        install_performance_accessor(singleton());
    }
    // Perf_hooks constructors are globals identical to the module exports.
    const PERFORMANCE_NAMES: &[&str] = &[
        "Performance",
        "PerformanceEntry",
        "PerformanceMark",
        "PerformanceMeasure",
        "PerformanceObserver",
        "PerformanceObserverEntryList",
        "PerformanceResourceTiming",
    ];
    const PERFORMANCE_IN_REST: u64 = super::phase_rows::rest_mask(PERFORMANCE_NAMES);
    for (index, name) in PERFORMANCE_NAMES.iter().copied().enumerate() {
        if !phases.binds(PERFORMANCE_IN_REST & (1 << index) != 0) {
            continue;
        }
        let key = super::global_name_key(name);
        let value =
            super::super::native_module::bound_native_callable_export_value("perf_hooks", name);
        bind_global(
            singleton(),
            on_layout,
            key,
            value,
            name.as_bytes(),
            ALL_ATTRS,
        );
    }
    // node: `class Performance extends EventTarget`. `Performance` inherits
    // EventTarget's statics, among them the `Symbol.for("nodejs.event_target")`
    // brand the listener methods check: its [[Prototype]] is the EventTarget
    // constructor (an unborn lazy constructor here: no family birth).
    // `Performance.prototype -> EventTarget.prototype` is linked by the birth
    // of `Performance.prototype` (`attach_perf_hooks_constructor`), its first
    // observation.
    if phases.binds(const { super::phase_rows::in_rest("Performance") }) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let perf_ctor = scope.root_nanbox_f64(
            super::super::native_module::bound_native_callable_export_value(
                "perf_hooks",
                "Performance",
            ),
        );
        let target_ctor = scope.root_nanbox_f64(js_get_global_this_builtin_value(
            b"EventTarget".as_ptr(),
            11,
        ));
        let is_ptr = |v: f64| JSValue::from_bits(v.to_bits()).is_pointer();
        if is_ptr(perf_ctor.get_nanbox_f64()) && is_ptr(target_ctor.get_nanbox_f64()) {
            crate::closure::closure_set_static_prototype(
                crate::value::js_nanbox_get_pointer(perf_ctor.get_nanbox_f64()) as usize,
                target_ctor.get_nanbox_f64().to_bits(),
            );
        }
    }
    // Accessors, value properties, aliases and the seal: phase A.
    if phases.core() {
        // The one webcrypto namespace object the runtime keeps
        // (`webcrypto_namespace`): the same object every read, and nothing
        // a program holds is written.
        let getter = crate::closure::js_closure_alloc(
            crate::fn_info!(#[realm("crypto.<get>", provider = closure_alloc, effects = { returns(namespace("node:crypto.webcrypto")) })] export crate::object::global_this::ctor_thunks::global_this_crypto_getter_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            0,
        );
        let getter_bits = if getter.is_null() {
            0
        } else {
            crate::value::js_nanbox_pointer(getter as i64).to_bits()
        };
        super::super::set_builtin_accessor_descriptor(
            singleton() as usize,
            "crypto".to_string(),
            super::super::AccessorDescriptor {
                get: getter_bits,
                set: 0,
            },
            super::super::PropertyAttrs::new(true, true, true),
        );
        // #2923: `globalThis.navigator` — Node's browser-compatible runtime
        // metadata object. Node installs it as a lazy accessor (get only,
        // enumerable, configurable); so does Perry. The getter builds the object
        // on the first read and keeps it in its one capture, so `navigator.language`
        // reads LC_ALL / LANG on first use, not while the realm is populated.
        // Its declared result is the realm's one navigator object (the
        // `navigator` namespace: the same object every read); the capture
        // that keeps it is no property, so no program value is written.
        {
            let getter = crate::closure::js_closure_alloc(
                crate::fn_info!(#[realm("navigator.<get>", provider = closure_alloc, capture = [undefined], effects = { returns(namespace("navigator")) })] export crate::navigator::global_this_navigator_getter_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            let getter_bits = if getter.is_null() {
                0
            } else {
                crate::closure::js_closure_set_capture_bits(getter, 0, crate::value::TAG_UNDEFINED);
                crate::value::js_nanbox_pointer(getter as i64).to_bits()
            };
            super::super::set_builtin_accessor_descriptor(
                singleton() as usize,
                "navigator".to_string(),
                super::super::AccessorDescriptor {
                    get: getter_bits,
                    set: 0,
                },
                super::super::PropertyAttrs::new(true, true, true),
            );
        }
        // ECMA-262 19.1/19.2/19.3: NaN, Infinity, and undefined are own data
        // properties of the global object with {writable:false, enumerable:false,
        // configurable:false}.  Install them so that
        // `Object.getOwnPropertyDescriptor(globalThis, "NaN")` returns a real
        // descriptor (test262 15.2.3.3-4-178/179/180) and
        // `Object.getOwnPropertyNames(globalThis)` includes them (15.2.3.4-4-1).
        {
            let non_writable = super::super::PropertyAttrs::new(false, false, false);
            for (name, value) in [("NaN", f64::NAN), ("Infinity", f64::INFINITY)] {
                let key = super::global_name_key(name);
                bind_global(
                    singleton(),
                    on_layout,
                    key,
                    value,
                    name.as_bytes(),
                    non_writable,
                );
            }
            let undef_key = super::global_name_key(b"undefined");
            let undef_val = f64::from_bits(crate::value::TAG_UNDEFINED);
            bind_global(
                singleton(),
                on_layout,
                undef_key,
                undef_val,
                b"undefined",
                super::super::PropertyAttrs::new(false, false, false),
            );
        }
        // ECMA-262 §23.2.3.33: `%TypedArray%.prototype.toString` must be the
        // same function object as `Array.prototype.toString`. Alias it now that
        // both the Array constructor and the TypedArray intrinsic are set up.
        alias_typed_array_proto_to_string();
        // #10497: memoize the intrinsic prototype identities while every
        // `globalThis.<Builtin>` still names its intrinsic — before any user code
        // can reassign the writable `globalThis.Function`.
        crate::array::prime_prototype_addr_cache();
        // #11915: every runtime-owned install and link above is done; from here a
        // mutation of an intrinsic prototype is the program's, and withdraws its
        // family's `Pristine` fact.
        crate::object::builtin_proto::seal_realm(singleton());
    }
    if let Some(started) = bootstrap_started {
        eprintln!(
            "[gc-globalthis-bootstrap] elapsed_us={}",
            started.elapsed().as_micros()
        );
    }
}

/// node's `performance` global: `{ get: get performance, set: set performance,
/// enumerable, configurable }` (`defineReplaceableLazyAttribute`). As in node
/// the pair shares one closure state: the getter's captures hold whether the
/// setter ran (capture 0) and the value it stored (capture 1); the setter
/// captures the getter. The layout declares the key an accessor, so the global
/// stays on it.
fn install_performance_accessor(global: *mut ObjectHeader) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let getter = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("performance.<get>", provider = closure_alloc, capture = [undefined, undefined], effects = { returns(namespace("performance") | islot(callee, value)) })] export crate::object::global_this::ctor_thunks::global_this_performance_getter_thunk, 0; with_name("get performance"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        2,
    ));
    if getter
        .get_raw_mut_ptr::<crate::closure::ClosureHeader>()
        .is_null()
    {
        return;
    }
    getter.with_mut_ptr(|p| {
        crate::closure::js_closure_set_capture_bits(p, 0, crate::value::TAG_UNDEFINED);
        crate::closure::js_closure_set_capture_bits(p, 1, crate::value::TAG_UNDEFINED);
    });
    let setter = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("performance.<set>", provider = closure, capture = [ref("performance.<get>")], effects = { stores(arg(0) -> islot(islot(callee, getter), value)); returns(prim(undefined)) })] export crate::object::global_this::ctor_thunks::global_this_performance_setter_thunk, 1; with_name("set performance"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        1,
    );
    if setter.is_null() {
        return;
    }
    let getter = getter.get_raw_mut_ptr::<crate::closure::ClosureHeader>();
    crate::closure::js_closure_set_capture_bits(
        setter,
        0,
        crate::value::js_nanbox_pointer(getter as i64).to_bits(),
    );
    super::super::set_builtin_accessor_descriptor(
        global as usize,
        "performance".to_string(),
        super::super::AccessorDescriptor {
            get: crate::value::js_nanbox_pointer(getter as i64).to_bits(),
            set: crate::value::js_nanbox_pointer(setter as i64).to_bits(),
        },
        super::super::PropertyAttrs::new(false, true, true),
    );
}

/// Is `global` on the realm global's declared layout (`GLOBAL_OBJECT`), with
/// no key added, moved or redefined since its birth? Only the thread realm's
/// global is born there (`js_get_global_this`); a `vm` context's global and
/// the tests' plain objects are not, and their population defines each key.
pub(super) fn global_on_declared_layout(global: *mut ObjectHeader) -> bool {
    // SAFETY: the realm's live global; the descriptor is image data.
    unsafe {
        crate::object::layout_desc::layout_word_if_installed(
            crate::object::runtime_layouts::GLOBAL_OBJECT::desc(),
        )
        .is_some_and(|word| (*global).parent_class_id == word)
    }
}

/// R-GLOBAL-SLOT (LAZY2 step 4): bind the realm global's declared data key
/// `name` to `value`. On its declared layout the key, its position and its
/// attributes are the layout's (the global is born with every key, each slot
/// `undefined`), so the binding is the slot store and nothing else: the
/// population runs before anything can observe the global, so no plan, fact
/// or seal has read the slot. Elsewhere (a `vm` realm, phase B) it is the
/// builtin definition it always was, with the layout's `attrs`.
#[inline(never)]
fn bind_global(
    global: *mut ObjectHeader,
    on_layout: bool,
    key: *const crate::StringHeader,
    value: f64,
    name: &[u8],
    attrs: super::super::PropertyAttrs,
) {
    if on_layout {
        if let Some(slot) = std::str::from_utf8(name)
            .ok()
            .and_then(crate::object::runtime_layouts::builtin_global_slot)
        {
            // SAFETY: `slot` is a declared position of the global's layout,
            // an inline slot (every `GLOBAL_OBJECT` slot is inline).
            unsafe { crate::object::store_object_field_slot(global, slot, value.to_bits()) };
            return;
        }
    }
    super::super::descriptor_state::define_builtin_data_property_bytes(
        global, key, value, name, attrs,
    );
}

/// Install `%TypedArray%.prototype.toString` as the same closure object as
/// `Array.prototype.toString` (ECMA-262 §23.2.3.33).
/// The realm state one family's birth reads from the families born before it.
pub(super) struct FamilyBirthState {
    pub(super) error_ctor_bits: Option<u64>,
    pub(super) error_proto_bits: Option<u64>,
    pub(super) typed_array_intrinsic_ctor: *mut crate::closure::ClosureHeader,
}

impl FamilyBirthState {
    /// The state for a family born after its realm's phase A: `Error` as the
    /// realm bound it, and `%TypedArray%` if it exists (only a typed-array
    /// row reads it, and the pass that binds those builds it first).
    fn of_bound_realm() -> Self {
        let bits = |addr: usize| {
            (addr != 0).then(|| crate::value::js_nanbox_pointer(addr as i64).to_bits())
        };
        let error = crate::object::BuiltinConstructorIdentity::Error;
        FamilyBirthState {
            error_ctor_bits: bits(crate::array::intrinsic_constructor_addr_if_bound(error)),
            error_proto_bits: bits(crate::array::intrinsic_prototype_addr_if_bound(error)),
            typed_array_intrinsic_ctor: crate::object::TYPED_ARRAY_INTRINSIC_PTR
                .load(Ordering::Acquire)
                as *mut crate::closure::ClosureHeader,
        }
    }
}

/// Is `name` one of the twelve typed-array kinds (the children of `%TypedArray%`)?
fn is_typed_array_kind(name: &str) -> bool {
    matches!(
        name,
        "Int8Array"
            | "Uint8Array"
            | "Uint8ClampedArray"
            | "Int16Array"
            | "Uint16Array"
            | "Int32Array"
            | "Uint32Array"
            | "Float16Array"
            | "Float32Array"
            | "Float64Array"
            | "BigInt64Array"
            | "BigUint64Array"
    )
}

/// A `vm` realm's own constructor of family `name` and its `prototype`, read
/// off the realm's global (undefined when the realm has no such data global).
/// Never the thread's intrinsics: a `vm` population births nothing there.
fn realm_own_family(global: *mut ObjectHeader, name: &str) -> (f64, f64) {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    if global.is_null() {
        return (undefined, undefined);
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let ctor = f64::from_bits(js_object_get_field_by_name(global, key).bits());
    let ctor_value = JSValue::from_bits(ctor.to_bits());
    if !ctor_value.is_pointer() {
        return (undefined, undefined);
    }
    let proto = crate::closure::closure_get_dynamic_prop(
        ctor_value.as_pointer::<crate::closure::ClosureHeader>() as usize,
        "prototype",
    );
    (ctor, f64::from_bits(proto.to_bits()))
}

/// (child, parent, the constructor also inherits) for the interface families.
const INTERFACE_PARENTS: [(&str, &str, bool); 10] = [
    ("AbortSignal", "EventTarget", true),
    ("MessagePort", "EventTarget", true),
    ("BroadcastChannel", "EventTarget", true),
    ("WebSocket", "EventTarget", true),
    ("CustomEvent", "Event", true),
    ("MessageEvent", "Event", true),
    ("CloseEvent", "Event", true),
    ("ErrorEvent", "Event", true),
    ("DOMException", "Error", false),
    ("File", "Blob", true),
];

/// A lazy interface child's links to its (eager) parent, made in its birth:
/// the same two links the population makes for an eager child.
fn link_interface_parent(
    name: &str,
    closure_ptr: *mut crate::closure::ClosureHeader,
    proto_obj: *mut ObjectHeader,
) {
    let Some(&(_, parent, constructor_inherits)) = INTERFACE_PARENTS
        .iter()
        .find(|(child, _, _)| *child == name)
    else {
        return;
    };
    let Some(parent) = crate::object::BuiltinConstructorIdentity::for_name(parent) else {
        return;
    };
    let parent_ctor = crate::array::intrinsic_constructor_addr_if_bound(parent);
    let mut parent_proto = crate::array::intrinsic_prototype_addr(parent);
    if name == "MessagePort" {
        // Node's chain: MessagePort.prototype > %NodeEventTarget.prototype% > EventTarget.prototype.
        parent_proto = crate::messaging_hook_slots::node_event_target_prototype(parent_proto);
    }
    if constructor_inherits && parent_ctor != 0 {
        crate::closure::closure_set_static_prototype(
            closure_ptr as usize,
            crate::value::js_nanbox_pointer(parent_ctor as i64).to_bits(),
        );
    }
    if parent_proto != 0 && !proto_obj.is_null() {
        super::super::prototype_chain::object_set_static_prototype(
            proto_obj as usize,
            crate::value::js_nanbox_pointer(parent_proto as i64).to_bits(),
        );
    }
}

/// One builtin family's birth after its constructor exists: the prototype,
/// the constructor's own properties, the prototype's members and hooks, and
/// the realm's [[Intrinsics]] entry. Returns the constructor value.
// Once per family, compacted like the population that calls it. One instance
// for every caller (the population, `birth_lazy_family`,
// `ensure_function_intrinsics`). It reads nothing of the realm global.
#[optimize(size)]
pub(super) fn birth_family(
    declaration: &BuiltinConstructorDeclaration,
    closure_ptr: *mut crate::closure::ClosureHeader,
    thread_realm: bool,
    state: &mut FamilyBirthState,
) -> f64 {
    let name = declaration.name;
    // R-V: only the thread's realm writes the thread's [[Intrinsics]] entries
    // and its `Error` root; a `vm` realm's births stay in its own global.
    // The caller says which realm: `ensure_function_intrinsics` births the
    // thread's Function family before its realm global exists.
    // The same gate for the noters this birth reaches without the realm
    // global (a prototype's declared instance layout, Array's values).
    let _realm_birth = crate::array::RealmBirthScope::enter(thread_realm);
    if thread_realm
        && state.error_proto_bits.is_none()
        && is_native_error_subclass_constructor(name)
    {
        // A lazy error kind births `Error` first, through the materializing
        // reader (R-BIRTH-COMPLETE), and links to it below.
        let error = crate::object::BuiltinConstructorIdentity::Error;
        let proto = crate::array::intrinsic_prototype_addr(error);
        let ctor = crate::array::intrinsic_constructor_addr_if_bound(error);
        let bits = |addr: usize| {
            (addr != 0).then(|| crate::value::js_nanbox_pointer(addr as i64).to_bits())
        };
        state.error_ctor_bits = bits(ctor);
        state.error_proto_bits = bits(proto);
    }
    if state.typed_array_intrinsic_ctor.is_null() && is_typed_array_kind(name) {
        // The first typed-array birth builds the shared `%TypedArray%`
        // (#2145) its kind links to; with `Array` born, its `toString` is
        // `%Array.prototype.toString%` (ECMA-262 23.2.3.33), aliased here
        // for a realm of either phase count.
        let built = crate::object::TYPED_ARRAY_INTRINSIC_PTR.load(Ordering::Acquire) == 0;
        state.typed_array_intrinsic_ctor = ensure_typed_array_intrinsic().0;
        if built {
            alias_typed_array_proto_to_string();
        }
    }
    let typed_array_intrinsic_ctor = state.typed_array_intrinsic_ctor;
    // #2889: install static methods (`Object.keys`, `Array.isArray`, ...)
    // on the constructor closure so rebound usage like
    // `const O = Object; O.keys(x)` dispatches through the real helpers.
    // The prototype is an own static data property too. Include it in
    // the initial attributed layout so adding name/length cannot spill it.
    let proto_obj = if declaration.no_prototype {
        // No instance prototype and no own `prototype` (ECMA-262 28.2: Proxy).
        std::ptr::null_mut()
    } else if name == "Array" {
        // A runtime with no compiled entry (the Rust tests) registers the
        // static layouts at realm bootstrap, as `js_shape_run_static_seed`
        // does before any user code (§6a); `%Array.prototype%` is born on
        // one of them.
        #[cfg(test)]
        crate::object::layout_desc::register_static_layouts();
        let arr = crate::realm_decl! { birth crate::array::realm_array_alloc(0, crate::array::ArrayElements::Scalars, false); realm { Array.prototype, kind = prototype, extends = Object.prototype, members = { length = 0.0, attrs = writable; constructor; slice; toString; entries; flatMap; keys; toLocaleString; toReversed; toSorted; toSpliced; with; flat; values; pop; shift; reverse; push; unshift; splice; fill; copyWithin; sort; forEach; map; filter; some; every; find; findIndex; findLast; findLastIndex; reduce; reduceRight; indexOf; lastIndexOf; includes; at; join; concat; [Symbol.iterator] = ref(Array.prototype.values); [Symbol.unscopables] = ref("Array.prototype[\"@@unscopables\"]"), attrs = configurable; }; } };
        // SAFETY: the fresh intrinsic, under this bootstrap's no-move scope.
        unsafe {
            crate::array::array_prototype_property_bag_ensure(
                arr,
                super::proto_room::BUILTIN_PROTOTYPE_ROOM,
            );
        }
        arr as *mut ObjectHeader
    } else if name == "Iterator" {
        crate::object::iterator_ctor::iterator_prototype_object()
    } else if let Some(proto) = layout_births::declared_layout_prototype(name) {
        proto
    } else {
        let proto = crate::realm_decl! { birth super::proto_room::alloc_builtin_prototype(); realm { AbortController.prototype, members = { constructor; signal = accessor(get = "AbortController.prototype.signal.<get>"), attrs = enumerable | configurable; abort, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "AbortController"; }; AbortSignal.prototype, extends = EventTarget.prototype, members = { constructor; aborted = accessor(get = "AbortSignal.prototype.aborted.<get>"), attrs = enumerable | configurable; reason = accessor(get = "AbortSignal.prototype.reason.<get>"); throwIfAborted; onabort = accessor(get = "AbortSignal.prototype.onabort.<get>", set = "AbortSignal.prototype.onabort.<set>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "AbortSignal"; }; AggregateError.prototype, extends = Error.prototype, members = { constructor; name = "AggregateError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; ArrayBuffer.prototype, members = { constructor; byteLength = accessor(get = "ArrayBuffer.prototype.byteLength.<get>"); slice; maxByteLength = accessor(get = "ArrayBuffer.prototype.maxByteLength.<get>"); resizable = accessor(get = "ArrayBuffer.prototype.resizable.<get>"); resize; transfer; transferToFixedLength; detached = accessor(get = "ArrayBuffer.prototype.detached.<get>"); [Symbol.toStringTag] = "ArrayBuffer"; }; AsyncDisposableStack.prototype, members = { constructor; disposed = accessor(get = "AsyncDisposableStack.prototype.disposed.<get>"); use; adopt; defer; disposeAsync; move; [Symbol.asyncDispose] = ref(AsyncDisposableStack.prototype.disposeAsync); [Symbol.toStringTag] = "AsyncDisposableStack"; }; BigInt.prototype, members = { constructor; toString; valueOf; toLocaleString; [Symbol.toStringTag] = "BigInt"; }; Blob.prototype, members = { constructor; type = accessor(get = "Blob.prototype.type.<get>"), attrs = enumerable | configurable; size = accessor(get = "Blob.prototype.size.<get>"), attrs = enumerable | configurable; slice, attrs = writable | enumerable | configurable; arrayBuffer, attrs = writable | enumerable | configurable; text, attrs = writable | enumerable | configurable; bytes, attrs = writable | enumerable | configurable; stream, attrs = writable | enumerable | configurable; textStream, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "Blob"; }; Boolean.prototype, members = { constructor; toString; valueOf; }; BroadcastChannel.prototype, extends = EventTarget.prototype, members = { constructor; name = accessor(get = "BroadcastChannel.prototype.name.<get>"), attrs = enumerable | configurable; close, attrs = writable | enumerable | configurable; postMessage, attrs = writable | enumerable | configurable; ref, attrs = writable | enumerable | configurable; unref, attrs = writable | enumerable | configurable; onmessage = accessor(get = "BroadcastChannel.prototype.onmessage.<get>", set = "BroadcastChannel.prototype.onmessage.<set>"), attrs = enumerable | configurable; onmessageerror = accessor(get = "BroadcastChannel.prototype.onmessageerror.<get>", set = "BroadcastChannel.prototype.onmessageerror.<set>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "BroadcastChannel"; }, births = [Date]; CompressionStream.prototype, members = { constructor; }; Crypto.prototype, lock = chain, members = { constructor; subtle = accessor(get = "Crypto.prototype.subtle.<get>"), attrs = enumerable | configurable; getRandomValues, attrs = writable | enumerable | configurable; randomUUID, attrs = writable | enumerable | configurable; }; CryptoKey.prototype, members = { constructor; algorithm = accessor(get = "CryptoKey.prototype.algorithm.<get>"), attrs = enumerable | configurable; extractable = accessor(get = "CryptoKey.prototype.extractable.<get>"), attrs = enumerable | configurable; type = accessor(get = "CryptoKey.prototype.type.<get>"), attrs = enumerable | configurable; usages = accessor(get = "CryptoKey.prototype.usages.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "CryptoKey"; }; MessageEvent.prototype, extends = Event.prototype, members = { constructor; data = accessor(get = "MessageEvent.prototype.data.<get>"), attrs = enumerable | configurable; origin = accessor(get = "MessageEvent.prototype.origin.<get>"), attrs = enumerable | configurable; lastEventId = accessor(get = "MessageEvent.prototype.lastEventId.<get>"), attrs = enumerable | configurable; source = accessor(get = "MessageEvent.prototype.source.<get>"), attrs = enumerable | configurable; ports = accessor(get = "MessageEvent.prototype.ports.<get>"), attrs = enumerable | configurable; initMessageEvent, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "MessageEvent"; }; CloseEvent.prototype, extends = Event.prototype, members = { constructor; wasClean = accessor(get = "CloseEvent.prototype.wasClean.<get>"), attrs = enumerable | configurable; code = accessor(get = "CloseEvent.prototype.code.<get>"), attrs = enumerable | configurable; reason = accessor(get = "CloseEvent.prototype.reason.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "CloseEvent"; }; ErrorEvent.prototype, extends = Event.prototype, members = { constructor; message = accessor(get = "ErrorEvent.prototype.message.<get>"), attrs = enumerable | configurable; filename = accessor(get = "ErrorEvent.prototype.filename.<get>"), attrs = enumerable | configurable; lineno = accessor(get = "ErrorEvent.prototype.lineno.<get>"), attrs = enumerable | configurable; colno = accessor(get = "ErrorEvent.prototype.colno.<get>"), attrs = enumerable | configurable; error = accessor(get = "ErrorEvent.prototype.error.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "ErrorEvent"; }; CustomEvent.prototype, extends = Event.prototype, members = { constructor; detail = accessor(get = "CustomEvent.prototype.detail.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "CustomEvent"; }; DOMException.prototype, extends = Error.prototype, members = { constructor; name = accessor(get = "DOMException.prototype.name.<get>"), attrs = enumerable | configurable; message = accessor(get = "DOMException.prototype.message.<get>"), attrs = enumerable | configurable; code = accessor(get = "DOMException.prototype.code.<get>"), attrs = enumerable | configurable; INDEX_SIZE_ERR = 1.0, attrs = enumerable; DOMSTRING_SIZE_ERR = 2.0, attrs = enumerable; HIERARCHY_REQUEST_ERR = 3.0, attrs = enumerable; WRONG_DOCUMENT_ERR = 4.0, attrs = enumerable; INVALID_CHARACTER_ERR = 5.0, attrs = enumerable; NO_DATA_ALLOWED_ERR = 6.0, attrs = enumerable; NO_MODIFICATION_ALLOWED_ERR = 7.0, attrs = enumerable; NOT_FOUND_ERR = 8.0, attrs = enumerable; NOT_SUPPORTED_ERR = 9.0, attrs = enumerable; INUSE_ATTRIBUTE_ERR = 10.0, attrs = enumerable; INVALID_STATE_ERR = 11.0, attrs = enumerable; SYNTAX_ERR = 12.0, attrs = enumerable; INVALID_MODIFICATION_ERR = 13.0, attrs = enumerable; NAMESPACE_ERR = 14.0, attrs = enumerable; INVALID_ACCESS_ERR = 15.0, attrs = enumerable; VALIDATION_ERR = 16.0, attrs = enumerable; TYPE_MISMATCH_ERR = 17.0, attrs = enumerable; SECURITY_ERR = 18.0, attrs = enumerable; NETWORK_ERR = 19.0, attrs = enumerable; ABORT_ERR = 20.0, attrs = enumerable; URL_MISMATCH_ERR = 21.0, attrs = enumerable; QUOTA_EXCEEDED_ERR = 22.0, attrs = enumerable; TIMEOUT_ERR = 23.0, attrs = enumerable; INVALID_NODE_TYPE_ERR = 24.0, attrs = enumerable; DATA_CLONE_ERR = 25.0, attrs = enumerable; [Symbol.toStringTag] = "DOMException"; }; DataView.prototype, members = { constructor; buffer = accessor(get = "DataView.prototype.buffer.<get>"); byteLength = accessor(get = "DataView.prototype.byteLength.<get>"); byteOffset = accessor(get = "DataView.prototype.byteOffset.<get>"); getInt8; setInt8; getUint8; setUint8; getInt16; setInt16; getUint16; setUint16; getInt32; setInt32; getUint32; setUint32; getFloat32; setFloat32; getFloat64; setFloat64; getBigInt64; setBigInt64; getBigUint64; setBigUint64; getFloat16; setFloat16; [Symbol.toStringTag] = "DataView"; }; Date.prototype, members = { constructor; getDate; getDay; getFullYear; getHours; getMilliseconds; getMinutes; getMonth; getSeconds; getTime; getTimezoneOffset; getUTCDate; getUTCDay; getUTCFullYear; getUTCHours; getUTCMilliseconds; getUTCMinutes; getUTCMonth; getUTCSeconds; getYear; setDate; setFullYear; setHours; setMilliseconds; setMinutes; setMonth; setSeconds; setTime; setUTCDate; setUTCFullYear; setUTCHours; setUTCMilliseconds; setUTCMinutes; setUTCMonth; setUTCSeconds; setYear; toDateString; toISOString; toJSON; toLocaleDateString; toLocaleString; toLocaleTimeString; toTimeString; toUTCString = ref(Date.prototype.toGMTString); valueOf; toTemporalInstant; toGMTString; toString; [Symbol.toPrimitive], attrs = configurable; }; DecompressionStream.prototype, members = { constructor; }; DisposableStack.prototype, members = { constructor; disposed = accessor(get = "DisposableStack.prototype.disposed.<get>"); use; adopt; defer; dispose; move; [Symbol.dispose] = ref(DisposableStack.prototype.dispose); [Symbol.toStringTag] = "DisposableStack"; }; EvalError.prototype, extends = Error.prototype, members = { constructor; name = "EvalError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; Event.prototype, members = { constructor; initEvent, attrs = writable | enumerable | configurable; stopImmediatePropagation, attrs = writable | enumerable | configurable; preventDefault, attrs = writable | enumerable | configurable; target = accessor(get = "Event.prototype.target.<get>"), attrs = enumerable | configurable; currentTarget = accessor(get = "Event.prototype.currentTarget.<get>"), attrs = enumerable | configurable; srcElement = accessor(get = "Event.prototype.srcElement.<get>"), attrs = enumerable | configurable; type = accessor(get = "Event.prototype.type.<get>"), attrs = enumerable | configurable; cancelable = accessor(get = "Event.prototype.cancelable.<get>"), attrs = enumerable | configurable; defaultPrevented = accessor(get = "Event.prototype.defaultPrevented.<get>"), attrs = enumerable | configurable; timeStamp = accessor(get = "Event.prototype.timeStamp.<get>"), attrs = enumerable | configurable; composedPath, attrs = writable | enumerable | configurable; returnValue = accessor(get = "Event.prototype.returnValue.<get>", set = "Event.prototype.returnValue.<set>"), attrs = enumerable | configurable; bubbles = accessor(get = "Event.prototype.bubbles.<get>"), attrs = enumerable | configurable; composed = accessor(get = "Event.prototype.composed.<get>"), attrs = enumerable | configurable; eventPhase = accessor(get = "Event.prototype.eventPhase.<get>"), attrs = enumerable | configurable; cancelBubble = accessor(get = "Event.prototype.cancelBubble.<get>", set = "Event.prototype.cancelBubble.<set>"), attrs = enumerable | configurable; stopPropagation, attrs = writable | enumerable | configurable; isTrusted = accessor(get = "Event.prototype.isTrusted.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "Event"; }; File.prototype, extends = Blob.prototype, members = { constructor; name = accessor(get = "File.prototype.name.<get>"), attrs = enumerable | configurable; lastModified = accessor(get = "File.prototype.lastModified.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "File"; }; FinalizationRegistry.prototype, members = { constructor; register; unregister; [Symbol.toStringTag] = "FinalizationRegistry"; }; FormData.prototype, lock = name, members = { constructor; append, attrs = writable | enumerable | configurable; delete, attrs = writable | enumerable | configurable; get, attrs = writable | enumerable | configurable; getAll, attrs = writable | enumerable | configurable; has, attrs = writable | enumerable | configurable; set, attrs = writable | enumerable | configurable; keys, attrs = writable | enumerable | configurable; values, attrs = writable | enumerable | configurable; entries, attrs = writable | enumerable | configurable; forEach, attrs = writable | enumerable | configurable; [Symbol.iterator] = ref(FormData.prototype.entries); [Symbol.toStringTag] = "FormData"; }; Headers.prototype, members = { constructor; append, attrs = writable | enumerable | configurable; delete, attrs = writable | enumerable | configurable; get, attrs = writable | enumerable | configurable; has, attrs = writable | enumerable | configurable; set, attrs = writable | enumerable | configurable; getSetCookie, attrs = writable | enumerable | configurable; keys, attrs = writable | enumerable | configurable; values, attrs = writable | enumerable | configurable; entries, attrs = writable | enumerable | configurable; forEach, attrs = writable | enumerable | configurable; [Symbol.iterator] = ref(Headers.prototype.entries); [Symbol.toStringTag] = "Headers"; }; MessageChannel.prototype, members = { constructor; [Symbol.toStringTag] = "MessageChannel"; }; MessagePort.prototype, extends = "%NodeEventTarget.prototype%", members = { constructor; postMessage, attrs = writable | enumerable | configurable; start, attrs = writable | enumerable | configurable; ref, attrs = writable | enumerable | configurable; unref, attrs = writable | enumerable | configurable; hasRef, attrs = writable | enumerable | configurable; onmessage = accessor(get = "MessagePort.prototype.onmessage.<get>", set = "MessagePort.prototype.onmessage.<set>"), attrs = enumerable | configurable; onmessageerror = accessor(get = "MessagePort.prototype.onmessageerror.<get>", set = "MessagePort.prototype.onmessageerror.<set>"), attrs = enumerable | configurable; close, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "MessagePort"; }, births = [Date]; Navigator.prototype, members = { constructor; hardwareConcurrency = accessor(get = "Navigator.prototype.hardwareConcurrency.<get>"), attrs = enumerable | configurable; locks = accessor(get = "Navigator.prototype.locks.<get>"), attrs = enumerable | configurable; language = accessor(get = "Navigator.prototype.language.<get>"), attrs = enumerable | configurable; languages = accessor(get = "Navigator.prototype.languages.<get>"), attrs = enumerable | configurable; userAgent = accessor(get = "Navigator.prototype.userAgent.<get>"), attrs = enumerable | configurable; platform = accessor(get = "Navigator.prototype.platform.<get>"), attrs = enumerable | configurable; }; Number.prototype, members = { constructor; toExponential; toFixed; toLocaleString; toPrecision; toString; valueOf; }; Promise.prototype, members = { constructor; catch; finally; then; [Symbol.toStringTag] = "Promise"; }; RangeError.prototype, extends = Error.prototype, members = { constructor; name = "RangeError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; ReadableByteStreamController.prototype, members = { constructor; byobRequest = accessor(get = "ReadableByteStreamController.prototype.byobRequest.<get>"), attrs = enumerable | configurable; desiredSize = accessor(get = "ReadableByteStreamController.prototype.desiredSize.<get>"), attrs = enumerable | configurable; close, attrs = writable | enumerable | configurable; enqueue, attrs = writable | enumerable | configurable; error, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "ReadableByteStreamController"; }; ReadableStream.prototype, members = { constructor; locked = accessor(get = "ReadableStream.prototype.locked.<get>"), attrs = enumerable | configurable; cancel, attrs = writable | enumerable | configurable; getReader, attrs = writable | enumerable | configurable; pipeThrough, attrs = writable | enumerable | configurable; pipeTo, attrs = writable | enumerable | configurable; tee, attrs = writable | enumerable | configurable; values, attrs = writable | enumerable | configurable; [Symbol.asyncIterator] = ref(ReadableStream.prototype.values); [Symbol.toStringTag] = "ReadableStream"; }; ReadableStreamBYOBReader.prototype, members = { constructor; closed = accessor(get = "ReadableStreamBYOBReader.prototype.closed.<get>"), attrs = enumerable | configurable; cancel, attrs = writable | enumerable | configurable; read, attrs = writable | enumerable | configurable; releaseLock, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "ReadableStreamBYOBReader"; }; ReadableStreamBYOBRequest.prototype, members = { constructor; view = accessor(get = "ReadableStreamBYOBRequest.prototype.view.<get>"), attrs = enumerable | configurable; respond, attrs = writable | enumerable | configurable; respondWithNewView, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "ReadableStreamBYOBRequest"; }; ReadableStreamDefaultController.prototype, members = { constructor; desiredSize = accessor(get = "ReadableStreamDefaultController.prototype.desiredSize.<get>"), attrs = enumerable | configurable; close, attrs = writable | enumerable | configurable; enqueue, attrs = writable | enumerable | configurable; error, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "ReadableStreamDefaultController"; }; ReadableStreamDefaultReader.prototype, members = { constructor; closed = accessor(get = "ReadableStreamDefaultReader.prototype.closed.<get>"), attrs = enumerable | configurable; cancel, attrs = writable | enumerable | configurable; read, attrs = writable | enumerable | configurable; releaseLock, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "ReadableStreamDefaultReader"; }; ReferenceError.prototype, extends = Error.prototype, members = { constructor; name = "ReferenceError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; Request.prototype, lock = name, members = { constructor; body = accessor(get = "Request.prototype.body.<get>"), attrs = enumerable | configurable; bodyUsed = accessor(get = "Request.prototype.bodyUsed.<get>"), attrs = enumerable | configurable; cache = accessor(get = "Request.prototype.cache.<get>"), attrs = enumerable | configurable; credentials = accessor(get = "Request.prototype.credentials.<get>"), attrs = enumerable | configurable; destination = accessor(get = "Request.prototype.destination.<get>"), attrs = enumerable | configurable; duplex = accessor(get = "Request.prototype.duplex.<get>"), attrs = enumerable | configurable; headers = accessor(get = "Request.prototype.headers.<get>"), attrs = enumerable | configurable; integrity = accessor(get = "Request.prototype.integrity.<get>"), attrs = enumerable | configurable; keepalive = accessor(get = "Request.prototype.keepalive.<get>"), attrs = enumerable | configurable; method = accessor(get = "Request.prototype.method.<get>"), attrs = enumerable | configurable; mode = accessor(get = "Request.prototype.mode.<get>"), attrs = enumerable | configurable; redirect = accessor(get = "Request.prototype.redirect.<get>"), attrs = enumerable | configurable; referrer = accessor(get = "Request.prototype.referrer.<get>"), attrs = enumerable | configurable; referrerPolicy = accessor(get = "Request.prototype.referrerPolicy.<get>"), attrs = enumerable | configurable; signal = accessor(get = "Request.prototype.signal.<get>"), attrs = enumerable | configurable; url = accessor(get = "Request.prototype.url.<get>"), attrs = enumerable | configurable; clone, attrs = writable | enumerable | configurable; blob, attrs = writable | enumerable | configurable; arrayBuffer, attrs = writable | enumerable | configurable; text, attrs = writable | enumerable | configurable; json, attrs = writable | enumerable | configurable; formData, attrs = writable | enumerable | configurable; bytes, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "Request"; }; Response.prototype, lock = name, members = { constructor; type = accessor(get = "Response.prototype.type.<get>"), attrs = enumerable | configurable; url = accessor(get = "Response.prototype.url.<get>"), attrs = enumerable | configurable; redirected = accessor(get = "Response.prototype.redirected.<get>"), attrs = enumerable | configurable; status = accessor(get = "Response.prototype.status.<get>"), attrs = enumerable | configurable; ok = accessor(get = "Response.prototype.ok.<get>"), attrs = enumerable | configurable; statusText = accessor(get = "Response.prototype.statusText.<get>"), attrs = enumerable | configurable; headers = accessor(get = "Response.prototype.headers.<get>"), attrs = enumerable | configurable; body = accessor(get = "Response.prototype.body.<get>"), attrs = enumerable | configurable; bodyUsed = accessor(get = "Response.prototype.bodyUsed.<get>"), attrs = enumerable | configurable; clone, attrs = writable | enumerable | configurable; blob, attrs = writable | enumerable | configurable; arrayBuffer, attrs = writable | enumerable | configurable; text, attrs = writable | enumerable | configurable; json, attrs = writable | enumerable | configurable; formData, attrs = writable | enumerable | configurable; bytes, attrs = writable | enumerable | configurable; textStream, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "Response"; }; SharedArrayBuffer.prototype, members = { constructor; byteLength = accessor(get = "SharedArrayBuffer.prototype.byteLength.<get>"); slice; maxByteLength = accessor(get = "SharedArrayBuffer.prototype.maxByteLength.<get>"); growable = accessor(get = "SharedArrayBuffer.prototype.growable.<get>"); grow; [Symbol.toStringTag] = "SharedArrayBuffer"; }; Storage.prototype, members = { constructor; clear, attrs = writable | enumerable | configurable; getItem, attrs = writable | enumerable | configurable; key, attrs = writable | enumerable | configurable; removeItem, attrs = writable | enumerable | configurable; setItem, attrs = writable | enumerable | configurable; length = accessor(get = "Storage.prototype.length.<get>"), attrs = enumerable; }; String.prototype, members = { constructor; at; charAt; charCodeAt; codePointAt; anchor; big; blink; bold; fixed; fontcolor; fontsize; italics; link; small; strike; sub; sup; concat; endsWith; includes; indexOf; isWellFormed; lastIndexOf; localeCompare; match; matchAll; normalize; padEnd; padStart; repeat; replace; replaceAll; search; slice; split; startsWith; substr; substring; toLocaleLowerCase; toLocaleUpperCase; toLowerCase; toUpperCase; toWellFormed; trim; trimEnd; trimStart = ref(String.prototype.trimLeft); trimLeft; trimRight = ref(String.prototype.trimEnd); valueOf; toString; [Symbol.iterator]; }; SubtleCrypto.prototype, lock = chain, members = { constructor; encrypt, attrs = writable | enumerable | configurable; decrypt, attrs = writable | enumerable | configurable; sign, attrs = writable | enumerable | configurable; verify, attrs = writable | enumerable | configurable; digest, attrs = writable | enumerable | configurable; generateKey, attrs = writable | enumerable | configurable; deriveKey, attrs = writable | enumerable | configurable; deriveBits, attrs = writable | enumerable | configurable; importKey, attrs = writable | enumerable | configurable; exportKey, attrs = writable | enumerable | configurable; wrapKey, attrs = writable | enumerable | configurable; unwrapKey, attrs = writable | enumerable | configurable; getPublicKey, attrs = writable | enumerable | configurable; encapsulateBits, attrs = writable | enumerable | configurable; encapsulateKey, attrs = writable | enumerable | configurable; decapsulateBits, attrs = writable | enumerable | configurable; decapsulateKey, attrs = writable | enumerable | configurable; }; SuppressedError.prototype, extends = Error.prototype, members = { constructor; name = "SuppressedError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; Symbol.prototype, members = { constructor; toString; valueOf; description = accessor(get = "Symbol.prototype.description.<get>"); [Symbol.toStringTag] = "Symbol"; [Symbol.toPrimitive], attrs = configurable; }; SyntaxError.prototype, extends = Error.prototype, members = { constructor; name = "SyntaxError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; TextDecoderStream.prototype, members = { constructor; }; TextEncoder.prototype, members = { constructor; encode, attrs = writable | enumerable | configurable; encodeInto, attrs = writable | enumerable | configurable; encoding = accessor(get = "TextEncoder.prototype.encoding.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "TextEncoder"; }; TextEncoderStream.prototype, members = { constructor; }; TransformStream.prototype, members = { constructor; readable = accessor(get = "TransformStream.prototype.readable.<get>"), attrs = enumerable | configurable; writable = accessor(get = "TransformStream.prototype.writable.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "TransformStream"; }; TransformStreamDefaultController.prototype, members = { constructor; desiredSize = accessor(get = "TransformStreamDefaultController.prototype.desiredSize.<get>"), attrs = enumerable | configurable; enqueue, attrs = writable | enumerable | configurable; error, attrs = writable | enumerable | configurable; terminate, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "TransformStreamDefaultController"; }; TypeError.prototype, extends = Error.prototype, members = { constructor; name = "TypeError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; URIError.prototype, extends = Error.prototype, members = { constructor; name = "URIError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; URL.prototype, members = { constructor; toString, attrs = writable | enumerable | configurable; href = accessor(get = "URL.prototype.href.<get>", set = "URL.prototype.href.<set>"), attrs = enumerable | configurable; origin = accessor(get = "URL.prototype.origin.<get>"), attrs = enumerable | configurable; protocol = accessor(get = "URL.prototype.protocol.<get>", set = "URL.prototype.protocol.<set>"), attrs = enumerable | configurable; username = accessor(get = "URL.prototype.username.<get>", set = "URL.prototype.username.<set>"), attrs = enumerable | configurable; password = accessor(get = "URL.prototype.password.<get>", set = "URL.prototype.password.<set>"), attrs = enumerable | configurable; host = accessor(get = "URL.prototype.host.<get>", set = "URL.prototype.host.<set>"), attrs = enumerable | configurable; hostname = accessor(get = "URL.prototype.hostname.<get>", set = "URL.prototype.hostname.<set>"), attrs = enumerable | configurable; port = accessor(get = "URL.prototype.port.<get>", set = "URL.prototype.port.<set>"), attrs = enumerable | configurable; pathname = accessor(get = "URL.prototype.pathname.<get>", set = "URL.prototype.pathname.<set>"), attrs = enumerable | configurable; search = accessor(get = "URL.prototype.search.<get>", set = "URL.prototype.search.<set>"), attrs = enumerable | configurable; searchParams = accessor(get = "URL.prototype.searchParams.<get>"), attrs = enumerable | configurable; hash = accessor(get = "URL.prototype.hash.<get>", set = "URL.prototype.hash.<set>"), attrs = enumerable | configurable; toJSON, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "URL"; }; URLPattern.prototype, members = { constructor; exec; test; hasRegExpGroups = undefined, attrs = configurable; hash = undefined, attrs = configurable; hostname = undefined, attrs = configurable; password = undefined, attrs = configurable; pathname = undefined, attrs = configurable; port = undefined, attrs = configurable; protocol = undefined, attrs = configurable; search = undefined, attrs = configurable; username = undefined, attrs = configurable; [Symbol.toStringTag] = "URLPattern"; }; URLSearchParams.prototype, members = { constructor; size = accessor(get = "URLSearchParams.prototype.size.<get>"), attrs = enumerable | configurable; append, attrs = writable | enumerable | configurable; delete, attrs = writable | enumerable | configurable; get, attrs = writable | enumerable | configurable; getAll, attrs = writable | enumerable | configurable; has, attrs = writable | enumerable | configurable; set, attrs = writable | enumerable | configurable; sort, attrs = writable | enumerable | configurable; entries, attrs = writable | enumerable | configurable; forEach, attrs = writable | enumerable | configurable; keys, attrs = writable | enumerable | configurable; values, attrs = writable | enumerable | configurable; toString, attrs = writable | enumerable | configurable; ["@for:nodejs.util.inspect.custom"] = ref("URLSearchParams.prototype[\"@runtime:nodejs.util.inspect.custom\"]"); [Symbol.toStringTag] = "URLSearchParams"; [Symbol.iterator] = ref(URLSearchParams.prototype.entries); }; WeakMap.prototype, members = { constructor; delete; get; has; set; getOrInsert; getOrInsertComputed; [Symbol.toStringTag] = "WeakMap"; }; WeakRef.prototype, members = { constructor; deref; [Symbol.toStringTag] = "WeakRef"; }; WeakSet.prototype, members = { constructor; add; delete; has; [Symbol.toStringTag] = "WeakSet"; }; WebSocket.prototype, members = { constructor; close, attrs = writable | enumerable | configurable; send, attrs = writable | enumerable | configurable; readyState = accessor(get = "WebSocket.prototype.readyState.<get>"), attrs = enumerable | configurable; bufferedAmount = accessor(get = "WebSocket.prototype.bufferedAmount.<get>"), attrs = enumerable | configurable; url = accessor(get = "WebSocket.prototype.url.<get>"), attrs = enumerable | configurable; extensions = accessor(get = "WebSocket.prototype.extensions.<get>"), attrs = enumerable | configurable; protocol = accessor(get = "WebSocket.prototype.protocol.<get>"), attrs = enumerable | configurable; onopen = accessor(get = "WebSocket.prototype.onopen.<get>", set = "WebSocket.prototype.onopen.<set>"), attrs = enumerable | configurable; onerror = accessor(get = "WebSocket.prototype.onerror.<get>", set = "WebSocket.prototype.onerror.<set>"), attrs = enumerable | configurable; onclose = accessor(get = "WebSocket.prototype.onclose.<get>", set = "WebSocket.prototype.onclose.<set>"), attrs = enumerable | configurable; onmessage = accessor(get = "WebSocket.prototype.onmessage.<get>", set = "WebSocket.prototype.onmessage.<set>"), attrs = enumerable | configurable; binaryType = accessor(get = "WebSocket.prototype.binaryType.<get>", set = "WebSocket.prototype.binaryType.<set>"), attrs = enumerable | configurable; CONNECTING = 0.0, attrs = enumerable; OPEN = 1.0, attrs = enumerable; CLOSING = 2.0, attrs = enumerable; CLOSED = 3.0, attrs = enumerable; }; WritableStream.prototype, lock = own, members = { constructor; locked = accessor(get = "WritableStream.prototype.locked.<get>"), attrs = enumerable | configurable; abort, attrs = writable | enumerable | configurable; close, attrs = writable | enumerable | configurable; getWriter, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "WritableStream"; }; WritableStreamDefaultController.prototype, members = { constructor; signal = accessor(get = "WritableStreamDefaultController.prototype.signal.<get>"), attrs = enumerable | configurable; error, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "WritableStreamDefaultController"; }; WritableStreamDefaultWriter.prototype, lock = own, members = { constructor; closed = accessor(get = "WritableStreamDefaultWriter.prototype.closed.<get>"), attrs = enumerable | configurable; desiredSize = accessor(get = "WritableStreamDefaultWriter.prototype.desiredSize.<get>"), attrs = enumerable | configurable; ready = accessor(get = "WritableStreamDefaultWriter.prototype.ready.<get>"), attrs = enumerable | configurable; abort, attrs = writable | enumerable | configurable; close, attrs = writable | enumerable | configurable; releaseLock, attrs = writable | enumerable | configurable; write, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "WritableStreamDefaultWriter"; }; BigInt64Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 8.0; }; BigUint64Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 8.0; }; Float16Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 2.0; }; Float32Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 4.0; }; Float64Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 8.0; }; Int16Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 2.0; }; Int32Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 4.0; }; Int8Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 1.0; }; Uint16Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 2.0; }; Uint32Array.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 4.0; }; Uint8Array.prototype, extends = "%TypedArray%.prototype", lock = chain, members = { constructor; toBase64; toHex; setFromBase64; setFromHex; BYTES_PER_ELEMENT = 1.0; }; Uint8ClampedArray.prototype, extends = "%TypedArray%.prototype", members = { constructor; BYTES_PER_ELEMENT = 1.0; }; } };
        // The realm seals this family prototype before any program code
        // can reach it (`seal_realm`): it is born on the born-prototype
        // lineage, so that seal's mark mints no shape.
        if crate::object::builtin_proto::realm_seals_constructor_prototype(declaration) {
            // SAFETY: the keyless newborn, unexposed, in this no-move window.
            unsafe { crate::object::shapes::stamp_born_prototype_root(proto) };
        }
        proto
    };
    // SAFETY: a live newborn prototype (or null).
    let decl_fill = unsafe { crate::object::runtime_layouts::decl_fill_of(proto_obj) };
    if declaration.prototype_callable {
        // The declaration is immutable birth metadata, independent of the
        // public name/property. Publish the callable shape and header fact.
        unsafe {
            crate::object::shapes::publish_callable_object_kind(
                proto_obj,
                crate::object::shapes::ShapeObjectKind::CallableOrdinary,
            );
        }
    }
    install_builtin_constructor_statics(
        name,
        closure_ptr,
        (!proto_obj.is_null()).then(|| crate::value::js_nanbox_pointer(proto_obj as i64)),
    );
    // #11193: `C[Symbol.species]` getter returning `this`.
    if matches!(
        name,
        "Array" | "Map" | "Set" | "Promise" | "RegExp" | "ArrayBuffer" | "SharedArrayBuffer"
    ) {
        install_builtin_species_accessor(closure_ptr);
    }
    // Tests: throw out of this family's birth here, with the constructor's
    // statics installed and nothing published (`lazy_family_tests`).
    #[cfg(test)]
    unwind_in_birth_for_test(declaration, false);
    let ctor_value = crate::value::js_nanbox_pointer(closure_ptr as i64);
    // #4533: `Object.getPrototypeOf(TypeError) === Error`. The constructor's
    // `[[Prototype]]` is `Error` itself (not `Function.prototype`).
    if name == "Error" {
        if thread_realm {
            ERROR_CONSTRUCTOR_PTR.with(|cell| cell.set(closure_ptr as usize));
        }
        state.error_ctor_bits = Some(ctor_value.to_bits());
    } else if is_native_error_subclass_constructor(name) {
        if let Some(proto_bits) = state.error_ctor_bits {
            crate::closure::closure_set_static_prototype(closure_ptr as usize, proto_bits);
        }
    }
    if name == "Iterator" {
        crate::object::iterator_ctor::bind_constructor(proto_obj, ctor_value);
    } else if !proto_obj.is_null() {
        let ctor_key = crate::string::js_string_from_bytes(
            b"constructor".as_ptr(),
            "constructor".len() as u32,
        );
        if let Some(fill) = decl_fill {
            // R-DECL-FILL: `constructor` is the layout's first key.
            // SAFETY: position 0 of the newborn's own declared layout, once.
            unsafe {
                fill.fill(
                    crate::object::runtime_layouts::DECL_FILL_CONSTRUCTOR,
                    ctor_value,
                )
            };
        } else {
            super::super::define_builtin_data_property(
                proto_obj,
                ctor_key,
                ctor_value,
                "constructor".to_string(),
                super::super::PropertyAttrs::new(true, false, true),
            );
        }
        if is_web_fetch_constructor(name) {
            super::super::define_builtin_data_property(
                proto_obj,
                ctor_key,
                ctor_value,
                "constructor".to_string(),
                super::super::PropertyAttrs::new(true, false, true),
            );
        }
        if name == "Array" {
            let constructor_key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
            super::super::define_builtin_data_property(
                proto_obj,
                constructor_key,
                ctor_value,
                "constructor".to_string(),
                super::super::PropertyAttrs::new(true, false, true),
            );
        }
        if matches!(
            name,
            "Navigator"
                | "ReadableStreamDefaultController"
                | "ReadableStreamDefaultReader"
                | "ReadableByteStreamController"
                | "ReadableStreamBYOBReader"
                | "ReadableStreamBYOBRequest"
                | "WritableStreamDefaultController"
                | "WritableStreamDefaultWriter"
                | "TransformStreamDefaultController"
                | "TextEncoderStream"
                | "TextDecoderStream"
                | "CompressionStream"
                | "DecompressionStream"
        ) {
            let constructor_key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
            js_object_set_field_by_name(proto_obj, constructor_key, ctor_value);
        }
        // Populate well-known method properties on the prototype
        // (currently just `Array.prototype.slice`). Methods are
        // ClosureHeader-backed thunks that take their receiver as
        // `this` and dispatch to the corresponding native entry
        // point — works in tandem with `.call`/`.apply` since those
        // arms (#970) pass the explicit receiver when forwarding.
        if declaration.external {
            crate::external_family::birth(declaration.identity, proto_obj);
        }
        populate_builtin_prototype_methods(name, proto_obj);
        // A typed-array kind prototype's last fills (`BYTES_PER_ELEMENT`, the
        // Uint8 methods) come with the #2145 wiring below; it is established
        // there.
        if let Some(fill) = decl_fill.filter(|_| !is_typed_array_kind(name)) {
            // After the last fill, the chain node is set up once (one copy
            // of the chain image its layout carries). SAFETY: the filled
            // prototype, marked at birth, in this birth's no-move window.
            unsafe { fill.establish() };
        }
        crate::event_target_hook_slots::prototype_install_constructor_constants(
            name,
            closure_ptr.cast(),
        );
        if let Some(serial) = declaration.prototype_serial {
            // SAFETY: `proto_obj` is the live, just-populated prototype.
            unsafe {
                crate::object::proto_validity::assign_intrinsic_prototype_serial(
                    proto_obj as usize,
                    serial,
                );
                name_first_realm_prototype(proto_obj, serial);
            }
        }
        if let Some(serial) = declaration.named_serial {
            // SAFETY: `proto_obj` is the live intrinsic array; its holder
            // of named properties is the object the serial names.
            unsafe {
                let holder =
                    crate::array::array_property_bag(proto_obj as *const crate::array::ArrayHeader);
                if !holder.is_null() {
                    name_first_realm_prototype(holder, serial);
                }
            }
        }
        if let Some(serial) = declaration.sealed_serial {
            // SAFETY: as above; runtime layouts name it by this serial.
            unsafe { crate::object::builtin_proto::seal_runtime_prototype(proto_obj, serial) };
            // Its shadow bit is what a compiled DataView accessor reads
            // (`codegen_abi::INTRINSIC_DATA_VIEW_PROTO`); the thread realm's
            // only, as `data_view_prototype_unwritten` reads the thread realm.
            if thread_realm && serial == crate::closure::shape::INTRINSIC_SERIAL_DATA_VIEW_PROTOTYPE
            {
                crate::agent_ptrs::publish_intrinsic_proto(
                    crate::codegen_abi::INTRINSIC_DATA_VIEW_PROTO,
                    proto_obj,
                );
            }
        }
        // The thread realm only (R-V): a vm realm publishing its own here made
        // every later class value of the program link to the vm Function.prototype.
        if name == "Function" && thread_realm {
            crate::closure::shape::FUNCTION_PROTOTYPE_PTR
                .store(proto_obj as i64, std::sync::atomic::Ordering::Release);
        }
        install_error_prototype_data_properties(name, proto_obj);
        // ECMA-262 20.5.6.3: the [[Prototype]] of each NativeError prototype
        // object is %Error.prototype% (not %Object.prototype%). `Error` is
        // listed before its subclasses, so its prototype object is stashed
        // here and linked into each subclass prototype's chain. Without this
        // `Object.getPrototypeOf(TypeError.prototype) !== Error.prototype`
        // (test262 NativeErrors/*/prototype/proto.js).
        if name == "Error" {
            state.error_proto_bits =
                Some(crate::value::js_nanbox_pointer(proto_obj as i64).to_bits());
        } else if is_native_error_subclass_constructor(name) {
            if let Some(proto_bits) = state.error_proto_bits {
                super::super::prototype_chain::object_set_static_prototype(
                    proto_obj as usize,
                    proto_bits,
                );
            }
        }
        if super::super::native_module::is_worker_messaging_constructor(name) {
            crate::messaging_hook_slots::populate_messaging_prototype(name, proto_obj, ctor_value);
            if matches!(name, "BroadcastChannel" | "MessagePort") {
                crate::event_target_hook_slots::install_web_event_proto_methods(name, proto_obj);
            }
        }
        if declaration.lazy && thread_realm {
            link_interface_parent(name, closure_ptr, proto_obj);
        }
        if name == "Storage" {
            crate::web_storage::install_storage_prototype(proto_obj, ctor_value);
        }
        if matches!(name, "Crypto" | "CryptoKey" | "SubtleCrypto") {
            super::super::native_module::install_webcrypto_constructor_proto(proto_obj, ctor_value);
        }
        if name == "WebSocket" {
            websocket_global::install_constructor_shape(closure_ptr, proto_obj);
        }
        // #2145: link per-kind typed-array constructors into the
        // `%TypedArray%` chain. `Int8Array.__proto__ === %TypedArray%`
        // and `Object.getPrototypeOf(Int8Array.prototype) ===
        // %TypedArray%.prototype`. Both reads are resolved off this
        // wiring (closure static-prototype side-table for the ctor;
        // `OBJ_FLAG_TYPED_ARRAY_PROTO` + the cached
        // `TYPED_ARRAY_INTRINSIC_PROTO_PTR` for the per-kind proto).
        if !typed_array_intrinsic_ctor.is_null() && is_typed_array_kind(name) {
            // The thread's `Uint8Array` prototype (R-V: a `vm` realm's is
            // its own, never the agent's `%TypedArray%` capture).
            if name == "Uint8Array" && thread_realm {
                crate::closure::js_closure_set_capture_f64(
                    typed_array_intrinsic_ctor,
                    0,
                    crate::value::js_nanbox_pointer(proto_obj as i64),
                );
            }
            let intrinsic_bits =
                crate::value::js_nanbox_pointer(typed_array_intrinsic_ctor as i64).to_bits();
            crate::closure::closure_set_static_prototype(closure_ptr as usize, intrinsic_bits);
            unsafe {
                let gc = (proto_obj as *mut u8).sub(crate::gc::GC_HEADER_SIZE)
                    as *mut crate::gc::GcHeader;
                (*gc)._reserved |= crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO;
                // Charter step 3: a store-kind input.
                crate::object::shapes::store_kind::restamp_object_store_kind(
                    proto_obj as *mut crate::object::ObjectHeader,
                );
            }
            // Record the per-kind proto's `[[Prototype]]` as the shared
            // `%TypedArray%.prototype` so the ordinary property-get chain
            // walk (`resolve_inherited_field`) finds the inherited methods
            // (`map`, `filter`, `toString`, …) that no longer live on the
            // per-kind proto as own properties. `Object.getPrototypeOf`
            // already resolves via the flag above; this link drives value
            // reads like `Int8Array.prototype.map`.
            let intrinsic_proto =
                crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(Ordering::Acquire);
            // A kind prototype born on its declared layout is born linked to
            // `%TypedArray%.prototype` (its layout names it): a relink would
            // move it off the layout.
            if intrinsic_proto != 0 && decl_fill.is_none() {
                let proto_bits = crate::value::js_nanbox_pointer(intrinsic_proto).to_bits();
                super::super::prototype_chain::object_set_static_prototype(
                    proto_obj as usize,
                    proto_bits,
                );
            }
        }
        // #4140: per-kind `BYTES_PER_ELEMENT` own data property on BOTH the
        // constructor and its prototype, matching Node's descriptor
        // `{ value, writable:false, enumerable:false, configurable:false }`.
        // On the prototype it precedes `Uint8Array`'s base64/hex methods,
        // node's own-key order.
        // The bare `Uint8Array.BYTES_PER_ELEMENT` read folds at compile time
        // (#2902), but the reflective forms — `getOwnPropertyDescriptor`,
        // `hasOwnProperty`, and the chained `Float64Array.prototype
        // .BYTES_PER_ELEMENT` — resolve off these installed own properties.
        let ta_bytes_per_element = match name {
            "Int8Array" | "Uint8Array" | "Uint8ClampedArray" => Some(1.0),
            "Int16Array" | "Uint16Array" | "Float16Array" => Some(2.0),
            "Int32Array" | "Uint32Array" | "Float32Array" => Some(4.0),
            "Float64Array" | "BigInt64Array" | "BigUint64Array" => Some(8.0),
            _ => None,
        };
        if let Some(bytes) = ta_bytes_per_element {
            let bpe_attrs = super::super::PropertyAttrs::new(false, false, false);
            if let Some(fill) = decl_fill {
                // R-DECL-FILL: the kind layout declares it, read-only.
                // SAFETY: its declared position, once, in this birth's window.
                unsafe {
                    fill.fill(
                        crate::object::runtime_layouts::ta_kind_pos::BYTES_PER_ELEMENT,
                        bytes,
                    )
                };
            }
            let proto_target = if decl_fill.is_some() {
                None
            } else {
                Some(proto_obj)
            };
            for target in std::iter::once(closure_ptr as *mut ObjectHeader).chain(proto_target) {
                let bpe_key = crate::string::js_string_from_bytes(
                    b"BYTES_PER_ELEMENT".as_ptr(),
                    b"BYTES_PER_ELEMENT".len() as u32,
                );
                super::super::define_builtin_data_property(
                    target,
                    bpe_key,
                    bytes,
                    "BYTES_PER_ELEMENT".to_string(),
                    bpe_attrs,
                );
            }
        }
        // #6674: the TC39 base64/hex conversion methods
        // (`toBase64`/`toHex`/`setFromBase64`/`setFromHex`) are Uint8Array-ONLY
        // (they don't exist on other typed arrays), so install them as own
        // methods on the `Uint8Array` per-kind prototype — not the shared
        // `%TypedArray%.prototype` intrinsic. This materializes the value read
        // `typeof Uint8Array.prototype.toBase64 === "function"`; the static
        // factories `fromBase64`/`fromHex` are installed on the constructor by
        // `install_builtin_constructor_statics`.
        if name == "Uint8Array" {
            super::super::typed_array_proto_thunks::install_uint8array_base64_hex_proto_methods(
                proto_obj, decl_fill,
            );
        }
        if let Some(fill) = decl_fill.filter(|_| is_typed_array_kind(name)) {
            // After a kind prototype's last fill: its chain node, once.
            // SAFETY: the filled prototype, marked at birth, no-move window.
            unsafe { fill.establish() };
        }
        if name != "Array" {
            // Its own keys are in: return the room it did not use.
            // SAFETY: fresh, unexposed, under this bootstrap's no-move scope.
            unsafe { super::proto_room::fit_builtin_prototype(proto_obj) };
        }
        finish_builtin_prototype(declaration, proto_obj);
        if crate::byte_cell_support::kind_for_name(name).is_some() {
            // `SpeciesConstructor(ta, %Kind%)` reads `constructor` here and
            // `@@species` through the constructor's own keys: sealed, a
            // program write to either marks it, and an unmarked pair proves
            // the default species (`typedarray::species::default_certain`).
            // SAFETY: the live, just-populated prototype and constructor.
            unsafe {
                crate::object::builtin_proto::seal_runtime_object(proto_obj);
                crate::object::builtin_proto::seal_runtime_object(crate::closure::props::bag_of(
                    closure_ptr as usize,
                ));
            }
        }
        // DEC 250: locked where the prototype's realm row declares it; every
        // other one keeps the program's member, as in node.
        if let Some(lock) = declaration.lock {
            // SAFETY: the live, fully populated prototype, no-move window.
            unsafe { crate::object::builtin_proto::lock_builtin_prototype(proto_obj, lock) };
        }
    }
    // The realm's [[Intrinsics]] entry for this family: the constructor
    // and what its instances inherit from, whatever `globalThis.<name>`
    // later holds.
    let ctor = JSValue::from_bits(ctor_value.to_bits());
    if !thread_realm {
        return ctor_value;
    }
    // Tests: throw out of the birth at its last step before publication.
    #[cfg(test)]
    unwind_in_birth_for_test(declaration, true);
    crate::array::note_realm_intrinsic(
        declaration.identity,
        proto_obj as usize,
        if ctor.is_pointer() {
            ctor.as_pointer::<u8>() as usize
        } else {
            0
        },
    );
    ctor_value
}

crate::perry_thread_local! {
    /// The lazy families this thread is birthing (bit `identity`; a birth
    /// can birth another, `TypeError` births `Error`): a member install that
    /// reaches its own family's prototype reads 0, as during realm setup,
    /// instead of asking for the birth again.
    static BIRTHING: std::cell::Cell<u128> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
std::thread_local! {
    /// Tests: the identity (non-zero) whose next birth unwinds out of
    /// `birth_family` before anything is published.
    pub(super) static UNWIND_IN_BIRTH_FOR_TEST: std::cell::Cell<u8> =
        const { std::cell::Cell::new(0) };
    /// Tests: that birth throws at its last step before publication
    /// (`note_realm_intrinsic`) instead of after the constructor's statics.
    pub(super) static UNWIND_LATE_FOR_TEST: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Tests: that birth throws a young object `{ tag: 42 }` instead of 1.5,
    /// and a moving minor runs where the closing window's owed collection
    /// runs, before the value is thrown on.
    pub(super) static UNWIND_THROWS_OBJECT_FOR_TEST: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Tests: the bits of the object that birth threw.
    pub(super) static UNWIND_THROWN_BITS_FOR_TEST: std::cell::Cell<u64> =
        const { std::cell::Cell::new(0) };
}

/// Tests: throw out of `declaration`'s birth at the `late` or the early point
/// when [`UNWIND_IN_BIRTH_FOR_TEST`] names it.
#[cfg(test)]
fn unwind_in_birth_for_test(declaration: &BuiltinConstructorDeclaration, late: bool) {
    let id = declaration.identity as u8;
    if id == 0
        || UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.get()) != id
        || UNWIND_LATE_FOR_TEST.with(|c| c.get()) != late
    {
        return;
    }
    UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.set(0));
    UNWIND_LATE_FOR_TEST.with(|c| c.set(false));
    if UNWIND_THROWS_OBJECT_FOR_TEST.with(|c| c.get()) {
        // Inside the birth's no-move window: nothing moves until it closes.
        let obj = crate::object::js_object_alloc(0, 1);
        let key = crate::string::js_string_from_bytes(b"tag".as_ptr(), 3);
        crate::object::js_object_set_field_by_name(obj, key, 42.0);
        let value = crate::value::js_nanbox_pointer(obj as i64);
        UNWIND_THROWN_BITS_FOR_TEST.with(|c| c.set(value.to_bits()));
        crate::exception::test_throw(value);
    }
    crate::exception::test_throw(1.5);
}

/// Birth the `lazy` family `identity` (`BuiltinConstructorDeclaration::lazy`)
/// in this thread's realm: everything realm setup did not do, by the same
/// `birth_family` as an eager family, so the members are in declaration
/// order whatever observation came first. Entered only from
/// `array::realm_intrinsic_addr`, when the family's intrinsic prototype is
/// still 0 after the realm exists. No-op while the realm has not bound the
/// constructor yet (realm setup itself).
#[cold]
#[inline(never)]
/// The thread realm's unborn `lazy` constructor `closure_ptr`, bound as
/// realm setup binds it: the realm's [[Intrinsics]] entry holds it (prototype
/// half 0) until `birth_lazy_family` births the rest. Run under the caller's
/// no-move window (the entry is the root; `closure_ptr` is held raw).
fn bind_lazy_constructor(
    declaration: &BuiltinConstructorDeclaration,
    closure_ptr: *mut crate::closure::ClosureHeader,
) {
    let name = declaration.name;
    crate::array::note_realm_intrinsic(declaration.identity, 0, closure_ptr as usize);
    // Its declared statics are own keys its base Function shape does
    // not list, and an interface child's parent constructor (a native
    // error's `Error`) is linked only in its birth:
    // FunctionDictionary, so no read site proves one of those keys
    // absent (the read reaches the bag and births the family).
    let inherits_constructor = INTERFACE_PARENTS
        .iter()
        .any(|&(child, _, inherits)| inherits && child == name)
        || is_native_error_subclass_constructor(name);
    if !declaration.statics.is_empty() || inherits_constructor {
        unsafe { crate::closure::shape::closure_become_dictionary(closure_ptr.cast()) };
    }
}

/// Can `declaration`'s family be born while this thread has no realm global?
/// A `lazy` family whose birth reads nothing of that global: not one whose
/// members come from outside (`external`), not a phase-B family (its phase
/// is the complete realm), not `Number` (it aliases the global
/// `parseFloat`/`parseInt`), and not an interface child (it links to its
/// parent's constructor as the global bound it). `Array` and the typed-array
/// kinds qualify: `%TypedArray%.prototype.toString` is aliased from the
/// realm's `%Array.prototype%` entry, never through the global.
fn born_without_realm_global(declaration: &BuiltinConstructorDeclaration) -> bool {
    let name = declaration.name;
    declaration.lazy
        && !declaration.external
        && !declaration.phase_b
        && name != "Number"
        && !INTERFACE_PARENTS.iter().any(|&(child, _, _)| child == name)
}

/// A family with its own birth point, born for an intrinsic read that comes
/// before this thread's realm global exists, instead of all of realm phase A:
/// `%Function%` (`ensure_function_intrinsics`) and every lazy family whose
/// birth needs nothing of the global ([`born_without_realm_global`]; the
/// first regex literal births `%RegExp%` alone). Its constructor is bound as
/// setup binds it ([`bind_lazy_constructor`]) and [`birth_lazy_family`] births
/// the rest; the realm global, when it is built, adopts the constructor
/// (`populate_rows`). False for any other family: the caller builds the realm.
pub(crate) fn birth_without_realm_global(
    identity: crate::object::BuiltinConstructorIdentity,
) -> bool {
    if bind_without_realm_global(identity) == 0 {
        return false;
    }
    if identity.declaration().name != "Function" {
        birth_lazy_family(identity);
    }
    true
}

/// The constructor half of [`birth_without_realm_global`]: the family's
/// constructor bound as realm phase A binds it, and nothing else (the rest
/// is born at the first ask for its prototype, as after phase A). Its
/// address, or 0 for a family without its own birth point. The answer of a
/// compiled read of the family's global before the realm global exists
/// (`js_global_unbuilt_get`); the global, when built, adopts it.
pub(crate) fn bind_without_realm_global(
    identity: crate::object::BuiltinConstructorIdentity,
) -> usize {
    let declaration = identity.declaration();
    if declaration.name == "Function" {
        let _ = super::function_intrinsic::ensure_function_intrinsics();
        return crate::array::intrinsic_constructor_addr_if_bound(identity);
    }
    if !born_without_realm_global(declaration) {
        return 0;
    }
    // As for %Object% and %Function%: this birth can precede js_gc_init.
    crate::gc::ensure_gc_initialized();
    // The [[Prototype]] of its constructor and of its prototype, born first.
    let _ = super::function_intrinsic::ensure_function_intrinsics();
    if crate::array::intrinsic_constructor_addr_if_bound(identity) == 0 {
        let _no_move = crate::gc::GcSuppressScope::new();
        let _realm = crate::snap_census::realm_build();
        crate::object::own_override::as_builtin_definition(|| {
            let ctor = super::super::global_this_tables::alloc_builtin_constructor(identity);
            if !ctor.is_null() {
                bind_lazy_constructor(declaration, ctor);
            }
        });
    }
    crate::array::intrinsic_constructor_addr_if_bound(identity)
}

/// A namespace a compiled read of its global births before the realm global
/// exists: a phase-A namespace object the realm builds itself (`Math`,
/// `JSON`, `Reflect`), not a node module's namespace (`console`, `process`,
/// installed by the read's own installer) and not a phase-B one. Built as
/// the population builds it and noted in the realm's namespace cell (a GC
/// root); the global, when built, adopts it. Its address, or 0.
pub(crate) fn namespace_without_realm_global(name: &str) -> usize {
    const IN_REST: u64 = super::phase_rows::rest_mask(GLOBAL_THIS_BUILTIN_NAMESPACES);
    let Some(index) = GLOBAL_THIS_BUILTIN_NAMESPACES
        .iter()
        .position(|n| *n == name)
    else {
        return 0;
    };
    if IN_REST & (1 << index) != 0 {
        return 0;
    }
    let existing = crate::array::realm_namespace_value(name);
    if JSValue::from_bits(existing.to_bits()).is_pointer() {
        return (existing.to_bits() & crate::value::POINTER_MASK) as usize;
    }
    let Some(create) = realm_built_namespace(name) else {
        return 0;
    };
    crate::gc::ensure_gc_initialized();
    let _ = super::function_intrinsic::ensure_function_intrinsics();
    {
        let _no_move = crate::gc::GcSuppressScope::new();
        let _realm = crate::snap_census::realm_build();
        let _thread_realm = crate::array::RealmBirthScope::enter(true);
        let ns = crate::object::own_override::as_builtin_definition(create);
        if !ns.is_null() {
            crate::array::note_realm_namespace(name, ns as usize);
        }
    }
    // Read back from the cell: the collection the closed window owes may
    // have moved it.
    let born = crate::array::realm_namespace_value(name);
    if JSValue::from_bits(born.to_bits()).is_pointer() {
        (born.to_bits() & crate::value::POINTER_MASK) as usize
    } else {
        0
    }
}

/// The realm's own builder of the namespace `name` (the population's
/// branch), `None` for a namespace whose value is not the realm's object.
fn realm_built_namespace(name: &str) -> Option<fn() -> *mut ObjectHeader> {
    match name {
        "Math" => Some(super::web_hooks::math_namespace),
        "JSON" => Some(super::web_hooks::json_namespace),
        "Reflect" => Some(super::web_hooks::reflect_namespace),
        _ => None,
    }
}

pub(crate) fn birth_lazy_family(identity: crate::object::BuiltinConstructorIdentity) {
    let declaration = identity.declaration();
    debug_assert!(declaration.lazy && !matches!(declaration.name, "Object" | "Function"));
    let ctor = crate::array::intrinsic_constructor_addr_if_bound(identity);
    if ctor == 0 || crate::array::intrinsic_prototype_addr_if_bound(identity) != 0 {
        return;
    }
    // A member install that reaches its own family's prototype (a symbol
    // install walks the chain) sees it unbuilt, as at realm setup.
    let bit = 1u128 << (identity as u8);
    if BIRTHING.with(|c| c.get()) & bit != 0 {
        return;
    }
    // A throw out of the birth lands in `birth_lazy_family_trapped`, whose
    // guards then close normally (the throw transport runs no Rust
    // cleanups); its value, rooted here across the collection the closing
    // window owes, is thrown on from this frame.
    let thrown = crate::gc::RuntimeHandleScope::new();
    let value = thrown.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    if birth_lazy_family_trapped(identity, declaration, ctor, bit, &|v| {
        value.set_nanbox_f64(v)
    }) {
        // Tests: the collection the closed window owes, made a moving minor.
        #[cfg(test)]
        if UNWIND_THROWS_OBJECT_FOR_TEST.with(|c| c.replace(false)) {
            let _ = crate::gc::gc_collect_minor();
        }
        crate::exception::rethrow_caught(crate::exception::throw_leaf::Caught::mint(
            value.get_nanbox_f64(),
        ));
    }
}

/// The body of [`birth_lazy_family`]: true when the birth threw (the value
/// went to `thrown`), with every guard of the birth closed.
#[inline(never)]
fn birth_lazy_family_trapped(
    identity: crate::object::BuiltinConstructorIdentity,
    declaration: &'static BuiltinConstructorDeclaration,
    ctor: usize,
    bit: u128,
    thrown: &dyn Fn(f64),
) -> bool {
    // Dropped in reverse: the birthing bit clears first, then the census
    // scope closes, then the no-move window, so the collection it owes runs
    // after the family is published and outside the census job.
    let _no_move = crate::gc::GcSuppressScope::new();
    // The same work whichever init asks first: the runtime's (SNAP §2.10.20).
    let _realm = crate::snap_census::realm_build();
    let mut birthing = Birthing::enter(identity, declaration, bit);
    // The realm that bound the constructor: the thread's own realm global,
    // never the host's `globalThis` (a birth there would be another realm's
    // under R-V and record nothing: born again at every observation).
    let global = fetch_globals::thread_realm_global();
    // Null only for a family born before its realm global
    // (`birth_without_realm_global`), whose birth reads none of it.
    debug_assert!(
        !global.is_null() || born_without_realm_global(declaration),
        "a bound constructor without its realm"
    );
    let mut state = FamilyBirthState::of_bound_realm();
    // Outside the trap, so that they close on a throw too: the builtin
    // definition flag and the birth's realm (`birth_family` enters its own).
    let _thread_realm = crate::array::RealmBirthScope::enter(true);
    let born = super::super::own_override::as_builtin_definition(|| {
        crate::exception::catch_js_throw(|| {
            birth_family(
                declaration,
                ctor as *mut crate::closure::ClosureHeader,
                true,
                &mut state,
            );
            // The rest of a complete birth, once (R-BIRTH-COMPLETE): the
            // family's memo row, `%TypedArray%.prototype.toString` (Array's),
            // the seal and the agent slot. Nothing after setup walks all
            // families. Inside the trap: none of these is expected to throw,
            // but a throw here closes every guard as one out of
            // `birth_family` does, and the family, published, stays born.
            let proto = crate::array::intrinsic_prototype_addr_if_bound(identity);
            crate::array::note_prototype_addr_row(identity, proto);
            if declaration.name == "Array" {
                alias_typed_array_proto_to_string();
            }
            if declaration.name == "Number" {
                alias_number_statics_at_birth();
            }
            if declaration.realm_seals_prototype {
                crate::object::builtin_proto::seal_realm_family_of(declaration);
            }
            if declaration.realm_seals_namespace {
                // Its constructor is a builtin namespace (`Array`, `Number`,
                // ...): the member holder its birth filled is sealed with it.
                super::super::builtin_namespace::seal_namespace_value(
                    declaration.name,
                    crate::value::js_nanbox_pointer(ctor as i64).to_bits(),
                );
            }
        })
    });
    if let Err(value) = born {
        thrown(value);
        return true;
    }
    birthing.completed = true;
    false
}

/// One family's birth in progress on this thread: its `BIRTHING` bit, cleared
/// on every exit. A birth that unwinds (a throw out of `birth_family`, which
/// lands in [`birth_lazy_family_trapped`], or a panic in a build that
/// unwinds) does not leave the family reading prototype 0 forever:
/// the bit clears, and what the birth noted before it published the
/// prototype is forgotten ([`crate::array::forget_unpublished_birth`]: its
/// declared layout, Array's values, the identity words it named first), so
/// the next ask births the family again. That birth re-installs the
/// constructor's own properties over the half-installed bag: each builtin
/// define replaces the value of a key already present in place (the order
/// is the declaration's either way, and `prototype` names the new
/// prototype), so the family is a clean birth's. An unwind after the
/// prototype is published keeps the family born.
struct Birthing {
    identity: crate::object::BuiltinConstructorIdentity,
    bit: u128,
    completed: bool,
    /// The family's reserved serials (`prototype_serial`, `named_serial`)
    /// whose identity word was unwritten when the birth began, 0 for none:
    /// the words this birth names first (`name_first_realm_prototype`). An
    /// unwound birth unwrites them, so the next birth names its own
    /// prototype; a word another realm wrote first is left alone.
    unwritten_serials: [u64; 2],
}

impl Birthing {
    fn enter(
        identity: crate::object::BuiltinConstructorIdentity,
        declaration: &BuiltinConstructorDeclaration,
        bit: u128,
    ) -> Self {
        let unwritten = |serial: Option<u64>| {
            serial
                .filter(|&serial| crate::object::shapes::identity_prototype_word(serial) == 0)
                .unwrap_or(0)
        };
        BIRTHING.with(|c| c.set(c.get() | bit));
        Birthing {
            identity,
            bit,
            completed: false,
            unwritten_serials: [
                unwritten(declaration.prototype_serial),
                unwritten(declaration.named_serial),
            ],
        }
    }
}

impl Drop for Birthing {
    fn drop(&mut self) {
        BIRTHING.with(|c| c.set(c.get() & !self.bit));
        if !self.completed {
            crate::array::forget_unpublished_birth(self.identity, &self.unwritten_serials);
        }
    }
}

/// Is `ptr` its realm's still unborn `lazy` constructor? Allocates nothing.
///
/// # Safety
/// `ptr` is a proven, live closure cell.
#[inline(always)]
pub(crate) unsafe fn family_is_unborn(ptr: usize) -> bool {
    let word = (*(ptr as *const crate::closure::ClosureHeader)).capture_count;
    word & crate::codegen_abi::CLOSURE_CONSTRUCT_MASK != 0
        && unborn_lazy_identity(ptr, word).is_some()
}

/// Birth the family of the closure at `ptr` when `ptr` is its realm's still
/// unborn `lazy` constructor (which has no own property bag until then);
/// true when it did. Every path that needs that constructor's own keys asks
/// this first (`closure::props::born_bag_of`); only the presence of a
/// declared static answers without it.
///
/// # Safety
/// `ptr` is a proven, live closure cell.
#[inline(always)]
pub(crate) unsafe fn birth_unborn_family_of(ptr: usize) -> bool {
    let word = (*(ptr as *const crate::closure::ClosureHeader)).capture_count;
    word & crate::codegen_abi::CLOSURE_CONSTRUCT_MASK != 0 && birth_unborn_family_slow(ptr, word)
}

#[cold]
#[inline(never)]
fn birth_unborn_family_slow(ptr: usize, word: u32) -> bool {
    unborn_lazy_identity(ptr, word)
        .is_some_and(|identity| crate::array::intrinsic_prototype_addr(identity) != 0)
}

/// Is the closure at `ptr` this realm's constructor of a lazy family that is
/// not born yet? Never births.
///
/// # Safety
/// `ptr` is a proven, live closure cell.
pub(crate) unsafe fn is_unborn_lazy_constructor(ptr: usize) -> bool {
    let word = (*(ptr as *const crate::closure::ClosureHeader)).capture_count;
    word & crate::codegen_abi::CLOSURE_CONSTRUCT_MASK != 0
        && unborn_lazy_identity(ptr, word).is_some()
}

/// The declared static keys of the closure at `ptr` while it is its realm's
/// still unborn `lazy` constructor (`BuiltinConstructorDeclaration::statics`),
/// else none. Their presence answers without a birth (the birth installs
/// each); every other own-key question births the family
/// ([`birth_unborn_family_of`]).
///
/// # Safety
/// `ptr` is a proven, live closure cell.
#[cold]
#[inline(never)]
pub(crate) unsafe fn unborn_declared_statics_of(ptr: usize) -> &'static [&'static str] {
    let word = (*(ptr as *const crate::closure::ClosureHeader)).capture_count;
    if word & crate::codegen_abi::CLOSURE_CONSTRUCT_MASK == 0 {
        return &[];
    }
    unborn_lazy_identity(ptr, word).map_or(&[], |identity| identity.declaration().statics)
}

/// The identity of the closure at `ptr` (header word `word`) while it is its
/// realm's still unborn `lazy` constructor, outside that family's own birth.
fn unborn_lazy_identity(
    ptr: usize,
    word: u32,
) -> Option<crate::object::BuiltinConstructorIdentity> {
    let identity = crate::object::BuiltinConstructorIdentity::from_header(word)?;
    (identity.declaration().lazy
        && BIRTHING.with(|c| c.get()) & (1u128 << (identity as u8)) == 0
        && crate::array::intrinsic_prototype_addr_if_bound(identity) == 0
        && crate::array::intrinsic_constructor_addr_if_bound(identity) == ptr)
        .then_some(identity)
}

// Inlined into its callers (the population's two copies, and `%TypedArray%`'s
// late build), as it was when the population was its only caller.
#[inline(always)]
pub(super) fn alias_typed_array_proto_to_string() {
    let ta_proto_addr = crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(Ordering::Acquire);
    if ta_proto_addr == 0 {
        return;
    }
    // Born on its declared layout, its `toString` slot was filled at birth
    // with the realm's %Array.prototype.toString%
    // (`typed_array::ensure_typed_array_intrinsic`), and it is sealed: a store
    // now would be a write after the seal.
    // SAFETY: the live intrinsic (a scanned root).
    if unsafe {
        crate::object::builtin_proto::runtime_object_sealed(ta_proto_addr as *const ObjectHeader)
    } {
        return;
    }
    // #6982: `js_string_from_bytes` allocates, so every pointer held across the
    // lookups below can be relocated by an evacuating minor. Root them and read
    // back through the handles. `TYPED_ARRAY_INTRINSIC_PROTO_PTR` is itself a
    // scanned root, but the local copy taken above is not.
    let scope = crate::gc::RuntimeHandleScope::new();
    let ta_proto_handle = scope.root_raw_mut_ptr(ta_proto_addr as *mut ObjectHeader);

    // %Array.prototype%, from the realm's entry (never `globalThis.Array`,
    // which the program may have replaced by the time Array is born). An
    // unborn Array aliases in its own birth (`birth_lazy_family`).
    let arr_proto_ptr = crate::array::intrinsic_prototype_addr_if_bound(
        crate::object::BuiltinConstructorIdentity::Array,
    ) as *mut ObjectHeader;
    if arr_proto_ptr.is_null() {
        return;
    }
    let arr_proto_handle = scope.root_raw_mut_ptr(arr_proto_ptr);

    let ts_key = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
    let to_string_fn = arr_proto_handle.with_mut_ptr(|p| js_object_get_field_by_name(p, ts_key));
    if to_string_fn.bits() == crate::value::TAG_UNDEFINED {
        return;
    }
    let to_string_handle = scope.root_nanbox_u64(to_string_fn.bits());

    let ts_key2 = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
    ta_proto_handle.with_mut_ptr(|p| {
        super::super::define_builtin_data_property(
            p,
            ts_key2,
            f64::from_bits(to_string_handle.get_nanbox_u64()),
            "toString".to_string(),
            super::super::PropertyAttrs::new(true, false, true),
        )
    });
}

/// A just-born `Number` of this thread's realm: its `parseFloat` and
/// `parseInt` statics are the realm's %parseFloat% / %parseInt% (from their
/// [[Intrinsics]] cells, never the writable global bindings).
fn alias_number_statics_at_birth() {
    let ctor = crate::array::intrinsic_constructor_addr_if_bound(
        crate::object::BuiltinConstructorIdentity::Number,
    );
    if ctor == 0 {
        return;
    }
    for name in ["parseFloat", "parseInt"] {
        let function = crate::array::realm_function_value(name);
        if !JSValue::from_bits(function.to_bits()).is_pointer() {
            continue;
        }
        let key = super::global_name_key(name);
        js_object_set_field_by_name(ctor as *mut ObjectHeader, key, function);
        super::super::set_builtin_property_attrs(
            ctor,
            name.to_string(),
            super::super::PropertyAttrs::new(true, false, true),
        );
    }
}

/// Re-point a `Number.<name>` static at the global function of the same name so
/// the two are the identical object (`Number.parseFloat === parseFloat`). Both
/// the global helper and the `Number` constructor are already installed on the
/// `singleton` by the time this runs. No-op if either lookup fails.
fn alias_number_static_to_global_function(singleton_at_entry: *mut ObjectHeader, name: &str) {
    if super::fetch_globals::is_thread_realm_global(singleton_at_entry)
        && crate::array::intrinsic_prototype_addr_if_bound(
            crate::object::BuiltinConstructorIdentity::Number,
        ) == 0
    {
        // Number is unborn: its birth aliases (`alias_number_statics_at_birth`).
        return;
    }
    // #6982: same window as `populate_global_this_builtins` — every
    // `js_string_from_bytes` here can trigger an evacuating minor that relocates
    // `singleton`, the resolved global function and the `Number` constructor.
    // Root each across the allocations and re-read through the handles.
    let scope = crate::gc::RuntimeHandleScope::new();
    let singleton_handle = scope.root_raw_mut_ptr(singleton_at_entry);
    let singleton = || singleton_handle.get_raw_mut_ptr::<ObjectHeader>();

    let global_key = super::global_name_key(name);
    let global_fn = js_object_get_field_by_name(singleton(), global_key);
    if (global_fn.bits() >> 48) != 0x7FFD {
        return;
    }
    let global_fn_handle = scope.root_nanbox_u64(global_fn.bits());

    let number_key = crate::string::js_string_from_bytes(b"Number".as_ptr(), 6);
    let number_ctor = js_object_get_field_by_name(singleton(), number_key);
    if (number_ctor.bits() >> 48) != 0x7FFD {
        return;
    }
    let ctor_ptr = (number_ctor.bits() & crate::value::POINTER_MASK) as *mut ObjectHeader;
    if ctor_ptr.is_null() {
        return;
    }
    let ctor_handle = scope.root_raw_mut_ptr(ctor_ptr);
    let static_key = super::global_name_key(name);
    let ctor_ptr = ctor_handle.get_raw_mut_ptr::<ObjectHeader>();
    js_object_set_field_by_name(
        ctor_ptr,
        static_key,
        f64::from_bits(global_fn_handle.get_nanbox_u64()),
    );
    super::super::set_builtin_property_attrs(
        ctor_handle.get_raw_mut_ptr::<ObjectHeader>() as usize,
        name.to_string(),
        super::super::PropertyAttrs::new(true, false, true),
    );
}
crate::perry_thread_local! {
    /// Raw address of THIS thread's `Error` constructor closure, captured at
    /// install. Read by `error::error_prepare_stack_trace_override` so
    /// `captureStackTrace` / `error.stack` can honor a user-set
    /// `Error.prepareStackTrace`. Thread-local, not a process-global: each
    /// `perry/thread` agent has its own arena + realm, and an `Error`
    /// constructor / `prepareStackTrace` from another thread's arena can be a
    /// foreign or freed pointer — the same reason `globalThis` is per-thread.
    ///
    /// **This is a GC root, and must stay one (#7231).** The address is a RAW
    /// `*mut ClosureHeader` from `js_closure_alloc` — a nursery allocation.
    /// The canonical `Error` closure is also a field of `globalThis`, so the
    /// structural trace keeps it alive and rewrites THAT reference; this
    /// duplicate lives outside the object graph, so an evacuating collection
    /// leaves it naming from-space and `error_prepare_stack_trace_override`
    /// then reads `prepareStackTrace` off an abandoned closure. Rooted by
    /// `scan_error_constructor_root_mut`.
    pub(crate) static ERROR_CONSTRUCTOR_PTR: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Root + rewrite the raw `Error` constructor address.
pub(crate) fn scan_error_constructor_root_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    ERROR_CONSTRUCTOR_PTR.with(|cell| {
        let mut addr = cell.get();
        if addr != 0 && visitor.visit_usize_slot(&mut addr) {
            cell.set(addr);
        }
    });
}

/// The default `Error.prepareStackTrace` thunk's address — used to tell a
/// user override apart from Perry's built-in default.
pub(crate) fn default_prepare_stack_trace_func_ptr() -> usize {
    global_this_error_prepare_stack_trace_thunk as *const u8 as usize
}

// =====================================================================
// #2889: static methods on rebound global built-in constructor values.
//
// `const O = Object; O.keys(x)` reads `keys` off the `Object` constructor
// closure's dynamic-prop side table, then calls it. Pre-fix nothing was
// installed there, so the read returned `undefined`. These thunks delegate
// to the same runtime helpers the direct `Object.keys(x)` lowering uses.
// =====================================================================

/// Give the agent's first realm's builtin prototype `proto` its reserved
/// intrinsic `serial` and write the serial's identity word, which names it
/// for the agent's life (`builtin_proto::name_runtime_prototype`, the
/// encoding of runtime prototype families): the unknown-receiver probe reaches
/// `%Function.prototype%` and `%Array.prototype%`'s holder through it, as the
/// slow reads reach the first realm's intrinsics (`array::prototype_addr`).
///
/// # Safety
/// `proto` is a live ordinary object whose serial is 0 or `serial`.
unsafe fn name_first_realm_prototype(proto: *mut ObjectHeader, serial: u64) {
    if crate::object::shapes::identity_word_slot(serial).is_some_and(|slot| *slot != 0) {
        return;
    }
    crate::object::proto_validity::assign_intrinsic_prototype_serial(proto as usize, serial);
    let _ = crate::object::builtin_proto::name_runtime_prototype(proto, serial);
}
