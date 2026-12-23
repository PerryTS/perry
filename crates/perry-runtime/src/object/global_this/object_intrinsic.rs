use super::*;

/// A realm's `%Object%` constructor and `%Object.prototype%`.
type ObjectPair = (*mut crate::closure::ClosureHeader, *mut ObjectHeader);

crate::perry_thread_local! {
    /// Set while THIS thread builds its `%Object%` / `%Object.prototype%`.
    /// The build stores into the objects it creates, and the store path asks
    /// "is this receiver %Object.prototype%?", which lands back in
    /// [`ensure_object_intrinsics`]. That nested question has an honest answer
    /// without building: the intrinsic does not exist yet, so nothing is it.
    static OBJECT_INTRINSICS_BUILDING: std::sync::atomic::AtomicBool =
        const { std::sync::atomic::AtomicBool::new(false) };
}

/// This realm's `%Object%` constructor and `%Object.prototype%`, built on
/// first use, complete: the constructor with its statics (`keys`, `create`,
/// `getPrototypeOf`, ...), `name`/`length`, and a non-writable `prototype`;
/// the prototype with `constructor` and its methods (`toString`,
/// `hasOwnProperty`, `__proto__`, ...).
///
/// Nothing here reads `globalThis`. A declared class's prototype object has
/// `%Object.prototype%` as its `[[Prototype]]`, and so does every ordinary
/// object; reaching it through `globalThis.Object` made the first class
/// materialization build the whole realm global (several hundred builtins,
/// ~50M instructions) for one pointer. `populate_global_this_builtins`
/// ADOPTS these two objects as `globalThis.Object` / `Object.prototype`, so
/// there is exactly one of each per realm whichever side asks first.
///
/// Both are rooted in `scan_object_cache_roots_mut` and the prototype's
/// address is memoized in the `Object.prototype` row of the per-thread
/// prototype-address cache, like the other realm intrinsics.
///
/// Returns null pointers only while this thread is inside the build itself
/// (see [`OBJECT_INTRINSICS_BUILDING`]) or if an allocation failed.
pub(crate) fn ensure_object_intrinsics() -> ObjectPair {
    let loaded = || {
        (
            crate::object::OBJECT_INTRINSIC_PTR.load(Ordering::Acquire),
            crate::object::OBJECT_INTRINSIC_PROTO_PTR.load(Ordering::Acquire),
        )
    };
    let (ctor, proto) = loaded();
    if ctor != 0 && proto != 0 {
        return (ctor as *mut _, proto as *mut _);
    }
    // This bootstrap can precede globalThis (and js_gc_init on a worker or
    // native caller). Register the intrinsic and runtime-handle scanners
    // before publishing roots, just as the realm-global bootstrap does.
    crate::gc::ensure_gc_initialized();
    if OBJECT_INTRINSICS_BUILDING.with(|b| b.swap(true, Ordering::AcqRel)) {
        return (std::ptr::null_mut(), std::ptr::null_mut());
    }
    // `ensure_object_prototype_shape` may have installed a shape-only sentinel
    // for allocation-free prototype-chain proofs. It was never observable as
    // the intrinsic; retire its two roots before building the complete pair.
    // The build runs under `GcSuppressScope`, so the sentinel cannot move or be
    // collected in the rootless interval.
    if ctor == 0 && proto != 0 {
        crate::object::OBJECT_INTRINSIC_PROTO_PTR.store(0, Ordering::Release);
        crate::array::forget_object_prototype_intrinsic();
    }
    // %Object% and %Object.prototype% are the realm's, whichever init first
    // reads them (SNAP census, design §2.10.20).
    let _realm = crate::snap_census::realm_build();
    // The runtime's own definition, whichever operation reaches it first: as
    // program writes, its installs of names the program uses (`__proto__`)
    // would seal it shadowed and withdraw `Pristine` from every family.
    let built = crate::object::own_override::as_builtin_definition(build_object_intrinsics);
    if let Some((ctor, proto)) = built {
        crate::object::OBJECT_INTRINSIC_PTR.store(ctor as i64, Ordering::Release);
        crate::object::OBJECT_INTRINSIC_PROTO_PTR.store(proto as i64, Ordering::Release);
        crate::array::note_object_prototype_intrinsic(proto as usize);
        // Complete: every later write to it is the program's.
        crate::object::builtin_proto::seal_built_intrinsic(
            crate::object::builtin_proto::BuiltinProto::Object,
            proto,
        );
    }
    OBJECT_INTRINSICS_BUILDING.with(|b| b.store(false, Ordering::Release));
    built.unwrap_or((std::ptr::null_mut(), std::ptr::null_mut()))
}

