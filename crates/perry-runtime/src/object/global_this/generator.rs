use super::*;

#[cfg(test)]
pub(crate) fn append_async_function_root_snapshot(roots: &mut Vec<(&'static str, usize, u64)>) {
    for (name, slot) in [
        (
            "ASYNC_FUNCTION_INTRINSIC_PTR",
            crate::object::ASYNC_FUNCTION_INTRINSIC_PTR.erase(),
        ),
        (
            "ASYNC_FUNCTION_INTRINSIC_PROTO_PTR",
            crate::object::ASYNC_FUNCTION_INTRINSIC_PROTO_PTR.erase(),
        ),
    ] {
        roots.push((
            name,
            slot.test_slot_addr(),
            slot.load(Ordering::Acquire) as u64,
        ));
    }
}

/// Distinguishes plain vs async generator closures for the intrinsic-tower
/// lookups.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GeneratorKind {
    Sync,
    Async,
}

impl GeneratorKind {
    fn proto_kind(self) -> crate::closure::shape::FunctionProtoKind {
        match self {
            GeneratorKind::Sync => crate::closure::shape::FunctionProtoKind::Generator,
            GeneratorKind::Async => crate::closure::shape::FunctionProtoKind::AsyncGenerator,
        }
    }
}

/// The tower of the (plain | async) generator kind.
#[inline]
pub(crate) fn ensure_generator_kind_tower(is_async: bool) {
    ensure_function_kind_tower(if is_async {
        crate::closure::shape::FunctionProtoKind::AsyncGenerator
    } else {
        crate::closure::shape::FunctionProtoKind::Generator
    });
}

/// Classify a `GC_TYPE_CLOSURE` pointer as a (plain | async) generator
/// function, or `None` for any other closure. An async generator's info may
/// carry both FN_GENERATOR and FN_ASYNC (the lowering carries `is_async &&
/// is_generator`), so FN_ASYNC_GENERATOR disambiguates the two.
fn closure_generator_kind(closure_ptr: usize) -> Option<GeneratorKind> {
    let closure = closure_ptr as *const crate::closure::ClosureHeader;
    let info = crate::closure::closure_info(closure)?;
    // An async generator's info may carry FN_GENERATOR as well (it shares the
    // sync generator's `{next,return,throw}` lowering), so check
    // FN_ASYNC_GENERATOR first — it is the only flag that disambiguates the two.
    if crate::closure::info_has(info, crate::closure::FN_ASYNC_GENERATOR) {
        Some(GeneratorKind::Async)
    } else if crate::closure::info_has(info, crate::closure::FN_GENERATOR) {
        Some(GeneratorKind::Sync)
    } else {
        None
    }
}

/// Plain async closures have their own hidden `%AsyncFunction%` intrinsic
/// tower. Async generators are intentionally excluded: they use the separate
/// async-generator tower classified above.
fn is_plain_async_function(closure_ptr: usize) -> bool {
    let closure = closure_ptr as *const crate::closure::ClosureHeader;
    crate::closure::closure_info(closure).is_some_and(|info| {
        crate::closure::info_has(info, crate::closure::FN_ASYNC)
            && !crate::closure::info_has(info, crate::closure::FN_GENERATOR)
            && !crate::closure::info_has(info, crate::closure::FN_ASYNC_GENERATOR)
    })
}

fn intrinsic_pointer_value(slot: i64) -> Option<f64> {
    if slot != 0 {
        Some(crate::value::js_nanbox_pointer(slot))
    } else {
        None
    }
}

/// `Object.getPrototypeOf(g)` for a generator-function closure `g` →
/// `%Generator%` / `%AsyncGenerator%` (a.k.a. `<Ctor>.prototype`). Returns
/// `None` for non-generator closures so the caller keeps its existing
/// `closure_static_prototype` / null resolution. (#3664)
pub(crate) fn generator_function_proto_of(closure_ptr: usize) -> Option<f64> {
    #[cfg(feature = "native-host-objects")]
    {
        // A native-host realm owns its own %AsyncFunction.prototype% /
        // %GeneratorFunction.prototype% / %AsyncGeneratorFunction.prototype%
        // (families 39..41), parented to that realm's %Function.prototype%.
        // The per-agent stock towers are never wired to a host realm.
        let family = if is_plain_async_function(closure_ptr) {
            Some(super::host_function_kind_intrinsics::ASYNC_FUNCTION_PROTOTYPE_FAMILY)
        } else {
            closure_generator_kind(closure_ptr).map(|kind| match kind {
                GeneratorKind::Sync => {
                    super::host_function_kind_intrinsics::GENERATOR_FUNCTION_PROTOTYPE_FAMILY
                }
                GeneratorKind::Async => {
                    super::host_function_kind_intrinsics::ASYNC_GENERATOR_FUNCTION_PROTOTYPE_FAMILY
                }
            })
        };
        if let Some(family) = family
            && let Some(proto) =
                super::host_function_kind_intrinsics::realm_intrinsic(closure_ptr, family)
        {
            return Some(proto);
        }
    }
    if is_plain_async_function(closure_ptr) {
        ensure_function_kind_tower(crate::closure::shape::FunctionProtoKind::AsyncFunction);
        // Bootstrap also wires the Function parents. A lazy tower alone has
        // no such links yet when this is the program's first reflection.
        let _ = builtin_prototype_value("Function");
        return intrinsic_pointer_value(
            crate::object::ASYNC_FUNCTION_INTRINSIC_PROTO_PTR.load(Ordering::Acquire),
        );
    }
    let kind = closure_generator_kind(closure_ptr)?;
    // The towers are normally built in `populate_global_this_builtins`, but a
    // program that reflects on a generator without ever touching `globalThis`
    // would otherwise see null. Build lazily (idempotent) on first use.
    ensure_function_kind_tower(kind.proto_kind());
    // Bootstrap also wires the Function parents. A lazy tower alone has
    // no such links yet when this is the program's first reflection.
    let _ = builtin_prototype_value("Function");
    let slot = match kind {
        GeneratorKind::Sync => crate::object::GENERATOR_INTRINSIC_PROTO_PTR.load(Ordering::Acquire),
        GeneratorKind::Async => {
            crate::object::ASYNC_GENERATOR_INTRINSIC_PROTO_PTR.load(Ordering::Acquire)
        }
    };
    intrinsic_pointer_value(slot)
}

