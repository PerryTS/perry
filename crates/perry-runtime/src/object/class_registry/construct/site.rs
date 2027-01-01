//! A construct site's resolved entry, guarded by the callee's shape and template.
//!
//! Four native words, no heap pointers: shape, template identity plus capture
//! slot, compiled code, and signature. Captures come from the current evaluation.
use super::*;
#[cfg(test)]
use crate::codegen_abi::LayoutWord;
use std::sync::atomic::{AtomicU64, Ordering};

type Constructor = (usize, u32, u32);

/// A primed class shape already proves the constructor kind. Validate that
/// proof before repeating function/closure/class classification. The header
/// check rejects arrays whose capacity word could resemble an object ShapeId.
#[inline]
pub(super) unsafe fn validated_class_entry(
    site: *const AtomicU64,
    value: f64,
) -> Option<Constructor> {
    if site.is_null() {
        return None;
    }
    let shape = (*site).load(Ordering::Relaxed);
    if shape == 0 || shape > u32::MAX as u64 {
        return None;
    }
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let object = value.as_pointer::<ObjectHeader>();
    let header = crate::value::addr_class::try_read_gc_header(object as usize)?;
    if crate::gc_type_is_not_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || crate::object::shapes::object_shape_stamp(object).0 as u64 != shape
        || (*object).class_id != (*site.add(1)).load(Ordering::Relaxed) as u32
    {
        return None;
    }
    let code = (*site.add(2)).load(Ordering::Relaxed) as usize;
    let signature = (*site.add(3)).load(Ordering::Relaxed);
    Some((code, signature as u32, (signature >> 32) as u32))
}

pub(super) unsafe fn site_constructor(
    site: *const AtomicU64,
    object: *const ObjectHeader,
) -> Option<Constructor> {
    if site.is_null() {
        return None;
    }
    let shape = crate::object::shapes::object_shape_stamp(object);
    let cid = (*object).class_id;
    let hit = (*site).load(Ordering::Relaxed) == shape.0 as u64
        && (*site.add(1)).load(Ordering::Relaxed) as u32 == cid;
    let entry = resolved_site_constructor(site, shape.0 as u64, cid)?;
    if !hit && entry.2 != 0 {
        let slot = crate::object::shapes::shape_record_for_word(shape)
            .and_then(|record| record.own_data_slot_of_value(0, b"__perry_ctor_caps"))
            .flatten()
            .or_else(|| {
                // Class marking changes dispatch kind, while its own keys
                // retain the ordinary slot layout. The general own-slot
                // reader deliberately declines this kind; prove only this
                // compiler-owned capture data slot from the same descriptor.
                let d = crate::object::shapes::shape_descriptor_for_word(shape)?;
                if d.object_kind != crate::object::shapes::ShapeObjectKind::Class
                    || d.summary & crate::object::key_attrs::SUMMARY_ACCESSOR != 0
                {
                    return None;
                }
                (0..d.logical_key_count.min(d.live_inline_slot_count))
                    .rev()
                    .find(|&slot| {
                        crate::string::js_string_key_matches_bytes(
                            d.keys_view().get(slot),
                            b"__perry_ctor_caps",
                        )
                    })
            })
            .and_then(|slot| slot.checked_add(1))
            .unwrap_or(0);
        (*site.add(1)).store(cid as u64 | (slot as u64) << 32, Ordering::Relaxed);
    }
    Some(entry)
}

/// A data-slot proof to revalidate after receiver/prototype allocation.
pub(super) unsafe fn capture_slot(site: *const AtomicU64) -> Option<(u32, u32)> {
    if site.is_null() {
        return None;
    }
    let shape = (*site).load(Ordering::Relaxed);
    let slot = ((*site.add(1)).load(Ordering::Relaxed) >> 32) as u32;
    (shape <= u32::MAX as u64 && slot != 0).then(|| (shape as u32, slot - 1))
}