/// R-UNBORN-PROTO-MISS: is `key` no property of this realm's
/// `%Object.prototype%`, decided without birthing it?
///
/// `true` only while `%Object%` is unborn (its constructor word is 0) and the
/// static layout the prototype is born on (`runtime_layouts::OBJECT_PROTOTYPE`)
/// lists no key of `key`'s hash. Every route to a reference of the prototype
/// births it first ([`ensure_object_intrinsics`]), so an unborn prototype is
/// an unwritten one: its own keys will be exactly its layout's, and its
/// [[Prototype]] is null. A key the layout does not list is therefore absent
/// on it and on the whole chain past it. A listed hash may be the key, and
/// that read births the prototype as before. The shape-only stand-in
/// ([`ensure_object_prototype_shape`]) leaves the constructor word 0; it holds
/// only `__proto__`, a listed key, so it answers no unlisted key either.
///
/// # Safety
/// `key` is a live string.
pub(crate) unsafe fn unborn_object_prototype_lacks(key: *const crate::StringHeader) -> bool {
    if key.is_null() || crate::object::OBJECT_INTRINSIC_PTR.load(Ordering::Acquire) != 0 {
        return false;
    }
    let hash = if crate::string::is_property_atom(key) {
        crate::string::property_atom_hash(key)
    } else {
        crate::object::key_bytes_hash(crate::string::string_data(key), (*key).byte_len as usize)
    };
    unborn_object_prototype_lacks_hash(hash)
}

/// [`unborn_object_prototype_lacks`] for a string key given by its key hash
/// (`key_bytes_hash`, the FNV-1a hash the layout's atoms carry).
#[inline]
pub(crate) fn unborn_object_prototype_lacks_hash(hash: u64) -> bool {
    crate::object::OBJECT_INTRINSIC_PTR.load(Ordering::Acquire) == 0
        && !crate::object::runtime_layouts::OBJECT_PROTOTYPE::ATOMS
            .iter()
            .any(|atom| atom.1 == hash)
}

/// A shape-owned stand-in for an as-yet unmaterialized `%Object.prototype%`.
///
/// Ordinary objects name the realm default prototype in their ShapeId before
/// any observable use has to allocate the intrinsic. A store proof still has
/// to account for Annex B's inherited `__proto__` accessor, but constructing
/// the complete intrinsic just to inspect that fact allocates its constructor
/// and method closures. Keep the blocking property as an accessor entry on a
/// real shaped object instead. The ordinary prototype accessors never expose
/// this sentinel: [`ensure_object_intrinsics`] replaces it with the complete
/// pair before returning an observable prototype.
pub(crate) fn ensure_object_prototype_shape() -> *mut ObjectHeader {
    let current = crate::object::OBJECT_INTRINSIC_PROTO_PTR.load(Ordering::Acquire);
    if current != 0 {
        return current as *mut ObjectHeader;
    }
    // The shape-only sentinel also lives in the intrinsic root cache.
    crate::gc::ensure_gc_initialized();
    if OBJECT_INTRINSICS_BUILDING.with(|b| b.swap(true, Ordering::AcqRel)) {
        return std::ptr::null_mut();
    }

    // No collection may see the raw object before the intrinsic root is
    // published. Unlike the complete intrinsic this sentinel is not immortal:
    // replacing the root lets the next collection reclaim it.
    // The stand-in is the realm's as the intrinsic is (SNAP census).
    let _realm = crate::snap_census::realm_build();
    let _no_move = crate::gc::GcSuppressScope::new();
    let proto = js_object_alloc(0, 0);
    if !proto.is_null() {
        let key = crate::string::js_string_from_bytes(b"__proto__".as_ptr(), 9);
        js_object_set_field_by_name(proto, key, f64::from_bits(crate::value::TAG_UNDEFINED));
        super::super::set_builtin_accessor_descriptor(
            proto as usize,
            "__proto__".to_string(),
            super::super::AccessorDescriptor { get: 0, set: 0 },
            crate::object::PropertyAttrs::new(true, false, true),
        );
        crate::object::OBJECT_INTRINSIC_PROTO_PTR.store(proto as i64, Ordering::Release);
        crate::array::note_object_prototype_intrinsic(proto as usize);
    }
    OBJECT_INTRINSICS_BUILDING.with(|b| b.store(false, Ordering::Release));
    proto
}