/// Build the hidden `%AsyncFunction%` constructor and its ordinary,
/// non-callable `.prototype` object. The parent links are attached separately
/// once the global `Function` constructor has been populated.
#[rustfmt::skip] fn build_async_function_tower() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let ctor = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm(realm_decl! { WebAssembly.Exception, kind = constructor; WebAssembly.Tag, kind = constructor; "%AsyncFunctionPrototype%.constructor", kind = constructor, extends = Function, instance = "%AsyncFunctionPrototype%", spec = {name = "AsyncFunction"}, emit = metadata(realm_async_function_name); "%AsyncGeneratorFunctionPrototype%.constructor", kind = constructor, extends = Function, instance = "%AsyncGeneratorFunctionPrototype%", spec = {name = "AsyncGeneratorFunction"}, emit = metadata(realm_async_generator_name); "%GeneratorFunctionPrototype%.constructor", kind = constructor, extends = Function, instance = "%GeneratorFunctionPrototype%", spec = {name = "GeneratorFunction"}, emit = metadata(realm_generator_name); })] export crate::object::global_this::fetch_globals::global_this_builtin_noop_thunk, 1; with_declared(1)),
        0,
    );
    // Realm intrinsics, built once: born old and never-move (O3).
    let proto = crate::realm_decl! { birth crate::object::object_alloc_prototype_old(0, 0); realm { "%AsyncFunctionPrototype%", extends = Function.prototype, members = { constructor, attrs = configurable; [Symbol.toStringTag] = "AsyncFunction"; }; } };
    // SAFETY: the keyless newborn, unexposed, in this no-move window.
    unsafe { crate::object::shapes::stamp_born_prototype_root(proto) };
    if ctor.is_null() || proto.is_null() {
        return;
    }
    let configurable = super::super::PropertyAttrs::new(false, false, true);
    let fixed = super::super::PropertyAttrs::new(false, false, false);

    super::super::native_module::set_bound_native_closure_name(ctor, realm_async_function_name!(name));
    super::super::native_module::set_builtin_closure_length(ctor as usize, 1);
    super::super::set_builtin_property_attrs(ctor as usize, "name".to_string(), configurable);
    super::super::set_builtin_property_attrs(ctor as usize, "length".to_string(), configurable);
    set_intrinsic_data_prop(
        ctor as *mut ObjectHeader,
        "prototype",
        crate::value::js_nanbox_pointer(proto as i64),
        fixed,
    );
    set_intrinsic_data_prop(
        proto,
        "constructor",
        crate::value::js_nanbox_pointer(ctor as i64),
        configurable,
    );
    set_intrinsic_to_string_tag(proto, "AsyncFunction");

    // SAFETY: `proto` is the live, just-built intrinsic prototype.
    unsafe {
        crate::object::proto_validity::assign_intrinsic_prototype_serial(
            proto as usize,
            crate::closure::shape::INTRINSIC_SERIAL_ASYNC_FUNCTION,
        );
    }
    crate::object::ASYNC_FUNCTION_INTRINSIC_PTR.store(ctor as i64, Ordering::Release);
    crate::object::ASYNC_FUNCTION_INTRINSIC_PROTO_PTR.store(proto as i64, Ordering::Release);
}

/// Throw when `callee` is `%AsyncFunction%`, `%GeneratorFunction%` or
/// `%AsyncGeneratorFunction%`: neither the compiled program nor the interpreter
/// makes such a function from a string.
pub(crate) fn refuse_function_kind_constructor(callee: usize) {
    let constructors = [
        crate::object::ASYNC_FUNCTION_INTRINSIC_PTR.load(Ordering::Acquire),
        crate::object::GENERATOR_FUNCTION_INTRINSIC_PTR.load(Ordering::Acquire),
        crate::object::ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR.load(Ordering::Acquire),
    ];
    if callee != 0 && constructors.contains(&(callee as i64)) {
        super::builtin_thunks::throw_no_dynamic_code();
    }
}

/// Complete the async/generator intrinsic constructor and prototype parents
/// after the global `Function` constructor has been populated.
///
/// Each prototype is then sealed under its reserved serial: from here on a
/// write, delete or relink of it sets its own shadow bit, so an unshadowed
/// word proves it still holds only the runtime's definitions over
/// `%Function.prototype%` ([`function_kind_prototype_unwritten`]).
// Inlined into the population (its one-pass copy and its phase copy), as it was
// when the population was its only caller.
#[inline(always)]
pub(crate) fn wire_function_intrinsic_parents() {
    use crate::closure::shape::FunctionProtoKind;
    for kind in [
        FunctionProtoKind::AsyncFunction,
        FunctionProtoKind::Generator,
        FunctionProtoKind::AsyncGenerator,
    ] {
        wire_function_kind_parents(kind)
    }
}

/// Wire one born tower (see [`wire_function_intrinsic_parents`]). A tower
/// already sealed was wired once; relinking it again would set its shadow bit.
fn wire_function_kind_parents(kind: crate::closure::shape::FunctionProtoKind) {
    use crate::closure::shape::FunctionProtoKind;
    let (ctor_slot, proto_slot, serial) = match kind {
        FunctionProtoKind::Function => return,
        FunctionProtoKind::AsyncFunction => (
            crate::object::ASYNC_FUNCTION_INTRINSIC_PTR.erase(),
            crate::object::ASYNC_FUNCTION_INTRINSIC_PROTO_PTR.erase(),
            crate::closure::shape::INTRINSIC_SERIAL_ASYNC_FUNCTION,
        ),
        FunctionProtoKind::Generator => (
            crate::object::GENERATOR_FUNCTION_INTRINSIC_PTR.erase(),
            crate::object::GENERATOR_INTRINSIC_PROTO_PTR.erase(),
            crate::closure::shape::INTRINSIC_SERIAL_GENERATOR_FUNCTION,
        ),
        FunctionProtoKind::AsyncGenerator => (
            crate::object::ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR.erase(),
            crate::object::ASYNC_GENERATOR_INTRINSIC_PROTO_PTR.erase(),
            crate::closure::shape::INTRINSIC_SERIAL_ASYNC_GENERATOR_FUNCTION,
        ),
    };
    {
        let ctor = ctor_slot.load(Ordering::Acquire);
        let proto = proto_slot.load(Ordering::Acquire);
        if ctor == 0 || proto == 0 || intrinsic_prototype_sealed(proto as *const ObjectHeader) {
            return;
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let ctor = scope.root_raw_mut_ptr(ctor as *mut crate::closure::ClosureHeader);
        let proto = scope.root_raw_mut_ptr(proto as *mut ObjectHeader);
        let function_ctor = super::builtin_constructor_value("Function");
        if crate::value::JSValue::from_bits(function_ctor.to_bits()).is_pointer() {
            let function_ctor = scope.root_nanbox_f64(function_ctor);
            ctor.with_mut_ptr::<crate::closure::ClosureHeader, _>(|ctor| {
                crate::closure::closure_set_static_prototype(
                    ctor as usize,
                    function_ctor.get_nanbox_f64().to_bits(),
                )
            });
        }
        let function_proto = builtin_prototype_value("Function");
        if crate::value::JSValue::from_bits(function_proto.to_bits()).is_pointer() {
            let function_proto = scope.root_nanbox_f64(function_proto);
            proto.with_mut_ptr::<ObjectHeader, _>(|proto| {
                super::super::prototype_chain::object_set_static_prototype(
                    proto as usize,
                    function_proto.get_nanbox_f64().to_bits(),
                )
            });
            // SAFETY: the live, fully built intrinsic, never moved (born old).
            proto.with_mut_ptr::<ObjectHeader, _>(|proto| unsafe {
                crate::object::builtin_proto::seal_runtime_prototype(proto, serial)
            });
        }
    }
}

/// Does `kind`'s intrinsic prototype (`%AsyncFunction.prototype%`,
/// `%GeneratorFunction.prototype%`, `%AsyncGeneratorFunction.prototype%`)
/// still hold only the runtime's definitions over `%Function.prototype%`?
/// One load of the realm slot and of the prototype's meta and word: it was
/// sealed once its parent was wired, and every write, delete or relink since
/// set its shadow bit. A tower not built or not wired yet answers false.
#[inline]
pub(crate) fn function_kind_prototype_unwritten(
    kind: crate::closure::shape::FunctionProtoKind,
) -> bool {
    use crate::closure::shape::FunctionProtoKind;
    let slot = match kind {
        FunctionProtoKind::Function => return true,
        FunctionProtoKind::AsyncFunction => {
            crate::object::ASYNC_FUNCTION_INTRINSIC_PROTO_PTR.erase()
        }
        FunctionProtoKind::Generator => crate::object::GENERATOR_INTRINSIC_PROTO_PTR.erase(),
        FunctionProtoKind::AsyncGenerator => {
            crate::object::ASYNC_GENERATOR_INTRINSIC_PROTO_PTR.erase()
        }
    };
    let proto = slot.load(Ordering::Acquire) as *const ObjectHeader;
    if proto.is_null() {
        // Unborn: no reference to it exists, so nothing has written it. Its
        // first observation builds it (`ensure_function_kind_tower`).
        return true;
    }
    // SAFETY: a live realm intrinsic (born old, never moved).
    intrinsic_prototype_sealed(proto)
        && unsafe { (*proto).parent_class_id } < crate::object::layout_desc::UNSHADOWED_WORD_END
}

/// Was the born kind prototype `proto` sealed (its parents wired)?
#[inline]
fn intrinsic_prototype_sealed(proto: *const ObjectHeader) -> bool {
    // SAFETY: a live realm intrinsic (born old, never moved); its meta record
    // is null or live.
    unsafe {
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(proto as *mut _));
        !meta.is_null()
            && (*meta).flags & crate::object::meta_flags::OBJECT_META_FLAG_SEALED_INTRINSIC != 0
    }
}