pub(super) unsafe fn resolved_site_constructor(
    site: *const AtomicU64,
    shape: u64,
    cid: u32,
) -> Option<Constructor> {
    if site.is_null() {
        return None;
    }
    if shape == 0 || cid == 0 {
        return None;
    }
    // ShapeIds are agent-local, so codegen emits this site thread-local in
    // programs with workers. Template identity distinguishes classes whose
    // own keys happen to yield the same shape.
    if (*site).load(Ordering::Relaxed) == shape
        && (*site.add(1)).load(Ordering::Relaxed) as u32 == cid
    {
        let code = (*site.add(2)).load(Ordering::Relaxed) as usize;
        let signature = (*site.add(3)).load(Ordering::Relaxed);
        return Some((code, signature as u32, (signature >> 32) as u32));
    }
    let entry = super::super::super::class_constructors::lookup_class_constructor(cid)?;
    (*site.add(2)).store(entry.0 as u64, Ordering::Relaxed);
    (*site.add(3)).store(entry.1 as u64 | (entry.2 as u64) << 32, Ordering::Relaxed);
    (*site.add(1)).store(cid as u64, Ordering::Relaxed);
    (*site).store(shape, Ordering::Relaxed);
    Some(entry)
}

/// The generic `new` boundary with a per-use validated class entry. Ordinary
/// functions and exotic constructors use the same existing construct dispatcher.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C-unwind" fn js_new_function_construct_site(
    func_value: f64,
    args_ptr: *const f64,
    args_len: usize,
    site: *const AtomicU64,
) -> f64 {
    construct_function_impl(func_value, args_ptr, args_len, site, std::ptr::null())
}

/// [`js_new_function_construct_site`] for a `new` site that names its callee
/// (`new o.a()`): `callee_text` is null or a static NUL-terminated string the
/// not-a-constructor TypeError prints.
///
/// # Safety
/// As [`js_new_function_construct_site`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_new_function_construct_site_text(
    func_value: f64,
    args_ptr: *const f64,
    args_len: usize,
    site: *const AtomicU64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    construct_function_impl(func_value, args_ptr, args_len, site, callee_text)
}

#[used(compiler)]
static KEEP_CONSTRUCT_SITE: unsafe extern "C-unwind" fn(
    f64,
    *const f64,
    usize,
    *const AtomicU64,
) -> f64 = js_new_function_construct_site;