/// The `%Object%` / `%Object.prototype%` pair for the realm whose global is
/// `global`: this thread's own pair (see [`ensure_object_intrinsics`]) when
/// `global` is the thread's realm global, a fresh pair for any other realm
/// (a `vm` context or an eval realm), whose intrinsics are its own.
// Inlined into the population (its one-pass copy and its phase copy), as it was
// when the population was its only caller.
#[inline(always)]
pub(crate) fn object_intrinsics_for_realm(global: *mut ObjectHeader) -> ObjectPair {
    if is_thread_realm_global(global) {
        return ensure_object_intrinsics();
    }
    build_object_intrinsics().unwrap_or((std::ptr::null_mut(), std::ptr::null_mut()))
}

/// `%Object.prototype%` as NaN-boxed pointer bits, built on first use.
pub(crate) fn object_prototype_intrinsic_bits() -> Option<u64> {
    let (_, proto) = ensure_object_intrinsics();
    (!proto.is_null()).then(|| crate::value::js_nanbox_pointer(proto as i64).to_bits())
}

fn build_object_intrinsics() -> Option<ObjectPair> {
    // The same no-move window and immortal-layout scope as the realm
    // bootstrap (see `populate_global_this_builtins`): the constructor and
    // prototype are held as raw pointers across every allocating install
    // below, and both live for the life of the realm.
    let _no_move = crate::gc::GcSuppressScope::new();
    let closure_ptr = super::super::global_this_tables::alloc_builtin_constructor(
        super::super::global_this_tables::BuiltinConstructorIdentity::Object,
    );
    if closure_ptr.is_null() {
        return None;
    }
    // Born on its static layout (`runtime_layouts::OBJECT_PROTOTYPE`): every
    // own key and its null [[Prototype]] are layout facts, and the population
    // below fills the declared slots. Born old and never-move (O3,
    // `gc::never_move`): the terminal of most inherited and absent reads.
    // SAFETY: a registered runtime descriptor with a null prototype.
    let proto_obj = unsafe {
        crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
            crate::object::runtime_layouts::OBJECT_PROTOTYPE::desc(),
            0,
        ); realm { Object.prototype, members = { constructor; __defineGetter__; __defineSetter__; hasOwnProperty; __lookupGetter__; __lookupSetter__; isPrototypeOf; propertyIsEnumerable; toString; valueOf; __proto__ = accessor(get = "Object.prototype.__proto__.<get>", set = "Object.prototype.__proto__.<set>"); toLocaleString; }; } }
    };
    if proto_obj.is_null() {
        return None;
    }
    let ctor_value = crate::value::js_nanbox_pointer(closure_ptr as i64);
    install_builtin_constructor_statics(
        "Object",
        closure_ptr,
        Some(crate::value::js_nanbox_pointer(proto_obj as i64)),
    );
    let ctor_key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
    super::super::define_builtin_data_property(
        proto_obj,
        ctor_key,
        ctor_value,
        "constructor".to_string(),
        super::super::PropertyAttrs::new(true, false, true),
    );
    populate_builtin_prototype_methods("Object", proto_obj);
    Some((closure_ptr, proto_obj))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_a_fresh_thread(body: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(body)
            .expect("spawn object-intrinsic test thread")
            .join()
            .expect("object-intrinsic test thread panicked");
    }

    /// A declared class's prototype reaches %Object.prototype% without
    /// building the realm global, and the realm global then adopts the very
    /// same %Object% / %Object.prototype% rather than building a second pair.
    #[test]
    fn object_prototype_is_built_without_the_realm_global_and_adopted_by_it() {
        on_a_fresh_thread(|| {
            assert!(!crate::object::global_this_is_materialized());
            let class_parent = crate::object::class_registry::global_object_prototype_bits()
                .expect("%Object.prototype% for a class prototype");
            let default_parent = crate::object::prototype_chain::default_object_prototype_bits()
                .expect("%Object.prototype% for an ordinary object");
            assert_eq!(class_parent, default_parent);
            assert!(
                !crate::object::global_this_is_materialized(),
                "reaching %Object.prototype% built the realm global"
            );
            let (ctor, proto) = ensure_object_intrinsics();
            let proto_addr = proto as usize;
            assert_eq!(
                crate::array::object_prototype_addr_if_resolved(),
                proto_addr
            );
            assert!(crate::array::object_prototype_addr_matches(proto_addr));
            // Every constructor own property, including prototype, fits the
            // initial bag. Prototype-chain reads must not gain a spill just
            // because length/name now carry their attributes in that bag.
            let layout = unsafe { crate::closure::props::shape_descriptor(ctor as usize) }
                .expect("constructor own-property shape");
            assert!(layout.live_inline_slot_count >= layout.logical_key_count);
            // Complete before any realm global: statics, prototype methods.
            let keys = crate::closure::closure_get_dynamic_prop(ctor as usize, "keys");
            assert!(
                JSValue::from_bits(keys.to_bits()).is_pointer(),
                "Object.keys missing"
            );
            let has_own = crate::string::js_string_from_bytes(b"hasOwnProperty".as_ptr(), 14);
            let method = js_object_get_field_by_name(proto, has_own);
            assert!(method.is_pointer(), "hasOwnProperty missing");

            crate::object::js_get_global_this();
            let global_object = crate::object::builtin_value_core("Object");
            let (ctor_now, proto_now) = ensure_object_intrinsics();
            assert_eq!(
                global_object.to_bits(),
                crate::value::js_nanbox_pointer(ctor_now as i64).to_bits(),
                "globalThis.Object is not the intrinsic"
            );
            let global_proto =
                crate::closure::closure_get_dynamic_prop(ctor_now as usize, "prototype");
            assert_eq!(
                global_proto.to_bits(),
                crate::value::js_nanbox_pointer(proto_now as i64).to_bits()
            );
            assert_eq!(crate::array::object_prototype_addr(), proto_now as usize);
        });
    }
    fn intrinsic_born() -> bool {
        crate::object::OBJECT_INTRINSIC_PTR.load(Ordering::Acquire) != 0
    }

    fn read(obj: *mut ObjectHeader, name: &[u8]) -> JSValue {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        js_object_get_field_by_name(obj, key)
    }

    /// Whether a member call's read can run code is answered without birthing
    /// the receiver's builtin prototype chain: an unborn chain is unwritten.
    #[test]
    fn a_member_call_question_births_no_builtin_prototype() {
        on_a_fresh_thread(|| {
            let runs_code = crate::object::method_call::member_read_runs_code;
            let array = crate::array::js_array_alloc(2);
            let bytes = crate::buffer::js_uint8array_from_array(array);
            for receiver in [
                crate::value::js_nanbox_pointer(array as i64),
                crate::value::js_nanbox_pointer(bytes as i64),
                1.5,
            ] {
                for name in [&b"slice"[..], b"toString", b"m"] {
                    assert!(!unsafe { runs_code(receiver, name) });
                }
            }
            assert!(!intrinsic_born(), "the question birthed %Object%");
        });
    }

    /// The same question once `%Object.prototype%` is born, and for the kinds
    /// whose [[Prototype]] the walk steps over: no family is born by it, and a
    /// getter on a prototype of the program is still found.
    #[test]
    fn a_member_call_question_steps_over_unborn_families() {
        use crate::object::BuiltinConstructorIdentity as I;
        extern "C" fn getter(
            _closure: *const crate::closure::ClosureHeader,
            _this: crate::closure::JsThis,
        ) -> f64 {
            1.0
        }
        on_a_fresh_thread(|| {
            let cell = |addr: usize| crate::value::js_nanbox_pointer(addr as i64);
            let _no_move = crate::gc::GcSuppressScope::new();
            let runs_code = crate::object::method_call::member_read_runs_code;
            let array = crate::array::js_array_alloc(2);
            let text = crate::string::js_string_from_bytes(b"text".as_ptr(), 4);
            let receivers = [
                cell(crate::map::js_map_alloc(4) as usize),
                cell(crate::set::js_set_alloc(4) as usize),
                cell(crate::error::js_typeerror_new(text) as usize),
                cell(crate::buffer::js_uint8array_from_array(array) as usize),
                cell(array as usize),
                cell(crate::object::js_object_alloc(0, 0) as usize),
                cell(crate::closure::js_closure_alloc(
                    crate::fn_info!(getter, 0; with_declared(0)),
                    0,
                ) as usize),
                crate::value::js_nanbox_string(text as i64),
                f64::from_bits(crate::value::TAG_TRUE),
                1.5,
            ];
            let families = [
                I::Map,
                I::Set,
                I::Error,
                I::TypeError,
                I::Uint8Array,
                I::Array,
                I::String,
                I::Boolean,
                I::Number,
            ];
            let unborn = || {
                families
                    .iter()
                    .all(|&f| crate::array::intrinsic_prototype_addr_if_bound(f) == 0)
            };
            let ask = |name: &[u8]| receivers.map(|r| unsafe { runs_code(r, name) });
            assert_eq!(ask(b"values"), [false; 10]);
            assert!(!intrinsic_born() && unborn(), "a question birthed a family");

            let (_, prototype) = super::ensure_object_intrinsics();
            assert_eq!(ask(b"values"), [false; 10]);
            assert!(unborn(), "a question birthed a family");

            // A program getter further up the chain is still found, past an
            // object with the default link and on a builtin receiver alike.
            let program = cell(crate::object::js_object_alloc(0, 0) as usize);
            let key = crate::string::js_string_from_bytes(b"zz".as_ptr(), 2);
            crate::object::object_ops::js_object_define_get_accessor(
                program,
                crate::value::js_nanbox_string(key as i64),
                receivers[6],
            );
            let object = cell(crate::object::js_object_alloc(0, 0) as usize);
            for receiver in [object, receivers[0]] {
                assert!(!unsafe { runs_code(receiver, b"zz") });
                crate::object::js_object_set_prototype_of(receiver, program);
                assert!(unsafe { runs_code(receiver, b"zz") });
                assert!(!unsafe { runs_code(receiver, b"slice") });
            }
            assert_eq!(ask(b"zz")[1..], [false; 9]);
        });
    }

    /// R-UNBORN-PROTO-MISS: a miss on a key `%Object.prototype%`'s layout
    /// does not list answers undefined and births nothing; a listed key
    /// births the prototype and reads its method.
    #[test]
    fn unlisted_miss_on_unborn_object_prototype_births_nothing() {
        on_a_fresh_thread(|| {
            assert!(!crate::object::global_this_is_materialized());
            assert!(!intrinsic_born());
            let obj = js_object_alloc(0, 0);
            for name in [
                &b"allowNegative"[..],
                b"foo",
                b"toJSON",
                b"then",
                b"length",
                b"0",
            ] {
                assert!(read(obj, name).is_undefined(), "unlisted key read a value");
            }
            assert!(!intrinsic_born(), "an unlisted miss birthed %Object%");
            assert!(!crate::object::global_this_is_materialized());
            // The shape-only stand-in leaves %Object% unborn: still no birth.
            assert!(!ensure_object_prototype_shape().is_null());
            assert!(read(obj, b"allowNegative").is_undefined());
            assert!(
                !intrinsic_born(),
                "a miss past the stand-in birthed %Object%"
            );
            // A listed key births the prototype and answers from it.
            assert!(read(obj, b"toString").is_pointer(), "toString missing");
            assert!(intrinsic_born(), "a listed key did not birth %Object%");
        });
    }

    /// A key added to the born `%Object.prototype%` through the runtime's own
    /// define (the route a program write takes once the prototype is born) is
    /// found by a miss on an ordinary object, before and after an earlier
    /// unlisted miss answered from the unborn prototype.
    #[test]
    fn key_added_to_the_born_object_prototype_is_found_by_a_miss() {
        on_a_fresh_thread(|| {
            let obj = js_object_alloc(0, 0);
            assert!(read(obj, b"unbornAdded").is_undefined());
            assert!(!intrinsic_born(), "an unlisted miss birthed %Object%");
            // Any route to a reference of the prototype births it first.
            let (_, proto) = ensure_object_intrinsics();
            assert!(intrinsic_born());
            assert!(read(obj, b"unbornAdded").is_undefined());
            let name = crate::string::js_string_from_bytes(b"unbornAdded".as_ptr(), 11);
            crate::object::own_override::as_builtin_definition(|| {
                js_object_set_field_by_name(proto, name, 5.0)
            });
            assert_eq!(
                read(obj, b"unbornAdded").bits(),
                5.0f64.to_bits(),
                "the added key is not found"
            );
            let other = js_object_alloc(0, 0);
            assert_eq!(read(other, b"unbornAdded").bits(), 5.0f64.to_bits());
        });
    }

    /// The rule's premise: the born `%Object.prototype%` has exactly the own
    /// keys its static layout lists, so a key outside the layout is absent
    /// on the born object as it was on the unborn one.
    #[test]
    fn born_object_prototype_own_keys_are_its_layout_keys() {
        on_a_fresh_thread(|| {
            let (_, proto) = ensure_object_intrinsics();
            assert!(!proto.is_null());
            let names = crate::object::js_object_get_own_property_names(
                crate::value::js_nanbox_pointer(proto as i64),
            );
            let arr =
                crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader;
            let mut own: Vec<Vec<u8>> = (0..crate::array::js_array_length(arr))
                .map(|i| {
                    let v = crate::array::js_array_get(arr, i);
                    let s = v.as_string_ptr();
                    unsafe {
                        std::slice::from_raw_parts(
                            crate::string::string_data(s),
                            (*s).byte_len as usize,
                        )
                        .to_vec()
                    }
                })
                .collect();
            let mut declared: Vec<Vec<u8>> =
                crate::object::runtime_layouts::OBJECT_PROTOTYPE::ATOMS
                    .iter()
                    .map(|atom| unsafe {
                        crate::object::layout_desc::atom_bytes(atom.0)
                            .expect("a string atom")
                            .to_vec()
                    })
                    .collect();
            own.sort();
            declared.sort();
            assert_eq!(
                own, declared,
                "born %Object.prototype% keys differ from its layout"
            );
            let sarr = unsafe {
                crate::symbol::js_object_get_own_property_symbols(crate::value::js_nanbox_pointer(
                    proto as i64,
                ))
            } as *const crate::array::ArrayHeader;
            assert_eq!(
                crate::array::js_array_length(sarr),
                0,
                "%Object.prototype% has symbol keys"
            );
        });
    }

    #[test]
    fn borrowed_object_constructor_method_reads_its_live_prototype() {
        on_a_fresh_thread(|| {
            crate::object::js_get_global_this();
            let (ctor, proto) = ensure_object_intrinsics();
            let name = crate::string::js_string_from_bytes(b"hasOwnProperty".as_ptr(), 14);
            let ctor_value = crate::value::js_nanbox_pointer(ctor as i64);
            assert_eq!(
                crate::object::js_object_has_own(
                    ctor_value,
                    crate::value::js_nanbox_string(name as i64)
                )
                .to_bits(),
                crate::value::TAG_FALSE
            );
            let original = crate::proxy::js_reflect_get(
                ctor_value,
                crate::value::js_nanbox_string(name as i64),
                ctor_value,
            );
            let inherited = js_object_get_field_by_name(proto, name);
            assert_eq!(original.to_bits(), inherited.bits());
            // Decision 250: Object.prototype is sealed, so a program store
            // cannot replace hasOwnProperty. The point here is the read path
            // (the live prototype is read, not a copy), so the replacement
            // is a runtime definition, as for a builtin.
            crate::object::own_override::as_builtin_definition(|| {
                js_object_set_field_by_name(proto, name, 917.0)
            });
            let current = crate::proxy::js_reflect_get(
                ctor_value,
                crate::value::js_nanbox_string(name as i64),
                ctor_value,
            );
            assert_eq!(current, 917.0);
        });
    }
}