/// `g.constructor` for a generator-function closure `g` → `%GeneratorFunction%`
/// / `%AsyncGeneratorFunction%`. `None` for non-generator closures. (#3664)
pub(crate) fn generator_function_constructor_of(closure_ptr: usize) -> Option<f64> {
    let proto = generator_function_proto_of(closure_ptr)?;
    let proto_ptr = crate::value::js_nanbox_get_pointer(proto) as *const ObjectHeader;
    if proto_ptr.is_null() {
        return None;
    }
    let key =
        crate::string::js_string_from_bytes(b"constructor".as_ptr(), "constructor".len() as u32);
    let value = js_object_get_field_by_name(proto_ptr, key);
    Some(f64::from_bits(value.bits()))
}

/// `g.prototype` for a generator-function closure `g`: a lazily-created object
/// whose `[[Prototype]]` is `%Generator.prototype%` / `%AsyncGenerator.prototype%`,
/// cached as the closure's own `prototype` dynamic-prop so the identity is
/// stable across reads (`g.prototype === g.prototype`). Returns `None` for
/// non-generator closures (their `.prototype` keeps its existing behaviour).
/// A live generator instance's `[[Prototype]]` is set to this object (Phase 3b),
/// completing the spec chain `g() → g.prototype → %Generator.prototype%`. (#3664)
pub(crate) fn generator_function_prototype_of(closure_ptr: usize) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_h = scope.root_raw_const_ptr(closure_ptr as *const crate::closure::ClosureHeader);
    let kind = closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(|closure| {
        closure_generator_kind(closure as usize)
    })?;
    // The declared slot: a previously materialized (or user-assigned)
    // `prototype` wins, which preserves identity and lets `g.prototype = X`
    // stick. A keyed Function shape names its slot; a FunctionDictionary
    // closure's bag answers by key.
    let own = |closure: *const crate::closure::ClosureHeader| unsafe {
        match crate::closure::shape::closure_own_prototype_by_shape(closure) {
            Some(value) => value,
            None => crate::closure::closure_get_own_dynamic_prop(closure as usize, "prototype"),
        }
    };
    if let Some(existing) = closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(own) {
        return Some(existing);
    }
    // Unmaterialized, on a cell born with the original's own slot: the
    // original in both own slots, on its family word (no bag, no shape
    // change).
    let slotted = closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(|closure| unsafe {
        let original = crate::closure::props::original_prototype_slot(closure as usize);
        (!original.is_null()).then(|| *original)
    });
    if let Some(held) = slotted {
        let original = if held == crate::value::TAG_HOLE {
            closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(|closure| {
                generator_original_prototype(closure as usize)
            })
        } else {
            f64::from_bits(held)
        };
        if !crate::value::JSValue::from_bits(original.to_bits()).is_pointer() {
            return None;
        }
        let original = scope.root_nanbox_f64(original);
        closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(|closure| unsafe {
            crate::closure::props::generator_original_into_slots(
                closure as usize,
                original.get_nanbox_f64(),
            );
        });
        if let Some(existing) = closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(own) {
            return Some(existing);
        }
        return Some(original.get_nanbox_f64());
    }
    // Unmaterialized: the function has no bag yet. Its bag is born with the
    // declared slot holding the original prototype (`closure::props`).
    let born = closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(|closure| unsafe {
        let closure = closure as usize;
        if crate::closure::props::has_store(closure) {
            return false;
        }
        // The raw closure address is used across the bag birth.
        let _no_move = crate::gc::GcSuppressScope::new();
        crate::closure::props::ensure_key_store(closure);
        crate::closure::shape::refresh_closure_shape(closure);
        true
    });
    if born
        && let Some(existing) = closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(own)
    {
        return Some(existing);
    }
    // A bag that exists without the slot (a native constructor's installed
    // bag): define the slot once, with its declared attributes.
    let _ = kind;
    let proto = closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(|closure| {
        generator_original_prototype(closure as usize)
    });
    if !crate::value::JSValue::from_bits(proto.to_bits()).is_pointer() {
        return None;
    }
    let proto = scope.root_nanbox_f64(proto);
    closure_h.with_const_ptr::<crate::closure::ClosureHeader, _>(|closure| unsafe {
        let closure = closure as usize;
        crate::closure::props::bag_define_data_with_attrs_bytes(
            closure,
            b"prototype",
            proto.get_nanbox_f64(),
            crate::closure::props::GENERATOR_PROTOTYPE_ATTRS.bits,
        );
        crate::closure::shape::refresh_closure_shape(closure);
    });
    Some(proto.get_nanbox_f64())
}

/// The original `prototype` of the generator function at `closure_ptr`:
/// OrdinaryObjectCreate(%GeneratorPrototype%) (or the async one), with no own
/// properties. Its bag's birth installs it in the declared slot. Allocates:
/// the caller holds no unrooted pointer across it, or runs it in a no-move
/// window (the bag birth). `undefined` for a non-generator closure.
pub(crate) fn generator_original_prototype(closure_ptr: usize) -> f64 {
    let Some(kind) = closure_generator_kind(closure_ptr) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    ensure_function_kind_tower(kind.proto_kind());
    // #7577: `js_object_alloc` can run a copying minor, which moves both
    // `%Generator.prototype%` (reached through a GC-rooted atomic the
    // collector rewrites) and `obj`; `object_set_static_prototype` allocates
    // too. Allocate first, root, and re-read the prototype from its slot.
    let obj = js_object_alloc(0, 0);
    if obj.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let obj_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    // A native-host closure's creation realm owns %GeneratorPrototype% /
    // %AsyncGeneratorPrototype% (families 42/43); the per-agent stock towers
    // are never wired to a host realm.
    #[cfg(feature = "native-host-objects")]
    let host_gen_proto = super::host_function_kind_intrinsics::realm_intrinsic(
        closure_ptr,
        match kind {
            GeneratorKind::Sync => super::host_function_kind_intrinsics::GENERATOR_PROTOTYPE_FAMILY,
            GeneratorKind::Async => {
                super::host_function_kind_intrinsics::ASYNC_GENERATOR_PROTOTYPE_FAMILY
            }
        },
    );
    #[cfg(not(feature = "native-host-objects"))]
    let host_gen_proto: Option<f64> = None;
    let gen_proto = if let Some(host) = host_gen_proto {
        crate::value::js_nanbox_get_pointer(host) as *mut ObjectHeader
    } else {
        generator_prototype_ptr(matches!(kind, GeneratorKind::Async))
    };
    if !gen_proto.is_null() {
        let proto_bits = crate::value::js_nanbox_pointer(gen_proto as i64).to_bits();
        super::super::prototype_chain::object_set_static_prototype(
            handle_object_ptr(&obj_h) as usize,
            proto_bits,
        );
    }
    obj_h.get_nanbox_f64()
}