/// The parent value is the heritage captured at class evaluation. Resolve its
/// own entry through the same guarded construct-site record; exotic and
/// implicit parents retain the existing superclass dispatcher.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C-unwind" fn js_class_value_super_construct_site(
    parent: f64,
    this: f64,
    args_ptr: *const f64,
    args_len: usize,
    site: *const AtomicU64,
) -> f64 {
    let entry = validated_class_entry(site, parent).or_else(|| {
        if is_class_object_value(parent) {
            let object = JSValue::from_bits(parent.to_bits()).as_pointer::<ObjectHeader>();
            site_constructor(site, object)
        } else {
            None
        }
    });
    if let Some(entry) = entry {
        let object = JSValue::from_bits(parent.to_bits()).as_pointer::<ObjectHeader>();
        let this_value = JSValue::from_bits(this.to_bits());
        if this_value.is_pointer() {
            let receiver = this_value.as_pointer::<ObjectHeader>() as *mut ObjectHeader;
            if crate::value::addr_class::try_read_gc_header(receiver as usize)
                .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
            {
                let cid = (*object).class_id;
                let capture_slot = capture_slot(site);
                let scope = crate::gc::RuntimeHandleScope::new();
                let parent = scope.root_nanbox_f64(parent);
                let receiver = scope.root_raw_mut_ptr(receiver);
                let _new_target = crate::object::SuperNewTargetScope::bind(&scope, this);
                prepare_super_class_receiver(&receiver, &parent);
                return receiver.with_mut_ptr::<ObjectHeader, _>(|receiver| {
                    super::super::super::class_constructors::construct_class_object_resolved(
                        parent.get_nanbox_f64(),
                        cid,
                        receiver,
                        args_ptr,
                        args_len,
                        Some(entry),
                        capture_slot,
                    )
                });
            }
        }
    }
    if !super::js_value_is_constructor(parent) {
        crate::object::object_ops::throw_object_type_error(
            b"Super constructor is not a constructor",
        );
    }
    // A native Error-family parent initializes the receiver the derived `new`
    // already allocated; it does not replace it. Constructing a fresh
    // `ErrorHeader` here made `this` an exotic cell: the user class's methods
    // and own fields then stopped resolving on the dynamic dispatch path
    // (`error.render()` returned `{}`, `{...error}` lost `statusCode`/`code`).
    if let Some(receiver) = init_error_family_receiver(parent, this, args_ptr, args_len) {
        return receiver;
    }
    // Likewise for the bases whose native state the receiver carries rather
    // than becomes: the generic construct below would return a fresh Promise
    // cell or Fetch handle in place of `this`, an instance with the base's
    // intrinsic prototype instead of the subclass's.
    if let Some(receiver) = init_backed_builtin_receiver(parent, this, args_ptr, args_len) {
        return receiver;
    }
    // Reified builtins have a Construct entry distinct from their Call entry
    // (Map/Set deliberately throw on Call). Preserve the current newTarget.
    if crate::proxy_hooks::proxy_is_proxy(parent) != 0
        || crate::object::class_registry::identify_global_builtin_constructor(parent).is_some()
    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let _new_target = crate::object::SuperNewTargetScope::bind(&scope, this);
        return crate::object::js_new_function_construct_with_new_target(
            parent,
            args_ptr,
            args_len,
            crate::object::js_new_target_get(),
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this);
    let parent = scope.root_nanbox_f64(parent);
    let result = scope.root_nanbox_f64(crate::object::global_this::js_fetch_or_value_super(
        parent.get_nanbox_f64(),
        this,
        args_ptr,
        args_len,
    ));
    // One rule with a capability fallback: js_fetch_or_value_super first asks
    // the native side for the export's in-place init (the receiver stays
    // `this`; the result is the receiver or undefined), and the relink below
    // then returns early (result == receiver). Only an export WITHOUT an
    // in-place form yields a fresh object born on the export's prototype, and
    // that object is relinked to newTarget.prototype.
    link_native_super_result(result.get_nanbox_f64(), receiver.get_nanbox_f64());
    link_native_super_object(
        parent.get_nanbox_f64(),
        result.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    );
    result.get_nanbox_f64()
}

