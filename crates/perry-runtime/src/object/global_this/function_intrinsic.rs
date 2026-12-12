use super::*;

crate::perry_thread_local! {
    /// Set while THIS thread births its `%Function%` family. A member install
    /// of that birth that asks for `%Function.prototype%` (a method closure
    /// whose [[Prototype]] it is) gets 0, as it did inside realm setup: the
    /// intrinsic is not published yet, so nothing is it.
    static FUNCTION_INTRINSICS_BUILDING: std::sync::atomic::AtomicBool =
        const { std::sync::atomic::AtomicBool::new(false) };
}

/// This realm's `%Function.prototype%`, its family born on first use without
/// the realm global: the `%Function%` constructor and its prototype, complete
/// (statics, `name`/`length`, `constructor`, `apply`/`bind`/`call`/...), by
/// the same `birth_family` the population runs, with `%Object.prototype%`
/// ([`ensure_object_intrinsics`]) as the prototype's [[Prototype]].
///
/// Nothing here reads `globalThis`. Every function has `%Function.prototype%`
/// as its [[Prototype]] from birth, and a class value is a function: reaching
/// it through the realm global made the first class value build all of
/// realm phase A for one pointer. The population ADOPTS this family
/// (its `Function` row binds the constructor born here and births nothing),
/// so there is one `%Function%` per realm whichever side asks first. A `vm`
/// or eval realm births its own family into its own global (R-V).
///
/// Published as a birth of the thread's realm: `FUNCTION_PROTOTYPE_PTR`
/// (rooted), the realm's [[Intrinsics]] entry, the `Function.prototype`
/// row of the prototype-address cache (its identity readers answer before
/// the realm global exists), and sealed at once (`seal_built_intrinsic`): a
/// program write that reaches it before the realm seal (`C.__proto__.x = 1`)
/// is the program's.
///
/// Returns null only while this thread is inside the birth itself (see
/// [`FUNCTION_INTRINSICS_BUILDING`]) or if an allocation failed.
pub(crate) fn ensure_function_intrinsics() -> *mut ObjectHeader {
    let loaded = || {
        crate::closure::shape::FUNCTION_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader
    };
    let proto = loaded();
    if !proto.is_null() {
        return proto;
    }
    // As for %Object%: this birth can precede globalThis (and js_gc_init).
    crate::gc::ensure_gc_initialized();
    if FUNCTION_INTRINSICS_BUILDING.with(|b| b.swap(true, Ordering::AcqRel)) {
        return std::ptr::null_mut();
    }
    // The population births Object before Function; so does this birth.
    let _ = ensure_object_intrinsics();
    // The realm's, whichever init first reads it (SNAP census, §2.10.20).
    let _realm = crate::snap_census::realm_build();
    {
        // The population's no-move window: the constructor and prototype are
        // held raw across every allocating install of the birth.
        let _no_move = crate::gc::GcSuppressScope::new();
        crate::object::own_override::as_builtin_definition(|| {
            let identity = crate::object::BuiltinConstructorIdentity::Function;
            let ctor = super::super::global_this_tables::alloc_builtin_constructor(identity);
            if ctor.is_null() {
                return;
            }
            let mut state = super::populate::FamilyBirthState {
                error_ctor_bits: None,
                error_proto_bits: None,
                typed_array_intrinsic_ctor: std::ptr::null_mut(),
            };
            super::populate::birth_family(
                identity.declaration(),
                ctor,
                true,
                &|| std::ptr::null_mut(),
                &mut state,
            );
            let proto = loaded();
            crate::array::note_prototype_addr_row(identity, proto as usize);
            crate::object::builtin_proto::seal_built_intrinsic(
                crate::object::builtin_proto::BuiltinProto::Function,
                proto,
            );
        });
    }
    FUNCTION_INTRINSICS_BUILDING.with(|b| b.store(false, Ordering::Release));
    loaded()
}