/// `%Generator.prototype%` / `%AsyncGenerator.prototype%` pointer (the object
/// carrying `next`/`return`/`throw`). Used by Phase 2/3 to wire `g.prototype`'s
/// `[[Prototype]]` and the live generator-object chain. Null until
/// `populate_global_this_builtins` has run. (#3664)
pub(crate) fn generator_prototype_ptr(is_async: bool) -> *mut ObjectHeader {
    ensure_generator_kind_tower(is_async);
    let slot = if is_async {
        crate::object::ASYNC_GENERATOR_PROTOTYPE_PTR.load(Ordering::Acquire)
    } else {
        crate::object::GENERATOR_PROTOTYPE_PTR.load(Ordering::Acquire)
    };
    slot as *mut ObjectHeader
}

/// Set a data property on an intrinsic object and record its descriptor attrs
/// for `Object.getOwnPropertyDescriptor` reflection. (#3664)
pub(crate) fn set_intrinsic_data_prop(
    obj: *mut ObjectHeader,
    name: &str,
    value: f64,
    attrs: super::super::PropertyAttrs,
) {
    // These linker-shared images are also the executable's literal keys,
    // including when native bootstrap precedes its literal registration.
    let key = match name {
        "constructor" => super::super::runtime_layouts::BP_ATOM_CONSTRUCTOR.string,
        "prototype" => super::super::runtime_layouts::BP_ATOM_PROTOTYPE.string,
        _ => crate::string::intern_ascii_literal(name.as_bytes()),
    };
    super::super::define_builtin_data_property(obj, key, value, name.to_string(), attrs);
}

/// Set `obj[Symbol.toStringTag] = tag` (the descriptor is the spec default
/// `{ writable:false, enumerable:false, configurable:true }`). (#3664)
pub(crate) fn set_intrinsic_to_string_tag(obj: *mut ObjectHeader, tag: &str) {
    let sym = crate::symbol::well_known_symbol("toStringTag");
    if sym.is_null() {
        return;
    }
    let tag_str = crate::string::js_string_from_bytes(tag.as_ptr(), tag.len() as u32);
    unsafe {
        crate::symbol::js_object_set_symbol_property(
            crate::value::js_nanbox_pointer(obj as i64),
            f64::from_bits(crate::value::JSValue::pointer(sym as *const u8).bits()),
            f64::from_bits(crate::js_nanbox_string(tag_str as i64).to_bits()),
        );
    }
    crate::symbol::set_symbol_property_attrs(
        obj as usize,
        sym as usize,
        super::super::PropertyAttrs::new(false, false, true),
    );
}

/// Build a `TypeError` value for a `%Generator.prototype%` method invoked on a
/// receiver that isn't a generator object (NaN-boxed pointer, not thrown). (#3664)
fn generator_receiver_type_error(method: &[u8]) -> crate::error::CoreError {
    let mut msg = b"Generator.prototype.".to_vec();
    msg.extend_from_slice(method);
    msg.extend_from_slice(b" called on incompatible receiver");
    let h = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);

    crate::error::CoreError::type_error(h)
}

/// Shared body for `%Generator.prototype%`/`%AsyncGenerator.prototype%`'s
/// `next`/`return`/`throw`. Sync receivers prove their private state through
/// the object shape; all three operations enter that one resume record.
/// Async generators retain their existing own-method queue implementation.
///
/// `is_async` selects the spec's incompatible-receiver behaviour: sync
/// generators throw a `TypeError` synchronously, async generators return a
/// rejected promise (their methods always return promises). (#3664)
#[inline(never)]
fn generator_proto_method(
    this: crate::closure::JsThis,
    method: &[u8],
    arg: f64,
    is_async: bool,
    op: f64,
) -> f64 {
    let bad_receiver = |method: &[u8]| -> f64 {
        let errv = generator_receiver_type_error(method);
        if is_async {
            let promise = crate::promise::js_promise_rejected(errv.value());
            crate::value::js_nanbox_pointer(promise as i64)
        } else {
            crate::exception::throw_core(errv)
        }
    };
    let this = this.as_f64();
    if let Some(state) = super::generator_state::fixed_generator_state(this) {
        if is_async {
            return bad_receiver(method);
        }
        return unsafe { super::generator_state::resume_fixed_state(state, op, arg) };
    }
    if !is_async {
        return bad_receiver(method);
    }
    // The async brand proves the receiver and its record (the prototype
    // singletons and any other object answer `None`).
    match super::async_generator_state::async_generator_record(this) {
        Some(record) => {
            super::async_generator_state::async_generator_request(record, op as u32, arg)
        }
        None => bad_receiver(method),
    }
}

/// The `%GeneratorPrototype%` protocol operation a function value IS, read
/// from its immutable info: the intrinsic's body identity is the whole proof
/// (0 = next, 1 = return, 2 = throw). Any other callable answers `None`.
fn intrinsic_sync_generator_op(method: f64) -> Option<f64> {
    let method = JSValue::from_bits(method.to_bits());
    if !method.is_pointer() {
        return None;
    }
    let info = crate::closure::closure_info(method.as_pointer::<crate::closure::ClosureHeader>())?;
    let code = info.code as usize;
    if code == generator_proto_next_thunk as *const () as usize {
        Some(0.0)
    } else if code == generator_proto_return_thunk as *const () as usize {
        Some(1.0)
    } else if code == generator_proto_throw_thunk as *const () as usize {
        Some(2.0)
    } else {
        None
    }
}

/// Call(`method`, `iter`, « `arg` ») when `method` is an intrinsic sync
/// generator protocol body and `iter` carries the sync generator brand: the
/// call IS that record's resume, so enter it without the general callable
/// dispatch or the thunk's receiver re-classification. The step comes back as
/// its (value, kind) pair; no IteratorResult object exists unless the caller
/// materializes one. `None` leaves the ordinary call to the caller. Decided
/// per use by the receiver's shape and the method's info; nothing is
/// remembered.
///
/// # Safety
/// Ordinary call semantics: may run user code and collect. The caller holds
/// no unrooted managed pointer across it.
pub(crate) unsafe fn resume_intrinsic_sync_step(
    iter: f64,
    method: f64,
    arg: f64,
) -> Option<super::generator_state::FixedStep> {
    let op = intrinsic_sync_generator_op(method)?;
    let state = super::generator_state::fixed_generator_state(iter)?;
    Some(super::generator_state::resume_fixed_step(state, op, arg))
}

/// The kind of the step [`resume_intrinsic_sync_step`] just took through the
/// same (`iter`, `method`) pair, read from the record's own step control.
/// `None` when that pair is not the intrinsic protocol on a branded record:
/// the step was an ordinary call and returned its result object.
pub(crate) fn intrinsic_sync_step_kind(iter: f64, method: f64) -> Option<u32> {
    intrinsic_sync_generator_op(method)?;
    let state = super::generator_state::fixed_generator_state(iter)?;
    Some(unsafe { super::generator_state::fixed_step_kind(state) })
}