/// `super(...)` of a native constructor export (`class C extends
/// zlib.Gzip`) runs the export, which births its object on the export's own
/// prototype (`Gzip.prototype`). Construct(parent, args, newTarget) gives the
/// object `newTarget.prototype` (OrdinaryCreateFromConstructor): the
/// prototype the provisional receiver was born with. Relink the fresh object
/// once, before any user code sees it. Only a native export: a user function
/// returning its own object keeps the prototype it chose.
fn link_native_super_object(parent: f64, result: f64, receiver: f64) {
    if result.to_bits() == receiver.to_bits()
        || !JSValue::from_bits(result.to_bits()).is_pointer()
        || unsafe { crate::object::native_module::bound_native_parent(parent) }.is_none()
    {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(result);
    let receiver = scope.root_nanbox_f64(receiver);
    let parent_proto =
        scope.root_nanbox_f64(crate::object::js_function_prototype_value_for_read(parent));
    let born = crate::object::js_object_get_prototype_of(result.get_nanbox_f64());
    if !JSValue::from_bits(parent_proto.get_nanbox_u64()).is_pointer()
        || born.to_bits() != parent_proto.get_nanbox_u64()
    {
        return;
    }
    let target = crate::object::js_object_get_prototype_of(receiver.get_nanbox_f64());
    if JSValue::from_bits(target.to_bits()).is_pointer()
        && target.to_bits() != parent_proto.get_nanbox_u64()
    {
        crate::object::js_object_set_prototype_of(result.get_nanbox_f64(), target);
        crate::stream_hooks::adopt_file_stream_overrides(result.get_nanbox_f64());
    }
}

/// `super(...)` of a native parent (`class X extends http.Agent`) returns a
/// native handle, which becomes the derived `this`. Construct gives the new
/// object `newTarget.prototype` (OrdinaryCreateFromConstructor), the
/// prototype the provisional receiver was born with; the handle had none, so
/// `x instanceof X`, `x.method()` through an untyped value and the class's
/// accessors all missed. Link it once, before any user code sees it.
fn link_native_super_result(result: f64, receiver: f64) {
    if !JSValue::from_bits(result.to_bits()).is_handle() || result.to_bits() == receiver.to_bits() {
        return;
    }
    let handle = JSValue::from_bits(result.to_bits()).as_handle();
    if crate::object::prototype_chain::object_static_prototype(handle).is_some() {
        return;
    }
    let proto = crate::object::js_object_get_prototype_of(receiver);
    if JSValue::from_bits(proto.to_bits()).is_pointer() {
        crate::object::prototype_chain::object_set_static_prototype(handle, proto.to_bits());
    }
}

/// `super(message, options)` into a built-in Error-family constructor, run on
/// the class instance the derived construct already allocated. This is the
/// initialization the direct `super()` lowering emits
/// (`js_error_subclass_default_init_with_options`); the receiver stays the
/// ordinary object carrying the class identity, with `message`, the captured
/// `stack` and `cause` as own properties. `AggregateError` takes its errors
/// argument through the generic construct below.
unsafe fn init_error_family_receiver(
    parent: f64,
    this: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    use super::super::super::global_this_tables::BuiltinConstructorIdentity as Identity;
    if !matches!(
        crate::object::global_this_tables::constructor_identity(parent)?,
        Identity::Error
            | Identity::TypeError
            | Identity::RangeError
            | Identity::ReferenceError
            | Identity::SyntaxError
            | Identity::EvalError
            | Identity::URIError
    ) {
        return None;
    }
    let receiver = JSValue::from_bits(this.to_bits());
    if !receiver.is_pointer()
        || !crate::value::addr_class::try_read_gc_header(
            receiver.as_pointer::<ObjectHeader>() as usize
        )
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
    {
        return None;
    }
    let args = if args_ptr.is_null() {
        &[][..]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    // The init runs user JS (`message` ToString, an `options.cause` getter) and
    // so can run a moving collection: hand the caller the refreshed receiver,
    // not the raw `this` it passed in, or the caller's own root is overwritten
    // with a stale address.
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this);
    let message = args.first().copied().unwrap_or(undefined);
    let options = args.get(1).copied().unwrap_or(undefined);
    super::super::super::class_constructors::js_error_subclass_default_init_with_options(
        this_h.get_nanbox_f64(),
        message,
        options,
    );
    Some(this_h.get_nanbox_f64())
}

/// `super(...)` into a built-in whose instance state lives beside an ordinary
/// object rather than in it: `Promise` (a backing promise cell) and the WHATWG
/// Fetch bases `Request`/`Response`/`Headers`/`Blob` (a registry handle). The
/// receiver the derived `new` allocated is the instance: its shape names the
/// subclass prototype, so `instanceof`, the class's accessors and methods, and
/// the fields the derived constructor writes after `super()` all stay on it.
/// The base stores its state on that receiver, as the direct `super()`
/// lowering does (`js_promise_subclass_init`, `js_request_subclass_init`).
unsafe fn init_backed_builtin_receiver(
    parent: f64,
    this: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    use super::super::super::global_this_tables::BuiltinConstructorIdentity as Identity;
    let identity = crate::object::global_this_tables::constructor_identity(parent)?;
    if !matches!(
        identity,
        Identity::Promise
            | Identity::Request
            | Identity::Response
            | Identity::Headers
            | Identity::Blob
            | Identity::FormData
    ) {
        return None;
    }
    let receiver = JSValue::from_bits(this.to_bits());
    if !receiver.is_pointer()
        || !crate::value::addr_class::try_read_gc_header(
            receiver.as_pointer::<ObjectHeader>() as usize
        )
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
    {
        return None;
    }
    let args = if args_ptr.is_null() {
        &[][..]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let arg0 = args.first().copied().unwrap_or(undefined);
    let arg1 = args.get(1).copied().unwrap_or(undefined);
    // Both inits allocate (and the Promise executor runs user code), so the
    // caller gets the refreshed receiver.
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this);
    if identity == Identity::Promise {
        crate::promise::subclass::js_promise_subclass_init(this_h.get_nanbox_f64(), arg0);
    } else {
        crate::object::global_this::init_fetch_backed_receiver(
            identity.name(),
            this_h.get_nanbox_f64(),
            arg0,
            arg1,
        );
    }
    Some(this_h.get_nanbox_f64())
}

#[used(compiler)]
static KEEP_SUPER_CONSTRUCT_SITE: unsafe extern "C-unwind" fn(
    f64,
    f64,
    *const f64,
    usize,
    *const AtomicU64,
) -> f64 = js_class_value_super_construct_site;

#[cfg(test)]
mod tests {
    use super::*;

    per_test_global! {
        static ZLIB_INIT_NAME: AtomicU64 = AtomicU64::new(0);
        static ZLIB_INIT_OWNER: AtomicU64 = AtomicU64::new(0);
        static ZLIB_INIT_OPTS: AtomicU64 = AtomicU64::new(0);
    }

    unsafe extern "C" fn record_zlib_init(
        module: *const u8,
        module_len: usize,
        name: *const u8,
        len: usize,
        owner: f64,
        args: *const f64,
        args_len: usize,
    ) -> f64 {
        let module = std::slice::from_raw_parts(module, module_len);
        let name = std::slice::from_raw_parts(name, len);
        ZLIB_INIT_NAME.store(
            u64::from(module == b"zlib" && name == b"Gzip"),
            Ordering::SeqCst,
        );
        ZLIB_INIT_OWNER.store(owner.to_bits(), Ordering::SeqCst);
        if args_len == 1 {
            ZLIB_INIT_OPTS.store((*args).to_bits(), Ordering::SeqCst);
        }
        owner
    }

    /// `class C extends Gzip {}`: the live `super(opts)` runs the codec's
    /// in-place constructor on the receiver the derived `new` allocated and
    /// leaves it as `this` (an undefined result keeps the receiver); it must
    /// not construct a fresh codec that replaces the subclass instance.
    #[test]
    fn super_into_zlib_codec_initializes_the_receiver_in_place() {
        unsafe {
            let previous = crate::value::JS_NATIVE_SUBCLASS_INIT
                .swap(record_zlib_init as *mut (), Ordering::SeqCst);
            let scope = crate::gc::RuntimeHandleScope::new();
            let parent = scope.root_nanbox_f64(crate::object::bound_native_callable_export_value(
                "zlib", "Gzip",
            ));
            let receiver = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
            let this = receiver
                .with_mut_ptr::<ObjectHeader, _>(|r| crate::value::js_nanbox_pointer(r as i64));
            let opts = [42.0f64];
            let site = [const { AtomicU64::new(0) }; 4];
            let result = js_class_value_super_construct_site(
                parent.get_nanbox_f64(),
                this,
                opts.as_ptr(),
                opts.len(),
                site.as_ptr(),
            );
            crate::value::JS_NATIVE_SUBCLASS_INIT.store(previous, Ordering::SeqCst);
            let this = receiver
                .with_mut_ptr::<ObjectHeader, _>(|r| crate::value::js_nanbox_pointer(r as i64));
            assert_eq!(
                ZLIB_INIT_NAME.load(Ordering::SeqCst),
                1,
                "codec init not run"
            );
            assert_eq!(ZLIB_INIT_OWNER.load(Ordering::SeqCst), this.to_bits());
            assert_eq!(ZLIB_INIT_OPTS.load(Ordering::SeqCst), 42.0f64.to_bits());
            assert_eq!(
                result.to_bits(),
                crate::value::TAG_UNDEFINED,
                "receiver replaced"
            );
        }
    }

    /// Capability fallback of the one `super()` rule: the in-place init runs
    /// first (the test above); an export WITHOUT an in-place form answers
    /// undefined, the generic construct returns a FRESH object born on the
    /// export prototype, and `link_native_super_object` relinks it to
    /// newTarget.prototype once. An in-place init that handled the
    /// construction leaves `result == receiver`, where the relink returns early.
    #[test]
    fn super_into_export_without_in_place_form_relinks_the_fresh_object() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let parent = scope.root_nanbox_f64(crate::object::bound_native_callable_export_value(
            "zlib", "Gzip",
        ));
        let parent_proto = scope.root_nanbox_f64(
            crate::object::js_function_prototype_value_for_read(parent.get_nanbox_f64()),
        );
        assert!(
            JSValue::from_bits(parent_proto.get_nanbox_u64()).is_pointer(),
            "export has a prototype object"
        );
        let target_proto = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
        let target_proto_value = target_proto
            .with_mut_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64));
        let receiver = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
        let receiver_value =
            receiver.with_mut_ptr::<ObjectHeader, _>(|r| crate::value::js_nanbox_pointer(r as i64));
        crate::object::js_object_set_prototype_of(receiver_value, target_proto_value);
        let fresh = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
        let fresh_value =
            fresh.with_mut_ptr::<ObjectHeader, _>(|f| crate::value::js_nanbox_pointer(f as i64));
        crate::object::js_object_set_prototype_of(fresh_value, parent_proto.get_nanbox_f64());
        link_native_super_object(parent.get_nanbox_f64(), fresh_value, receiver_value);
        let fresh_value =
            fresh.with_mut_ptr::<ObjectHeader, _>(|f| crate::value::js_nanbox_pointer(f as i64));
        let target_proto_value = target_proto
            .with_mut_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64));
        assert_eq!(
            crate::object::js_object_get_prototype_of(fresh_value).to_bits(),
            target_proto_value.to_bits(),
            "fresh object not relinked to newTarget.prototype"
        );
    }

    #[test]
    fn primed_class_entry_checks_identity_shape_and_receiver_header() {
        unsafe {
            let cid = 0x6f26;
            crate::object::class_constructors::js_register_class_constructor(cid, 16, 3, 0);
            let scope = crate::gc::RuntimeHandleScope::new();
            let class = scope.root_raw_mut_ptr(js_object_alloc(cid as u32, 0));
            class.with_mut_ptr::<ObjectHeader, _>(|class| {
                crate::object::class_registry::js_object_mark_class(class as i64);
            });
            let site = [const { AtomicU64::new(0) }; 4];
            class.with_mut_ptr::<ObjectHeader, _>(|class| {
                let entry = site_constructor(site.as_ptr(), class);
                let value = crate::value::js_nanbox_pointer(class as i64);
                assert_eq!(validated_class_entry(site.as_ptr(), value), entry);
                (*class).class_id += 1;
                assert_eq!(validated_class_entry(site.as_ptr(), value), None);
                (*class).class_id -= 1;
                site[0].fetch_add(1, Ordering::Relaxed);
                assert_eq!(validated_class_entry(site.as_ptr(), value), None);
                site_constructor(site.as_ptr(), class);
            });
            assert_eq!(validated_class_entry(site.as_ptr(), 22.0), None);
            // An array's +4 is capacity, not ShapeId. Give it the same word
            // without allocating or collecting while its capacity is changed.
            let array = crate::array::js_array_alloc(0);
            let capacity = (*array).capacity;
            let length = (*array).length;
            (*array).length = cid as u32;
            (*array).capacity = site[0].load(Ordering::Relaxed) as u32;
            let result =
                validated_class_entry(site.as_ptr(), crate::value::js_nanbox_pointer(array as i64));
            (*array).capacity = capacity;
            (*array).length = length;
            assert_eq!(result, None);
        }
    }

    #[test]
    fn construct_site_retains_a_revalidated_capture_data_slot() {
        unsafe {
            let cid = 0x6f25;
            crate::object::class_constructors::js_register_class_constructor(cid, 16, 2, 1);
            let scope = crate::gc::RuntimeHandleScope::new();
            let first = scope.root_raw_mut_ptr(js_object_alloc(cid as u32, 0));
            let second = scope.root_raw_mut_ptr(js_object_alloc(cid as u32, 0));
            let key = b"__perry_ctor_caps";
            let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
                key.as_ptr(),
                key.len() as u32,
            ));
            for class in [first.dup(), second.dup()] {
                class.with_mut_ptr::<ObjectHeader, _>(|class| {
                    crate::object::class_registry::js_object_mark_class(class as i64);
                });
            }
            for (class, value) in [(first.dup(), 11.0), (second.dup(), 22.0)] {
                class.with_mut_ptr::<ObjectHeader, _>(|class| {
                    key.with_const_ptr::<crate::StringHeader, _>(|key| {
                        crate::object::js_object_set_field_by_name(class, key, value);
                    });
                });
            }
            let site = [const { AtomicU64::new(0) }; 4];
            for (class, expected) in [(first.dup(), 11.0), (second, 22.0), (first, 11.0)] {
                class.with_mut_ptr::<ObjectHeader, _>(|class| {
                    assert_eq!(site_constructor(site.as_ptr(), class), Some((16, 2, 1)));
                    let (shape, slot) = capture_slot(site.as_ptr()).expect("own capture data slot");
                    assert_eq!(
                        LayoutWord(shape),
                        crate::object::shapes::object_shape_stamp(class)
                    );
                    assert_eq!(
                        crate::object::js_object_get_field(class, slot).as_number(),
                        expected
                    );
                });
            }
        }
    }

    #[test]
    fn construct_site_revalidates_shape_and_template_identity() {
        unsafe {
            let first = 0x6f21;
            let second = 0x6f22;
            crate::object::class_constructors::js_register_class_constructor(first, 16, 3, 0);
            crate::object::class_constructors::js_register_class_constructor(second, 32, 2, 1);
            let object = js_object_alloc(first as u32, 4);
            let site = [const { AtomicU64::new(0) }; 4];
            let entry = site_constructor(site.as_ptr(), object);
            assert_eq!(entry, Some((16, 3, 0)));
            assert_ne!(site[0].load(Ordering::Relaxed), 0, "site must have primed");
            assert_eq!(site_constructor(site.as_ptr(), object), entry);
            // Keep the object's shape and replace only its template identity.
            (*object).class_id = second as u32;
            assert_eq!(site_constructor(site.as_ptr(), object), Some((32, 2, 1)));
            // A stale shape proof must be refreshed even when the template is
            // unchanged. Poison the memo's code word to make this observable.
            site[0].store(u64::MAX, Ordering::Relaxed);
            site[2].store(48, Ordering::Relaxed);
            assert_eq!(site_constructor(site.as_ptr(), object), Some((32, 2, 1)));
            // A class with no own constructor cannot inherit a previous memo.
            (*object).class_id = 0x6f23;
            assert_eq!(site_constructor(site.as_ptr(), object), None);
        }
    }
}