extern "C" fn generator_proto_next_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    generator_proto_method(this, b"next", arg, false, 0.0)
}
extern "C" fn generator_proto_return_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    generator_proto_method(this, b"return", arg, false, 1.0)
}
extern "C" fn generator_proto_throw_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    generator_proto_method(this, b"throw", arg, false, 2.0)
}
extern "C" fn async_generator_proto_next_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    generator_proto_method(this, b"next", arg, true, 0.0)
}
extern "C" fn async_generator_proto_return_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    generator_proto_method(this, b"return", arg, true, 1.0)
}
extern "C" fn async_generator_proto_throw_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    generator_proto_method(this, b"throw", arg, true, 2.0)
}

/// `%AsyncGenerator.prototype%[Symbol.asyncIterator]()` returns `this` (spec
/// inherits this from `%AsyncIteratorPrototype%`). Without it, `for await` /
/// `GetIterator(obj, async)` over a generator instance can't obtain the async
/// iterator and either throws or silently produces nothing.
extern "C" fn async_generator_proto_async_iterator_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    this.as_f64()
}

/// %AsyncIteratorPrototype% [ @@asyncDispose ] awaits return(undefined)
/// and ignores its fulfillment value. Abrupt completions reject the promise.
extern "C" fn async_iterator_dispose(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    let result = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::promise::js_promise_new() as i64,
    ));
    let promise = || {
        crate::value::js_nanbox_get_pointer(result.get_nanbox_f64()) as *mut crate::promise::Promise
    };
    let outcome = crate::exception::catch_js_throw(|| {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        if crate::collection_iter::is_null_or_undefined(receiver.get_nanbox_f64()) {
            let key =
                crate::value::js_nanbox_string(crate::string::static_key_atom(b"return") as i64);
            crate::object::property_ops::put_value::throw_nullish_base_access(
                receiver.get_nanbox_u64(),
                key,
                false,
            );
        }
        let method = scope.root_nanbox_f64(unsafe {
            crate::value::js_dynamic_object_get_property(
                receiver.get_nanbox_f64(),
                b"return".as_ptr().cast(),
                6,
            )
        });
        if crate::collection_iter::is_null_or_undefined(method.get_nanbox_f64()) {
            crate::promise::js_promise_resolve(promise(), undefined);
        } else {
            if !crate::promise::spec_combinators::is_callable_value(method.get_nanbox_f64()) {
                crate::collection_iter::throw_type_error("return is not a function");
            }
            crate::messaging::settle_with_call(
                result.get_nanbox_f64(),
                method.get_nanbox_f64(),
                receiver.get_nanbox_f64(),
                &[undefined],
            );
        }
    });
    if let Err(reason) = outcome {
        crate::promise::js_promise_reject(promise(), reason);
    }
    result.get_nanbox_f64()
}

/// Install a well-known-symbol-keyed method (returning `this`) on a
/// generator/async-generator prototype, with the spec descriptor shape
/// (`name`/`length` own props, non-enumerable value).
fn install_proto_symbol_self_method(
    proto: *mut ObjectHeader,
    symbol_name: &str,
    display_name: &str,
    info: *const crate::closure::JsFunctionInfo,
) {
    let closure = crate::closure::js_closure_alloc(info, 0);
    if closure.is_null() {
        return;
    }
    super::super::native_module::set_bound_native_closure_name(closure, display_name);
    super::super::native_module::set_builtin_closure_length(closure as usize, 0);
    let configurable = super::super::PropertyAttrs::new(false, false, true);
    super::super::set_builtin_property_attrs(closure as usize, "name".to_string(), configurable);
    super::super::set_builtin_property_attrs(closure as usize, "length".to_string(), configurable);
    let sym = crate::symbol::well_known_symbol(symbol_name);
    if sym.is_null() {
        return;
    }
    unsafe {
        crate::symbol::js_object_set_symbol_property(
            crate::value::js_nanbox_pointer(proto as i64),
            f64::from_bits(JSValue::pointer(sym as *const u8).bits()),
            crate::value::js_nanbox_pointer(closure as i64),
        );
    }
    crate::symbol::set_symbol_property_attrs(
        proto as usize,
        sym as usize,
        super::super::PropertyAttrs::new(true, false, true),
    );
}

/// Stamp `NO_THIS_REBIND_FLAG` onto the `next`/`return`/`throw` step-closure
/// headers of a generator instance object. These closures capture the generator
/// BODY's `this` lexically (the last capture slot, gated by CAPTURES_THIS_FLAG);
/// the `yield*` delegation desugar calls `next.call(iter, v)`, whose
/// `clone_closure_rebind_this` would otherwise overwrite that captured `this`
/// with the iterator object. Marking the header per-closure (rather than via a
/// global func_ptr table built at module-init) is robust under codegen-units and
/// debug builds, and needs no public-struct change. Only closures that actually
/// carry CAPTURES_THIS_FLAG are stamped — a generator whose body never reads
/// `this` is left untouched.
fn mark_generator_step_closures_no_rebind(obj: f64) {
    use crate::closure::{CAPTURES_THIS_FLAG, NO_THIS_REBIND_FLAG};
    for name in [
        b"next".as_slice(),
        b"return".as_slice(),
        b"throw".as_slice(),
    ] {
        let v = crate::object::js_object_get_own_field_or_undef(obj, name.as_ptr(), name.len());
        let vv = JSValue::from_bits(v.to_bits());
        if !vv.is_pointer() {
            continue;
        }
        let ptr = vv.as_pointer::<u8>() as usize;
        if !crate::closure::is_closure_ptr(ptr) {
            continue;
        }
        let header = ptr as *mut crate::closure::ClosureHeader;
        unsafe {
            let cc = (*header).capture_count;
            // Only meaningful for closures that capture `this`; the rebind path
            // is a no-op for the rest, but skip them anyway to keep the flag's
            // invariant tight.
            if cc & CAPTURES_THIS_FLAG != 0 {
                (*header).capture_count = cc | NO_THIS_REBIND_FLAG;
            }
        }
    }
}

/// #4141: link a freshly-built generator/async-generator instance object into
/// the spec `[[Prototype]]` chain. Perry lowers `gen()` to a `{next,return,
/// throw}` object literal; this interposes a fresh intermediate object (the
/// per-instance stand-in for `g.prototype`) as the instance's `[[Prototype]]`,
/// whose own `[[Prototype]]` is `%Generator.prototype%` /
/// `%AsyncGenerator.prototype%`. The result is the two-hop chain Node exposes:
/// `Object.getPrototypeOf(gen())` → intermediate →
/// `Object.getPrototypeOf(...)` → the brand-checked prototype carrying
/// `next`/`return`/`throw`.
///
/// Returns `obj` unchanged so codegen can use it inline in return position.
/// GC: both links go through `object_set_static_prototype`, whose side-table is
/// traced + pointer-rewritten by the collector (see `prototype_chain.rs`), so
/// the intermediate stays live as long as the instance does and dies with it.
///
/// # Rooting (#7577)
///
/// **This frame owns the only reference to the receiver.** Codegen nulls the
/// statepoint slot immediately before the call:
///
/// ```llvm
/// %r67 = bitcast i64 %r66 to double
/// store ptr addrspace(1) null, ptr %r28              ; the caller's root, dropped
/// %r68 = call double @js_generator_attach_prototype(double %r67, i32 0)
/// ```
///
/// That is the ordinary contract — a runtime helper roots its own arguments —
/// but every call below allocates, so the entry-time address goes stale inside
/// this function and nothing else can rewrite it:
///
/// * `wrap_async_generator_instance` allocates three closures and sets three
///   fields;
/// * `generator_prototype_ptr` lazily builds the entire generator intrinsic
///   tower on its first call;
/// * `js_object_alloc` is an allocation by definition;
/// * `object_set_static_prototype` allocates too — `object_meta_ensure` mints
///   the object's meta record out of the arena.
///
/// Pre-fix, a copying minor in any of those windows produced *two* wrong
/// answers with no diagnostic: the `[[Prototype]]` link was installed on the
/// **pre-move** address, so `Object.getPrototypeOf(gen())` on the live object
/// found nothing; and the function **returned** that pre-move address, so the
/// caller's generator was a dangling pointer into retired from-space. That is
/// the SIGBUS in #7577, and without the instruments it is a wrong answer and
/// exit 0.
///
/// Every pointer below is therefore re-read from a handle after the call that
/// could have moved it, per `docs/src/internals/gc-rooting-invariant.md`.
/// `generator_prototype_ptr` is deliberately called a second time rather than
/// cached: it reads a GC-rooted atomic slot the collector rewrites, so a fresh
/// call is the re-read.
#[unsafe(no_mangle)]
pub extern "C" fn js_generator_attach_prototype(obj: f64, is_async: i32) -> f64 {
    if super::generator_state::fixed_generator_state(obj).is_some()
        || super::async_generator_state::async_generator_record(obj).is_some()
    {
        return obj;
    }
    let jv = JSValue::from_bits(obj.to_bits());
    if !jv.is_pointer() {
        return obj;
    }
    if jv.as_pointer::<u8>() as usize == 0 {
        return obj;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_nanbox_f64(obj);

    // Pin each step closure's lexical generator-body `this` so `yield*`
    // delegation (`next.call(iter, v)`) can't rebind it to the iterator object.
    mark_generator_step_closures_no_rebind(obj_h.get_nanbox_f64());
    // First call may build the whole tower; only its NULL-ness is used here, so
    // the pointer itself is re-read after the allocation below.
    if generator_prototype_ptr(is_async != 0).is_null() {
        return obj_h.get_nanbox_f64();
    }
    // Intermediate object stands in for `g.prototype`: own `[[Prototype]]` is
    // `%Generator.prototype%`, carries no own methods (the instance inherits
    // `next`/`return`/`throw` from the brand-checked prototype two hops up).
    let intermediate = js_object_alloc(0, 0);
    if intermediate.is_null() {
        return obj_h.get_nanbox_f64();
    }
    let intermediate_h =
        scope.root_nanbox_f64(crate::value::js_nanbox_pointer(intermediate as i64));

    let gen_proto_bits =
        crate::value::js_nanbox_pointer(generator_prototype_ptr(is_async != 0) as i64).to_bits();
    super::super::prototype_chain::object_set_static_prototype(
        handle_object_ptr(&intermediate_h) as usize,
        gen_proto_bits,
    );
    // `object_set_static_prototype` above allocated the intermediate's meta
    // record, so BOTH operands are re-read here.
    let intermediate_bits = intermediate_h.get_nanbox_u64();
    super::super::prototype_chain::object_set_static_prototype(
        handle_object_ptr(&obj_h) as usize,
        intermediate_bits,
    );
    obj_h.get_nanbox_f64()
}

/// The current address of a NaN-boxed object held in `handle`.
///
/// #7577: reading it through this helper rather than binding a `usize` at the
/// top of a function is the point — the pre-collection address is never
/// nameable. See `RuntimeHandle::across_mut`'s docs.
#[inline]
fn handle_object_ptr(handle: &crate::gc::RuntimeHandle<'_>) -> *mut ObjectHeader {
    crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64()) as *mut ObjectHeader
}

/// Link a generator/async-generator instance to the concrete generator
/// function closure's cached `.prototype` object. This is the identity path
/// Node exposes for `Object.getPrototypeOf(g()) === g.prototype`; the
/// fallback `js_generator_attach_prototype` above is used when codegen cannot
/// see the owning closure.
/// # Rooting (#7577)
///
/// Same hazard, same shape as [`js_generator_attach_prototype`]: the caller has
/// already dropped its root by the time this is entered, and both
/// `wrap_async_generator_instance` and `generator_function_prototype_of`
/// allocate — the latter mints a fresh `g.prototype` object on its first call
/// per generator function. Binding `obj_ptr` at entry and using it at the tail
/// linked the prototype onto a pre-move address and returned it.
#[unsafe(no_mangle)]
pub extern "C" fn js_generator_attach_closure_prototype(
    obj: f64,
    closure_ptr: *const crate::closure::ClosureHeader,
) -> f64 {
    if super::generator_state::fixed_generator_state(obj).is_some()
        || super::async_generator_state::async_generator_record(obj).is_some()
    {
        return obj;
    }
    let jv = JSValue::from_bits(obj.to_bits());
    if !jv.is_pointer() {
        return obj;
    }
    if jv.as_pointer::<u8>() as usize == 0 {
        return obj;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_nanbox_f64(obj);

    // Pin the step closures' lexical generator-body `this` (see the fallback
    // `js_generator_attach_prototype`); this is the closure-identity wiring path.
    mark_generator_step_closures_no_rebind(obj_h.get_nanbox_f64());

    let closure = crate::closure::clean_closure_ptr(closure_ptr);
    if closure.is_null() || crate::closure::get_valid_func_ptr(closure).is_null() {
        return obj_h.get_nanbox_f64();
    }

    // Allocates a fresh `g.prototype` on the first call for this function, so
    // the receiver is re-read from its handle AFTER it, not before.
    let Some(proto) = generator_function_prototype_of(closure as usize) else {
        return obj_h.get_nanbox_f64();
    };
    if !JSValue::from_bits(proto.to_bits()).is_pointer() {
        return obj_h.get_nanbox_f64();
    }

    super::super::prototype_chain::object_set_static_prototype(
        handle_object_ptr(&obj_h) as usize,
        proto.to_bits(),
    );
    obj_h.get_nanbox_f64()
}

/// Build one generator-intrinsic tower (sync or async) and store its three
/// objects in the GC-rooted atomics declared in `object/mod.rs`.
///
/// Spec chain (sync names; async mirrors with the `Async` prefix):
/// ```text
/// %GeneratorFunction%             ctor closure, name "GeneratorFunction", length 1
///   .prototype = %Generator%      (non-writable, non-enumerable, non-configurable)
/// %Generator%  (= %GeneratorFunction.prototype%)
///   .constructor = %GeneratorFunction%      (non-writable, non-enum, configurable)
///   .prototype   = %Generator.prototype%    (non-writable, non-enum, configurable)
///   [Symbol.toStringTag] = "GeneratorFunction"
/// %Generator.prototype%  (= %GeneratorFunction.prototype.prototype%)
///   .constructor = %Generator%              (non-writable, non-enum, configurable)
///   .next / .return / .throw                (Phase 1: noop-backed for descriptor tests)
///   [Symbol.toStringTag] = "Generator"
/// ```
#[rustfmt::skip] fn build_generator_tower(
    is_async: bool,
    ctor_slot: crate::object::RealmAtomicI64Ref,
    proto_slot: crate::object::RealmAtomicI64Ref,
    gen_proto_slot: crate::object::RealmAtomicI64Ref,
) {
    // #7251: this builds an IMMORTAL object graph (the tower hangs off an
    // agent-local intrinsic root for the life of the thread) by threading
    // `ctor`/`proto`/`gen_proto` as raw `*mut ObjectHeader` / `*mut
    // ClosureHeader` locals across a dozen-plus allocating installs below.
    // None of those locals is a slot the collector rewrites, so a relocating
    // collection reached from one of this function's own allocations would
    // leave the rest of the build writing through from-space addresses —
    // exactly the invariant #7217 fixed for `populate_global_this_builtins`
    // ("a bootstrap that builds an IMMORTAL object graph through raw pointers
    // held across its own allocations must run in a NO-MOVE WINDOW").
    //
    // On the SAFEPOINT route this was unreachable: a back-edge poll only
    // fires while user JS runs, and this function runs none. It IS reachable
    // on the allocation-point route — this tower is lazily built ahead of
    // `populate_global_this_builtins` by `generator_prototype_ptr` /
    // `generator_function_prototype_of`, called from the codegen-emitted
    // `js_generator_attach_prototype` / `js_generator_attach_closure_prototype`
    // helpers on literally the FIRST `gen()` call in a program that has not
    // yet touched `globalThis`. See `gc::tests::lazy_intrinsic_towers` for the
    // gate: it arms a collection at the very next arena-block-crossing
    // allocation (this tower is far smaller than a block, so it cannot arm
    // one on its own) and asserts this function does not service it.
    let _no_move = crate::gc::GcSuppressScope::new();
    // The protocol holder owns its methods. The generator-family proof ends
    // at that holder, so births do not need its lazy Object parent.
    let (ctor_name, ctor_tag, inst_tag) = if is_async {
        (
            realm_async_generator_name!(name),
            "AsyncGeneratorFunction",
            "AsyncGenerator",
        )
    } else {
        (realm_generator_name!(name), "GeneratorFunction", "Generator")
    };
    let ctor = crate::closure::js_closure_alloc(
        crate::fn_info!(global_this_builtin_noop_thunk, 1; with_declared(1)),
        0,
    );
    // Realm intrinsics, built once: born old and never-move (O3), so the
    // method sites that answer from them are admitted before any minor.
    // Use the ordinary intrinsic installer with only the room these fixed
    // holders need. Old allocations cannot return spare capacity at fit time;
    // the installed keys and final shape still own the live inline bound.
    let proto = crate::realm_decl! { birth super::proto_room::alloc_builtin_prototype_with_room(3); realm { "%AsyncGeneratorFunctionPrototype%", extends = Function.prototype, members = { constructor, attrs = configurable; prototype = ref("%AsyncGeneratorPrototype%"), attrs = configurable; [Symbol.toStringTag] = "AsyncGeneratorFunction"; }; "%GeneratorFunctionPrototype%", extends = Function.prototype, members = { constructor, attrs = configurable; prototype = ref("%GeneratorPrototype%"), attrs = configurable; [Symbol.toStringTag] = "GeneratorFunction"; }; } };
    // SAFETY: the keyless newborn, unexposed, in this no-move window.
    unsafe { crate::object::shapes::stamp_born_prototype_root(proto) };
    let gen_proto =
        crate::realm_decl! { birth super::proto_room::alloc_builtin_prototype_with_room(5); realm { "%AsyncGeneratorPrototype%", extends = "%AsyncIteratorPrototype%", members = { constructor = ref("%AsyncGeneratorFunctionPrototype%"), attrs = configurable; next; return; throw; [Symbol.toStringTag] = "AsyncGenerator"; }, births = [Promise]; "%GeneratorPrototype%", extends = "%IteratorPrototype%", members = { constructor = ref("%GeneratorFunctionPrototype%"), attrs = configurable; next; return; throw; [Symbol.toStringTag] = "Generator"; }; } };
    // SAFETY: the keyless newborn, unexposed, in this no-move window.
    unsafe { crate::object::shapes::stamp_born_prototype_root(gen_proto) };
    if ctor.is_null() || proto.is_null() || gen_proto.is_null() {
        return;
    }
    let non_writable = super::super::PropertyAttrs::new(false, false, false);
    let configurable = super::super::PropertyAttrs::new(false, false, true);

    // --- %GeneratorFunction% constructor ---
    super::super::native_module::set_bound_native_closure_name(ctor, ctor_name);
    super::super::native_module::set_builtin_closure_length(ctor as usize, 1);
    super::super::set_builtin_property_attrs(ctor as usize, "name".to_string(), configurable);
    super::super::set_builtin_property_attrs(ctor as usize, "length".to_string(), configurable);
    set_intrinsic_data_prop(
        ctor as *mut ObjectHeader,
        "prototype",
        crate::value::js_nanbox_pointer(proto as i64),
        non_writable,
    );

    // --- %Generator% (= %GeneratorFunction.prototype%) ---
    set_intrinsic_data_prop(
        proto,
        "constructor",
        crate::value::js_nanbox_pointer(ctor as i64),
        configurable,
    );
    set_intrinsic_data_prop(
        proto,
        "prototype",
        crate::value::js_nanbox_pointer(gen_proto as i64),
        configurable,
    );
    set_intrinsic_to_string_tag(proto, ctor_tag);

    // --- %Generator.prototype% ---
    set_intrinsic_data_prop(
        gen_proto,
        "constructor",
        crate::value::js_nanbox_pointer(proto as i64),
        configurable,
    );
    let (next_info, return_info, throw_info) = if is_async {
        (
            crate::fn_info!(#[realm("%AsyncGeneratorPrototype%.next")] export crate::object::global_this::generator::async_generator_proto_next_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            crate::fn_info!(#[realm("%AsyncGeneratorPrototype%.return")] export crate::object::global_this::generator::async_generator_proto_return_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            crate::fn_info!(#[realm("%AsyncGeneratorPrototype%.throw")] export crate::object::global_this::generator::async_generator_proto_throw_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        )
    } else {
        (
            crate::fn_info!(#[realm("%GeneratorPrototype%.next")] export crate::object::global_this::generator::generator_proto_next_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            crate::fn_info!(#[realm("%GeneratorPrototype%.return")] export crate::object::global_this::generator::generator_proto_return_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            crate::fn_info!(#[realm("%GeneratorPrototype%.throw")] export crate::object::global_this::generator::generator_proto_throw_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        )
    };
    for (name, info, key) in [
        (
            "next",
            next_info,
            super::super::runtime_layouts::BP_ATOM_NEXT.string,
        ),
        (
            "return",
            return_info,
            super::super::runtime_layouts::BP_ATOM_RETURN.string,
        ),
        (
            "throw",
            throw_info,
            super::super::runtime_layouts::BP_ATOM_THROW.string,
        ),
    ] {
        install_proto_method_with_key(gen_proto, name, info, 1, key);
    }
    // `%AsyncGenerator.prototype%` inherits `[Symbol.asyncIterator]` from
    // `%AsyncIteratorPrototype%` and `%Generator.prototype%` inherits
    // `[Symbol.iterator]` (and the helper methods) from `%IteratorPrototype%`,
    // both returning `this`. `for await (x of gen())` over an async-generator
    // *method instance* resolves the async iterator through that parent;
    // `js_get_async_iterator` / `js_get_iterator` pass the receiver as `this`,
    // so the thunk returns the generator instance (#6696).
    if is_async {
        // Reflection reaches this parent with two `Object.getPrototypeOf`
        // calls from an async generator function's `.prototype`.
        let async_iterator_proto = crate::realm_decl! { birth crate::object::object_alloc_prototype_old(0, 0); realm { "%AsyncIteratorPrototype%", members = { [Symbol.asyncIterator]; [Symbol.asyncDispose]; }, births = [Promise]; } };
        // SAFETY: the keyless newborn, unexposed, in this no-move window.
        unsafe { crate::object::shapes::stamp_born_prototype_root(async_iterator_proto) };
        install_proto_symbol_self_method(
            async_iterator_proto,
            "asyncIterator",
            "[Symbol.asyncIterator]",
            crate::fn_info!(#[realm("%AsyncIteratorPrototype%[\"@@asyncIterator\"]")] export crate::object::global_this::generator::async_generator_proto_async_iterator_thunk, 1; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        );
        crate::symbol::install_async_dispose(
            crate::value::js_nanbox_pointer(async_iterator_proto as i64),
            crate::fn_info!(#[realm("%AsyncIteratorPrototype%[\"@@asyncDispose\"]")] export crate::object::global_this::generator::async_iterator_dispose, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
            "[Symbol.asyncDispose]",
            false,
        );
        let parent_bits = crate::value::js_nanbox_pointer(async_iterator_proto as i64).to_bits();
        super::super::prototype_chain::object_set_static_prototype(gen_proto as usize, parent_bits);
    } else {
        // Class-default link, like the built-in iterator families
        // (`iterator_prototypes::chain_to`): an intrinsic chain, not a user
        // reparenting.
        let parent = crate::object::iterator_ctor::iterator_prototype_object();
        let parent_bits = crate::value::js_nanbox_pointer(parent as i64).to_bits();
        super::super::prototype_chain::object_link_class_default_prototype(
            gen_proto as usize,
            parent_bits,
        );
    }
    set_intrinsic_to_string_tag(gen_proto, inst_tag);

    // SAFETY: both holders are live and unexposed in this no-move window.
    unsafe {
        super::proto_room::fit_builtin_prototype(proto);
        super::proto_room::fit_builtin_prototype(gen_proto);
    }

    // SAFETY: `proto` is the live, just-built %(Async)GeneratorFunction.prototype%.
    unsafe {
        crate::object::proto_validity::assign_intrinsic_prototype_serial(
            proto as usize,
            if is_async {
                crate::closure::shape::INTRINSIC_SERIAL_ASYNC_GENERATOR_FUNCTION
            } else {
                crate::closure::shape::INTRINSIC_SERIAL_GENERATOR_FUNCTION
            },
        );
    }
    // DEC 250: from here on the program cannot replace, delete or redefine
    // `next`/`return`/`throw`/`@@toStringTag` here (`constructor` stays
    // patchable; adds stay open).
    // SAFETY: the live, fully built prototype, unexposed until the stores below.
    unsafe { crate::object::builtin_proto::seal_generator_prototype(gen_proto, is_async) };
    ctor_slot.store(ctor as i64, Ordering::Release);
    proto_slot.store(proto as i64, Ordering::Release);
    gen_proto_slot.store(gen_proto as i64, Ordering::Release);
}

/// Build both generator intrinsic towers. Idempotent within the current
/// agent; called during its global bootstrap or by the lazy accessors. (#3664)
#[cfg(test)]
pub(crate) fn ensure_generator_intrinsics() {
    use crate::closure::shape::FunctionProtoKind;
    ensure_function_kind_tower(FunctionProtoKind::AsyncFunction);
    ensure_function_kind_tower(FunctionProtoKind::Generator);
    ensure_function_kind_tower(FunctionProtoKind::AsyncGenerator);
}

/// Build `kind`'s intrinsic tower on its first observation. Nothing builds a
/// tower at start-up: an unborn tower is unwritten by construction
/// ([`function_kind_prototype_unwritten`]). A tower born after the realm's
/// `Function` is installed wires and seals itself here; one born before is
/// wired by the bootstrap ([`wire_function_intrinsic_parents`]).
#[inline]
pub(crate) fn ensure_function_kind_tower(kind: crate::closure::shape::FunctionProtoKind) {
    use crate::closure::shape::FunctionProtoKind;
    let ctor_slot = match kind {
        FunctionProtoKind::Function => return,
        FunctionProtoKind::AsyncFunction => crate::object::ASYNC_FUNCTION_INTRINSIC_PTR.erase(),
        FunctionProtoKind::Generator => crate::object::GENERATOR_FUNCTION_INTRINSIC_PTR.erase(),
        FunctionProtoKind::AsyncGenerator => {
            crate::object::ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR.erase()
        }
    };
    if ctor_slot.load(Ordering::Acquire) == 0 {
        build_function_kind_tower(kind);
    }
}

#[cold]
#[inline(never)]
fn build_function_kind_tower(kind: crate::closure::shape::FunctionProtoKind) {
    use crate::closure::shape::FunctionProtoKind;
    {
        // A realm intrinsic is the runtime's, whichever init first asks (SNAP census).
        let _realm = crate::snap_census::realm_build();
        match kind {
            FunctionProtoKind::Function => return,
            FunctionProtoKind::AsyncFunction => build_async_function_tower(),
            FunctionProtoKind::Generator => build_generator_tower(
                false,
                crate::object::GENERATOR_FUNCTION_INTRINSIC_PTR.erase(),
                crate::object::GENERATOR_INTRINSIC_PROTO_PTR.erase(),
                crate::object::GENERATOR_PROTOTYPE_PTR.erase(),
            ),
            FunctionProtoKind::AsyncGenerator => build_generator_tower(
                true,
                crate::object::ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR.erase(),
                crate::object::ASYNC_GENERATOR_INTRINSIC_PROTO_PTR.erase(),
                crate::object::ASYNC_GENERATOR_PROTOTYPE_PTR.erase(),
            ),
        }
    }
    // Born after the bootstrap installed `Function`: complete the parents now.
    // Before it, the bootstrap's wiring pass completes them.
    if crate::value::JSValue::from_bits(super::builtin_constructor_value("Function").to_bits())
        .is_pointer()
    {
        wire_function_kind_parents(kind);
    }
}

#[cfg(test)]
#[path = "generator_shape_tests.rs"]
mod generator_shape_tests;

/// `next` / `return` / `throw` method infos of `%Generator.prototype%`
/// (`is_async == false`) or `%AsyncGenerator.prototype%`, shared by the
/// native-host realm factory so both graphs run the same thunks.
#[cfg(feature = "native-host-objects")]
pub(crate) fn generator_method_infos(
    is_async: bool,
) -> [&'static crate::closure::JsFunctionInfo; 3] {
    if is_async {
        [
            // SAFETY: fn_info! yields a pointer to a static.
            unsafe {
                &*crate::fn_info!(async_generator_proto_next_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
            },
            // SAFETY: fn_info! yields a pointer to a static.
            unsafe {
                &*crate::fn_info!(async_generator_proto_return_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
            },
            // SAFETY: fn_info! yields a pointer to a static.
            unsafe {
                &*crate::fn_info!(async_generator_proto_throw_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
            },
        ]
    } else {
        [
            // SAFETY: fn_info! yields a pointer to a static.
            unsafe {
                &*crate::fn_info!(generator_proto_next_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
            },
            // SAFETY: fn_info! yields a pointer to a static.
            unsafe {
                &*crate::fn_info!(generator_proto_return_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
            },
            // SAFETY: fn_info! yields a pointer to a static.
            unsafe {
                &*crate::fn_info!(generator_proto_throw_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
            },
        ]
    }
}

/// `%AsyncIteratorPrototype%[Symbol.asyncIterator]` (returns `this`).
#[cfg(feature = "native-host-objects")]
pub(crate) fn async_iterator_self_info() -> &'static crate::closure::JsFunctionInfo {
    // SAFETY: fn_info! yields a pointer to a static.
    unsafe { &*crate::fn_info!(async_generator_proto_async_iterator_thunk, 1; with_declared(0)) }
}
