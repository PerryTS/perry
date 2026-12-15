use super::*;

fn array_buffer_receiver_addr(this: crate::closure::JsThis) -> Option<usize> {
    let this_bits = this.bits();
    let this_jsv = JSValue::from_bits(this_bits);
    let raw = if this_jsv.is_pointer() {
        (this_bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if this_bits >> 48 == 0
        && this_bits > 0x10000
        && crate::buffer::header_is_owned(this_bits as usize)
    {
        // #10694: a raw word must be allocator-owned before the brand read.
        this_bits as usize
    } else {
        return None;
    };
    if crate::buffer::is_registered_buffer(raw) && crate::buffer::is_array_buffer(raw) {
        Some(raw)
    } else {
        None
    }
}

fn array_buffer_brand_error() -> ! {
    super::super::object_ops::throw_object_type_error(
        b"Method get ArrayBuffer.prototype.byteLength called on incompatible receiver",
    )
}

pub(crate) extern "C" fn array_buffer_byte_length_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    match array_buffer_receiver_addr(this) {
        Some(addr) => {
            let buf = addr as *const crate::buffer::BufferHeader;
            f64::from_bits(
                crate::value::JSValue::number(crate::buffer::js_buffer_length(buf) as f64).bits(),
            )
        }
        None => array_buffer_brand_error(),
    }
}

/// Receiver-address resolver for the `SharedArrayBuffer.prototype.byteLength`
/// getter. Mirrors `array_buffer_receiver_addr` but accepts only buffers in the
/// shared registry, so the getter rejects a plain `ArrayBuffer` `this`
/// (test262 SharedArrayBuffer/prototype/byteLength/this-is-arraybuffer).
fn shared_array_buffer_receiver_addr(this: crate::closure::JsThis) -> Option<usize> {
    let this_bits = this.bits();
    let this_jsv = JSValue::from_bits(this_bits);
    let raw = if this_jsv.is_pointer() {
        (this_bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if this_bits >> 48 == 0
        && this_bits > 0x10000
        && crate::buffer::header_is_owned(this_bits as usize)
    {
        // #10694: a raw word must be allocator-owned before the brand read.
        this_bits as usize
    } else {
        return None;
    };
    if crate::buffer::is_registered_buffer(raw) && crate::buffer::is_shared_array_buffer(raw) {
        Some(raw)
    } else {
        None
    }
}

pub(crate) extern "C" fn shared_array_buffer_byte_length_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    match shared_array_buffer_receiver_addr(this) {
        Some(addr) => {
            let buf = addr as *const crate::buffer::BufferHeader;
            f64::from_bits(
                crate::value::JSValue::number(crate::buffer::js_buffer_length(buf) as f64).bits(),
            )
        }
        None => super::super::object_ops::throw_object_type_error(
            b"Method get SharedArrayBuffer.prototype.byteLength called on incompatible receiver",
        ),
    }
}

/// `SharedArrayBuffer.prototype.slice(start, end)`. The brand check (the `this`
/// value must be a SharedArrayBuffer, never a plain ArrayBuffer or a
/// non-object) lives here so `SharedArrayBuffer.prototype.slice.call(notSab)`
/// throws a TypeError; the byte copy + ToIntegerOrInfinity arg coercion is
/// `buffer_dispatch::array_buffer_slice`, shared with `ArrayBuffer`'s.
pub(crate) extern "C" fn shared_array_buffer_slice_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    start: f64,
    end: f64,
) -> f64 {
    match shared_array_buffer_receiver_addr(this) {
        Some(addr) => unsafe {
            super::super::buffer_dispatch::array_buffer_slice(addr, &[start, end])
        },
        None => super::super::object_ops::throw_object_type_error(
            b"Method SharedArrayBuffer.prototype.slice called on incompatible receiver",
        ),
    }
}

pub(crate) extern "C" fn array_buffer_slice_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    start: f64,
    end: f64,
) -> f64 {
    match array_buffer_receiver_addr(this) {
        Some(addr) => unsafe {
            super::super::buffer_dispatch::array_buffer_slice(addr, &[start, end])
        },
        None => super::super::object_ops::throw_object_type_error(
            b"Method ArrayBuffer.prototype.slice called on incompatible receiver",
        ),
    }
}

/// `ArrayBuffer.prototype.{resize, transfer, transferToFixedLength}`: brand
/// check (a plain ArrayBuffer, never a SharedArrayBuffer or a DataView), then
/// the implementation. Instance calls reach these through the prototype member.
fn array_buffer_method(
    this: crate::closure::JsThis,
    method: &'static str,
    arg: f64,
    brand_error: &[u8],
) -> f64 {
    match array_buffer_receiver_addr(this) {
        Some(addr)
            if !crate::buffer::is_shared_array_buffer(addr)
                && !crate::buffer::is_data_view(addr) =>
        {
            let args = [arg];
            if method == "resize" {
                crate::buffer::array_buffer_resize(addr, &args)
            } else {
                crate::buffer::array_buffer_transfer(addr, &args, method == "transfer")
            }
        }
        _ => super::super::object_ops::throw_object_type_error(brand_error),
    }
}

pub(crate) extern "C" fn array_buffer_resize_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    new_length: f64,
) -> f64 {
    array_buffer_method(
        this,
        "resize",
        new_length,
        b"Method ArrayBuffer.prototype.resize called on incompatible receiver",
    )
}

pub(crate) extern "C" fn array_buffer_transfer_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    new_length: f64,
) -> f64 {
    array_buffer_method(
        this,
        "transfer",
        new_length,
        b"Method ArrayBuffer.prototype.transfer called on incompatible receiver",
    )
}

pub(crate) extern "C" fn array_buffer_transfer_to_fixed_length_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    new_length: f64,
) -> f64 {
    array_buffer_method(
        this,
        "transferToFixedLength",
        new_length,
        b"Method ArrayBuffer.prototype.transferToFixedLength called on incompatible receiver",
    )
}

/// `SharedArrayBuffer.prototype.grow(newLength)` (length 1).
pub(crate) extern "C" fn shared_array_buffer_grow_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    new_length: f64,
) -> f64 {
    match shared_array_buffer_receiver_addr(this) {
        Some(addr) => crate::buffer::shared_array_buffer_grow(addr, &[new_length]),
        None => super::super::object_ops::throw_object_type_error(
            b"Method SharedArrayBuffer.prototype.grow called on incompatible receiver",
        ),
    }
}

/// `get SharedArrayBuffer.prototype.growable` / `maxByteLength`.
fn shared_array_buffer_flag_getter(this: crate::closure::JsThis, key: &[u8]) -> f64 {
    let Some(addr) = shared_array_buffer_receiver_addr(this) else {
        super::super::object_ops::throw_object_type_error(if key == b"growable" {
            b"Method get SharedArrayBuffer.prototype.growable called on incompatible receiver"
        } else {
            b"Method get SharedArrayBuffer.prototype.maxByteLength called on incompatible receiver"
        })
    };
    let value = if key == b"growable" {
        JSValue::bool(crate::buffer::is_resizable_buffer(addr))
    } else {
        let buf = addr as *const crate::buffer::BufferHeader;
        JSValue::number(
            crate::buffer::resizable_max_byte_length(addr)
                .map(|max| max as f64)
                .unwrap_or_else(|| crate::buffer::js_buffer_length(buf) as f64),
        )
    };
    f64::from_bits(value.bits())
}

pub(crate) extern "C" fn shared_array_buffer_growable_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    shared_array_buffer_flag_getter(this, b"growable")
}

pub(crate) extern "C" fn shared_array_buffer_max_byte_length_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    shared_array_buffer_flag_getter(this, b"maxByteLength")
}

/// Shared body of the reflectable `resizable` / `maxByteLength` / `detached`
/// accessors on `ArrayBuffer.prototype`. Instance reads are answered by
/// `get_field_by_name_tail`; this is the `Object.getOwnPropertyDescriptor(
/// ArrayBuffer.prototype, "resizable").get.call(ab)` route.
fn array_buffer_flag_getter(this: crate::closure::JsThis, key: &[u8]) -> f64 {
    let Some(addr) = array_buffer_receiver_addr(this) else {
        super::super::object_ops::throw_object_type_error(
            b"Method ArrayBuffer.prototype getter called on incompatible receiver",
        )
    };
    let value = match key {
        b"resizable" => JSValue::bool(crate::buffer::is_resizable_buffer(addr)),
        b"detached" => JSValue::bool(crate::buffer::is_detached_buffer(addr)),
        _ => {
            let buf = addr as *const crate::buffer::BufferHeader;
            let max = if crate::buffer::is_detached_buffer(addr) {
                0.0
            } else {
                crate::buffer::resizable_max_byte_length(addr)
                    .map(|max| max as f64)
                    .unwrap_or_else(|| crate::buffer::js_buffer_length(buf) as f64)
            };
            JSValue::number(max)
        }
    };
    f64::from_bits(value.bits())
}

pub(crate) extern "C" fn array_buffer_resizable_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    array_buffer_flag_getter(this, b"resizable")
}

pub(crate) extern "C" fn array_buffer_max_byte_length_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    array_buffer_flag_getter(this, b"maxByteLength")
}

pub(crate) extern "C" fn array_buffer_detached_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    array_buffer_flag_getter(this, b"detached")
}

pub(crate) unsafe fn validate_array_buffer_species_constructor(addr: usize) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(addr as i64));
    let receiver_value = &receiver;
    let receiver_addr =
        || crate::value::js_nanbox_get_pointer(receiver_value.get_nanbox_f64()) as usize;

    // SpeciesConstructor starts with ordinary Get(O, "constructor"). Buffer
    // own data/accessor properties live in side tables; absent own state falls
    // through the receiver's recorded custom prototype chain before using the
    // intrinsic constructor.
    let value = if let Some(accessor) =
        super::super::get_accessor_descriptor(receiver_addr(), "constructor")
    {
        if accessor.get == 0 {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        } else {
            f64::from_bits(
                super::super::invoke_accessor_getter(accessor.get, receiver_value.get_nanbox_f64())
                    .bits(),
            )
        }
    } else if let Some(value) = crate::buffer::buffer_get_own_prop(receiver_addr(), "constructor") {
        value
    } else {
        let inherited =
            if super::super::prototype_chain::object_static_prototype(receiver_addr()).is_some() {
                let key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
                super::super::prototype_chain::resolve_inherited_field(receiver_addr(), key)
                    .map(|value| f64::from_bits(value.bits()))
            } else {
                None
            };
        inherited.unwrap_or_else(|| {
            super::builtin_constructor_value(
                if crate::buffer::is_shared_array_buffer(receiver_addr()) {
                    "SharedArrayBuffer"
                } else {
                    "ArrayBuffer"
                },
            )
        })
    };
    let value = JSValue::from_bits(value.to_bits());
    // `null` is NaN-boxed in the pointer-shaped value family, but it is not
    // an Object and therefore cannot supply @@species.
    if !value.is_undefined()
        && (value.is_null()
            || (!value.is_pointer()
                && !super::super::js_value_is_constructor(f64::from_bits(value.bits())))
            // Symbols use the pointer-shaped NaN-box family, but remain
            // primitives for SpeciesConstructor's Type(C) check.
            || crate::symbol::js_is_symbol(f64::from_bits(value.bits())) != 0)
    {
        super::super::object_ops::throw_object_type_error(
            b"ArrayBuffer species constructor is not an object",
        );
    }
    if value.is_undefined() {
        return;
    }

    // Complete SpeciesConstructor validation: Get(C, @@species), accept
    // undefined/null as the default constructor, otherwise require an actual
    // constructable value. The constructor is rooted because a species getter
    // can execute arbitrary user code and collect.
    let constructor = scope.root_nanbox_f64(f64::from_bits(value.bits()));
    let species = crate::symbol::well_known_symbol("species");
    if species.is_null() {
        return;
    }
    let species_value = crate::symbol::js_object_get_symbol_property(
        constructor.get_nanbox_f64(),
        f64::from_bits(JSValue::pointer(species as *const u8).bits()),
    );
    let species_value = JSValue::from_bits(species_value.to_bits());
    if species_value.is_undefined() || species_value.is_null() {
        return;
    }
    if !super::super::js_value_is_constructor(f64::from_bits(species_value.bits())) {
        super::super::object_ops::throw_object_type_error(
            b"ArrayBuffer species is not a constructor",
        );
    }
}

pub(crate) extern "C" fn array_buffer_is_view_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() && !crate::value::JSValue::from_bits(value.to_bits()).is_pointer() {
        // The standalone classifier also accepts the legacy raw-pointer ABI.
        // Native JS numbers must never enter that compatibility arm.
        return f64::from_bits(crate::value::TAG_FALSE);
    }
    // #11239: the same classifier `util.types.isArrayBufferView` and the
    // direct-call lowering answer from, so `const f = ArrayBuffer.isView`
    // cannot disagree with `ArrayBuffer.isView(x)` (it did for a Buffer).
    let is_view = crate::object::view_brand::view_brand(value).is_some();
    f64::from_bits(crate::value::JSValue::bool(is_view).bits())
}

#[derive(Clone, Copy)]
enum TypedArrayAccessorReceiver {
    Registered(*const crate::typedarray_hook_slots::TypedArrayHeader, u8),
    Uint8Buffer(usize),
}

impl TypedArrayAccessorReceiver {
    fn length(self) -> u32 {
        match self {
            Self::Registered(ta, _) => {
                crate::typedarray_hook_slots::js_typed_array_length(ta).max(0) as u32
            }
            Self::Uint8Buffer(addr) => {
                crate::buffer::js_buffer_length(addr as *const crate::buffer::BufferHeader).max(0)
                    as u32
            }
        }
    }

    fn byte_length(self) -> usize {
        match self {
            Self::Registered(_, kind) => {
                self.length() as usize * crate::typedarray_hook_slots::elem_size_for_kind(kind)
            }
            Self::Uint8Buffer(_) => self.length() as usize,
        }
    }

    fn byte_offset(self) -> u32 {
        match self {
            Self::Registered(ta, _) => crate::typedarray_view::js_typed_array_byte_offset(ta),
            Self::Uint8Buffer(addr) => crate::buffer::buffer_byte_offset(addr),
        }
    }

    fn backing_buffer(self) -> usize {
        match self {
            Self::Registered(ta, _) => {
                crate::typedarray_view::js_typed_array_backing_buffer(ta) as usize
            }
            Self::Uint8Buffer(addr) => crate::buffer::buffer_backing_array_buffer(addr),
        }
    }
}

/// Resolve the `this` receiver for the reflected
/// `%TypedArray%.prototype` accessors installed by #2060. A Perry
/// `Uint8Array` (and Node's `Buffer` subclass) uses `BufferHeader`, so a miss
/// in `lookup_typed_array_kind` must continue through the strict buffer brand
/// check instead of becoming a `TypeError` (#9347).
fn typed_array_receiver(this: crate::closure::JsThis) -> Option<TypedArrayAccessorReceiver> {
    use crate::value::JSValue;
    let this_bits = this.bits();
    let this_jsv = JSValue::from_bits(this_bits);
    let raw = if this_jsv.is_pointer() {
        (this_bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if this_bits >> 48 == 0
        && this_bits > 0x10000
        && crate::buffer::header_is_owned(this_bits as usize)
    {
        // #10694: a raw word must be allocator-owned before the brand read.
        this_bits as usize
    } else {
        return None;
    };
    if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(raw) {
        return Some(TypedArrayAccessorReceiver::Registered(
            raw as *const _,
            kind,
        ));
    }
    crate::object::typed_array_proto_thunks::is_typed_array_buffer(raw)
        .then_some(TypedArrayAccessorReceiver::Uint8Buffer(raw))
}

fn typed_array_brand_error() -> ! {
    super::super::object_ops::throw_object_type_error(
        b"Method get %TypedArray%.prototype accessor called on incompatible receiver",
    )
}

fn string_value_to_owned(value: f64) -> Option<String> {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if !jv.is_any_string() {
        return None;
    }
    let s = crate::builtins::js_string_coerce(value);
    if s.is_null() {
        return None;
    }
    unsafe {
        let bytes = (s as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let len = (*s).byte_len as usize;
        std::str::from_utf8(std::slice::from_raw_parts(bytes, len))
            .ok()
            .map(ToOwned::to_owned)
    }
}

pub(crate) fn typed_array_constructor_this_kind(this: crate::closure::JsThis) -> Option<u8> {
    let this_value = f64::from_bits(this.bits());
    let ptr = crate::value::js_nanbox_get_pointer(this_value) as usize;
    if ptr == 0 || !crate::closure::is_closure_ptr(ptr) {
        return None;
    }
    let name_value = crate::closure::closure_get_dynamic_prop(ptr, "name");
    let name = string_value_to_owned(f64::from_bits(name_value.to_bits()))?;
    crate::typedarray_hook_slots::kind_for_name(&name)
}

fn typed_array_buffer_value(receiver: TypedArrayAccessorReceiver) -> f64 {
    let backing = receiver.backing_buffer();
    if backing == 0 {
        typed_array_brand_error();
    }
    crate::value::js_nanbox_pointer(backing as i64)
}

/// `%TypedArray%.prototype.length` getter — element count of the receiver.
extern "C" fn typed_array_length_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    match typed_array_receiver(this) {
        Some(receiver) => {
            f64::from_bits(crate::value::JSValue::number(receiver.length() as f64).bits())
        }
        None => typed_array_brand_error(),
    }
}

/// `%TypedArray%.prototype.byteLength` getter — `length * BYTES_PER_ELEMENT`.
extern "C" fn typed_array_byte_length_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    match typed_array_receiver(this) {
        Some(receiver) => {
            f64::from_bits(crate::value::JSValue::number(receiver.byte_length() as f64).bits())
        }
        None => typed_array_brand_error(),
    }
}

/// `%TypedArray%.prototype.byteOffset` getter.
extern "C" fn typed_array_byte_offset_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    match typed_array_receiver(this) {
        Some(receiver) => {
            f64::from_bits(crate::value::JSValue::number(receiver.byte_offset() as f64).bits())
        }
        None => typed_array_brand_error(),
    }
}

/// `%TypedArray%.prototype.buffer` getter, with the same stable backing
/// identity as the direct property path.
extern "C" fn typed_array_buffer_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    match typed_array_receiver(this) {
        Some(receiver) => typed_array_buffer_value(receiver),
        None => typed_array_brand_error(),
    }
}

/// `%TypedArray%.prototype [ @@toStringTag ]` getter (ES2024 23.2.3.38). When
/// `this` is a TypedArray it returns the constructor name (`"Int8Array"`,
/// `"Uint8Array"`, …); for any other receiver it returns `undefined` (NO
/// throw — the spec getter is `undefined`-tolerant). `safe-stable-stringify`
/// (a pino dependency) detects typed arrays via
/// `getOwnPropertyDescriptor(%TypedArray%.prototype, Symbol.toStringTag).get`
/// then `desc.get.call(value)`, so a missing accessor previously threw
/// `Cannot read properties of undefined (reading 'get')`.
extern "C" fn typed_array_to_string_tag_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this = f64::from_bits(this.bits());
    match crate::object::typed_array_to_string_tag_name(this) {
        Some(name) => {
            let s = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            f64::from_bits(crate::js_nanbox_string(s as i64).to_bits())
        }
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// Install the `%TypedArray%.prototype [ @@toStringTag ]` accessor (get-only,
/// `{ enumerable: false, configurable: true }`) on the intrinsic prototype so
/// `Object.getOwnPropertyDescriptor(%TypedArray%.prototype, Symbol.toStringTag)`
/// reflects a real accessor descriptor with a callable `.get`. The getter's
/// `this`-based result drives `safe-stable-stringify`'s typed-array detection.
fn install_typed_array_to_string_tag(
    proto_obj: *mut ObjectHeader,
    fill: Option<crate::object::layout_desc::DeclFill>,
) {
    if proto_obj.is_null() {
        return;
    }
    let sym = crate::symbol::well_known_symbol("toStringTag");
    if sym.is_null() {
        return;
    }
    unsafe {
        let f = crate::fn_info!(#[realm("%TypedArray%.prototype[\"@@toStringTag\"].<get>", effects = { returns(prim(str) | prim(undefined)) })] export crate::object::global_this::typed_array::typed_array_to_string_tag_getter_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR));
        if let Some(fill) = fill {
            // R-DECL-FILL: the accessor pair into its declared slot.
            use crate::object::decl_fill_members as m;
            m::getter(
                fill,
                crate::object::runtime_layouts::ta_proto_pos::TO_STRING_TAG,
                "[Symbol.toStringTag]",
                f,
                m::Getter::Ecma,
            );
            return;
        }
        let c = crate::closure::js_closure_alloc(f, 0);
        if c.is_null() {
            return;
        }
        super::super::native_module::set_bound_native_closure_name(c, "get [Symbol.toStringTag]");
        let get_bits = crate::value::js_nanbox_pointer(c as i64).to_bits();
        let proto_value = crate::value::js_nanbox_pointer(proto_obj as i64);
        let sym_value = f64::from_bits(crate::value::JSValue::pointer(sym as *const u8).bits());
        crate::symbol::set_symbol_accessor_property(proto_value, sym_value, get_bits, 0);
        crate::symbol::set_symbol_property_attrs(
            proto_obj as usize,
            sym as usize,
            super::super::PropertyAttrs::new(false, false, true),
        );
    }
}

/// Install the four `%TypedArray%.prototype` accessor descriptors
/// (`buffer`, `byteLength`, `byteOffset`, `length`: node's own-key order) on a typed-array
/// constructor's prototype object so `Object.getOwnPropertyDescriptor`
/// reflects them as `{ get, set: undefined, enumerable: false,
/// configurable: true }`. #2060.
fn install_typed_array_proto_accessors(
    proto_obj: *mut ObjectHeader,
    fill: Option<crate::object::layout_desc::DeclFill>,
) {
    use crate::object::runtime_layouts::ta_proto_pos as p;
    let getters: [(&str, u32, *const crate::closure::JsFunctionInfo); 4] = [
        ("buffer", p::BUFFER, crate::fn_info!(#[realm("%TypedArray%.prototype.buffer.<get>", provider = intrinsic_closure, effects = { returns(islot(this, ViewedArrayBuffer)) })] export crate::object::global_this::typed_array::typed_array_buffer_getter_thunk, 0; with_name("get buffer"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR))),
        ("byteLength", p::BYTE_LENGTH, crate::fn_info!(#[realm("%TypedArray%.prototype.byteLength.<get>", effects = { returns(prim(num)) }, provider = intrinsic_closure)] export crate::object::global_this::typed_array::typed_array_byte_length_getter_thunk, 0; with_name("get byteLength"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR))),
        ("byteOffset", p::BYTE_OFFSET, crate::fn_info!(#[realm("%TypedArray%.prototype.byteOffset.<get>", effects = { returns(prim(num)) }, provider = intrinsic_closure)] export crate::object::global_this::typed_array::typed_array_byte_offset_getter_thunk, 0; with_name("get byteOffset"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR))),
        ("length", p::LENGTH, crate::fn_info!(#[realm("%TypedArray%.prototype.length.<get>", effects = { returns(prim(num)) }, provider = intrinsic_closure)] export crate::object::global_this::typed_array::typed_array_length_getter_thunk, 0; with_name("get length"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR))),
    ];
    for (key, pos, info) in getters {
        if let Some(f) = fill {
            // R-DECL-FILL: the accessor pair into its declared slot.
            crate::object::decl_fill_members::getter(
                f,
                pos,
                key,
                info,
                crate::object::decl_fill_members::Getter::Ecma,
            );
            continue;
        }
        // 0-arg getters: `.call(this)` forwards 0 user args.
        let c = crate::closure::js_closure_alloc(info, 0);
        let bits = if c.is_null() {
            0
        } else {
            crate::value::js_nanbox_pointer(c as i64).to_bits()
        };
        // SAFETY: the live prototype newborn.
        unsafe { install_builtin_getter(proto_obj, key, bits) };
    }
}

/// Install `%Function.prototype% [ @@hasInstance ]` (#3662). Pre-fix this was
/// `undefined` — `typeof Function.prototype[Symbol.hasInstance]` reported
/// "undefined", a reflective `.call` threw, and a class with a custom
/// `static [Symbol.hasInstance]` was the only way to reach the protocol. The
/// method is keyed by the real well-known `Symbol.hasInstance` (not an
/// `@@`-string own property, which would leak into `getOwnPropertyNames`).
/// The property is `{ writable: false, enumerable: false, configurable: false }`
/// (ECMA-262 20.2.3.6), so no program can replace the default
/// OrdinaryHasInstance that `instanceof` falls back to.
pub(crate) fn install_function_has_instance_symbol(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    unsafe {
        let func_ptr = crate::fn_info!(#[realm("Function.prototype[\"@@hasInstance\"]")] export crate::object::instanceof::function_prototype_has_instance_thunk, 1; with_name("[Symbol.hasInstance]"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR));
        let closure = crate::closure::js_closure_alloc(func_ptr, 0);
        if closure.is_null() {
            return;
        }
        super::super::native_module::set_bound_native_closure_name(closure, "[Symbol.hasInstance]");
        super::super::native_module::set_builtin_closure_length(closure as usize, 1);
        let fn_value = f64::from_bits(crate::value::js_nanbox_pointer(closure as i64).to_bits());
        super::proto_methods::install_builtin_well_known_symbol_value(
            proto_obj,
            "hasInstance",
            fn_value,
            crate::object::PropertyAttrs::new(false, false, false),
        );
    }
}

fn install_typed_array_iterator_symbol(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    // Read the already-installed `values` method (installed by
    // `install_typed_array_proto_methods` just before this call) and bind it as
    // `@@iterator`. ECMA-262 §23.2.3.35: `%TypedArray%.prototype[@@iterator]`
    // is the same function object as `%TypedArray%.prototype.values`.
    unsafe {
        let values_key = crate::string::js_string_from_bytes(b"values".as_ptr(), 6);
        let values = js_object_get_field_by_name(proto_obj, values_key);
        let iter = crate::symbol::well_known_symbol("iterator");
        if !iter.is_null() && values.bits() != crate::value::TAG_UNDEFINED {
            let proto_value = crate::value::js_nanbox_pointer(proto_obj as i64);
            let iter_value =
                f64::from_bits(crate::value::JSValue::pointer(iter as *const u8).bits());
            crate::symbol::js_object_set_symbol_property(
                proto_value,
                iter_value,
                f64::from_bits(values.bits()),
            );
            crate::symbol::set_symbol_property_attrs(
                proto_obj as usize,
                iter as usize,
                crate::object::PropertyAttrs::new(true, false, true),
            );
        }
    }
}

/// Allocate the shared `%TypedArray%` intrinsic constructor (a closure) and
/// its `.prototype` object, cache both in the GC-rooted atomics, and wire the
/// closure's `prototype` dynamic-prop to point at the shared prototype.
///
/// Spec: `%TypedArray%` is the abstract parent constructor for `Int8Array`,
/// `Uint8Array`, … — `Int8Array.__proto__ === %TypedArray%` and
/// `Object.getPrototypeOf(Int8Array.prototype) === %TypedArray%.prototype`.
/// Perry didn't model this before #2145, so test262's TypedArray-prototype
/// walks read `null.prototype` and the constructor's `__proto__` returned the
/// `0.0` no-value placeholder (`typeof Int8Array.__proto__ === "number"`).
///
/// Idempotent within the current agent: subsequent calls return its cached
/// pointer. The owning agent is the only thread that accesses these roots.
#[rustfmt::skip] pub(crate) fn ensure_typed_array_intrinsic(
) -> (*mut crate::closure::ClosureHeader, *mut ObjectHeader) {
    let existing_ctor = crate::object::TYPED_ARRAY_INTRINSIC_PTR.load(Ordering::Acquire);
    let existing_proto = crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(Ordering::Acquire);
    if existing_ctor != 0 && existing_proto != 0 {
        return (
            existing_ctor as *mut crate::closure::ClosureHeader,
            existing_proto as *mut ObjectHeader,
        );
    }
    // #7251: same invariant and same hazard as `build_generator_tower` — this
    // threads `ctor`/`proto` as raw pointers across ~a dozen allocating
    // installs (accessors, to-string-tag, the 44-method proto-methods table,
    // static `from`/`of`) to build an immortal graph that hangs off
    // `TYPED_ARRAY_INTRINSIC_PTR`/`_PROTO_PTR` for the life of the thread.
    // Reachable ahead of `populate_global_this_builtins` from
    // `typedarray_props.rs:812` on the allocation-point route. See
    // `gc::tests::lazy_intrinsic_towers` for the gate.
    // %TypedArray% is the realm's, whichever init first asks (SNAP census).
    let _realm = crate::snap_census::realm_build();
    let _no_move = crate::gc::GcSuppressScope::new();
    let ctor = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm(realm_decl! { BigInt64Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 8.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); BigUint64Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 8.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Float16Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 2.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Float32Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 4.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Float64Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 8.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Int16Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 2.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Int32Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 4.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Int8Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 1.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Uint16Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 2.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Uint32Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 4.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Uint8Array, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { fromBase64; fromHex; prototype; BYTES_PER_ELEMENT = 1.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); Uint8ClampedArray, kind = constructor, provider = builtin_constructor, extends = "%TypedArray%", members = { BYTES_PER_ELEMENT = 1.0; }, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); "%TypedArray%", kind = constructor, capture = [ref(Uint8Array.prototype)], members = { from; of; [Symbol.species] = accessor(get = "%TypedArray%[\"@@species\"].<get>"); }, spec = {name = "TypedArray"}, emit = metadata(realm_typed_array_public), births = [ArrayBuffer]; })] export crate::object::global_this::ctor_thunks::typed_array_constructor_call_thunk, 1; with_declared(0)),
        1,
    );
    // Born on `runtime_layouts::TYPED_ARRAY_PROTOTYPE` when the realm reaches
    // it (filled slot by slot below, R-DECL-FILL), else an ordinary object its
    // installers define.
    let proto = if crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE::defined()
        && crate::typedarray_hook_slots::typed_array_proto_fill_installed()
    {
        // SAFETY: a registered runtime descriptor with the default prototype,
        // in this no-move window.
        unsafe { crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE::desc(), 0); realm { "%TypedArray%.prototype", members = { constructor; buffer = accessor(get = "%TypedArray%.prototype.buffer.<get>"); byteLength = accessor(get = "%TypedArray%.prototype.byteLength.<get>"); byteOffset = accessor(get = "%TypedArray%.prototype.byteOffset.<get>"); length = accessor(get = "%TypedArray%.prototype.length.<get>"); entries; keys; values; at; copyWithin; every; fill; filter; find; findIndex; findLast; findLastIndex; forEach; includes; indexOf; join; lastIndexOf; map; reverse; reduce; reduceRight; set; slice; some; sort; subarray; toReversed; toSorted; with; toLocaleString; toString = ref(Array.prototype.toString); [Symbol.toStringTag] = accessor(get = "%TypedArray%.prototype[\"@@toStringTag\"].<get>"); [Symbol.iterator] = ref("%TypedArray%.prototype.values"); }, births = ["%ArrayIteratorPrototype%", ArrayBuffer]; } } }
    } else {
        js_object_alloc(0, 0)
    };
    if ctor.is_null() || proto.is_null() {
        return (std::ptr::null_mut(), std::ptr::null_mut());
    }
    // Born on `runtime_layouts::TYPED_ARRAY_PROTOTYPE` (the realm reaches it):
    // filled slot by slot (R-DECL-FILL), then sealed. It carries the serial
    // the kind prototype layouts name as their parent either way.
    // SAFETY: the live newborn; its own word is read.
    let fill = unsafe { crate::object::runtime_layouts::decl_fill_of(proto) };
    // SAFETY: the fresh intrinsic, no serial yet, in this no-move window.
    unsafe {
        crate::object::proto_validity::assign_intrinsic_prototype_serial(
            proto as usize,
            crate::closure::shape::INTRINSIC_SERIAL_TYPED_ARRAY_PROTOTYPE,
        )
    };

    super::super::native_module::set_bound_native_closure_name(ctor, realm_typed_array_public!(name));
    super::super::native_module::set_builtin_closure_length(ctor as usize, 0);
    super::super::set_builtin_property_attrs(
        ctor as usize,
        "name".to_string(),
        super::super::PropertyAttrs::new(false, false, true),
    );
    super::super::set_builtin_property_attrs(
        ctor as usize,
        "length".to_string(),
        super::super::PropertyAttrs::new(false, false, true),
    );
    // Wire `%TypedArray%.prototype` so `getPrototypeOf(Int8Array).prototype`
    // hits a real object instead of undefined.
    let proto_key_bytes = b"prototype";
    let proto_key =
        crate::string::js_string_from_bytes(proto_key_bytes.as_ptr(), proto_key_bytes.len() as u32);
    let proto_value = crate::value::js_nanbox_pointer(proto as i64);
    super::super::define_builtin_data_property(
        ctor as *mut ObjectHeader,
        proto_key,
        proto_value,
        "prototype".to_string(),
        super::super::PropertyAttrs::new(false, false, false),
    );
    if let Some(fill) = fill {
        // SAFETY: position 0 of the newborn's declared layout, once.
        unsafe {
            fill.fill(
                crate::object::runtime_layouts::DECL_FILL_CONSTRUCTOR,
                crate::value::js_nanbox_pointer(ctor as i64),
            )
        };
    } else {
        let constructor_key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
        super::super::define_builtin_data_property(
            proto,
            constructor_key,
            crate::value::js_nanbox_pointer(ctor as i64),
            "constructor".to_string(),
            super::super::PropertyAttrs::new(true, false, true),
        );
    }
    // #2060: the four reflectable `length`/`byteLength`/`byteOffset`/`buffer`
    // accessor descriptors are own properties of `%TypedArray%.prototype` per
    // spec, NOT of the per-kind proto. Pre-#2145 they were installed on each
    // per-kind proto because `getPrototypeOf(per_kind_proto)` returned the
    // per-kind proto itself (identity), so the same lookup happened to land
    // there. After #2145 wires the per-kind protos to share the intrinsic
    // proto, the descriptors must live on the intrinsic itself for
    // `Object.getOwnPropertyDescriptor(getPrototypeOf(Int8Array.prototype),
    // "length")` to keep working.
    install_typed_array_proto_accessors(proto, fill);
    // #11193: `%TypedArray%[Symbol.species]`, inherited by `Uint8Array` & co.
    super::install_builtin_species_accessor(ctor);
    // The per-kind prototypes (`Int8Array.prototype`, …) inherit ALL of their
    // methods from this shared `%TypedArray%.prototype` (their `[[Prototype]]`),
    // so `Int8Array.prototype.hasOwnProperty("map") === false` and
    // `Int8Array.prototype.map === %TypedArray%.prototype.map` (test262's
    // `prototype/*/inherited.js`).
    //
    // NOTE: the generic `Object.prototype` data methods (`hasOwnProperty`,
    // `valueOf`, …) are intentionally NOT installed here. The intrinsic prototype
    // is allocated with zero inline field slots and already carries ~34 own
    // properties (accessors + `@@iterator` + the spec methods below); adding the
    // extra ~5 crosses an inline-storage boundary that trips a latent field-count
    // overflow (a heap-layout-dependent SIGSEGV under GC pressure). They are not
    // needed for parity — `hasOwnProperty`/`valueOf`/etc. dispatch natively.
    // `toString` is aliased after all constructors are set up in
    // `populate.rs:alias_typed_array_proto_to_string` (ECMA-262 §23.2.3.33).
    // Install the brand-checking spec methods on the shared `%TypedArray%`
    // intrinsic prototype. test262's `testTypedArray.js` harness reads
    // `TypedArray.prototype.<m>` (where `TypedArray ===
    // Object.getPrototypeOf(Int8Array)`), so the brand check for
    // `%TypedArray%.prototype.<m>.call(badReceiver)` must fire when the method
    // is read off the intrinsic, and the per-kind protos resolve their reads
    // here via the `[[Prototype]]` chain.
    if let Some(fill) = fill {
        use crate::object::runtime_layouts::ta_proto_pos as p;
        let values = crate::typedarray_hook_slots::typed_array_proto_fill(fill);
        // SAFETY: declared positions of the newborn, each once.
        unsafe {
            // `toString` is %Array.prototype.toString% (ECMA-262 23.2.3.33):
            // the realm's function, the one Array's birth installs.
            fill.fill(p::TO_STRING, super::proto_methods::realm_array_to_string());
        }
        install_typed_array_to_string_tag(proto, Some(fill));
        // SAFETY: as above; `@@iterator` is `values` (ECMA-262 23.2.3.37).
        unsafe {
            fill.fill(p::ITERATOR, values);
            fill.establish();
            crate::object::builtin_proto::seal_runtime_object(proto);
        }
    } else {
        crate::typedarray_hook_slots::typed_array_proto_methods(proto);
    }
    // An unborn Array's `toString` is made now, so the key is present from
    // the first observation of the prototype; Array's birth installs the
    // same function object.
    if fill.is_none()
        && crate::array::intrinsic_prototype_addr_if_bound(
            crate::object::BuiltinConstructorIdentity::Array,
        ) == 0
    {
        super::install_static::install_proto_method_alias(
            proto,
            "toString",
            super::proto_methods::realm_array_to_string(),
        );
    }
    // The symbol keys last, `@@toStringTag` then `@@iterator`: the key list
    // is born in the declared order (`runtime_layouts::TYPED_ARRAY_PROTOTYPE`),
    // so a method's declared position is its position in the born list
    // (`typed_array_chain::declared_method_value`). `Reflect.ownKeys` lists
    // strings before symbols either way. @@iterator comes after
    // install_typed_array_proto_methods so that it captures the final
    // `values` closure (the `%TypedArray%.prototype[@@iterator] ===
    // %TypedArray%.prototype.values` identity invariant).
    if fill.is_none() {
        install_typed_array_to_string_tag(proto, None);
        install_typed_array_iterator_symbol(proto);
    }
    install_constructor_static(
        ctor,
        "from",
        crate::fn_info!(#[realm("%TypedArray%.from", spec = {length = 1}, emit = metadata(realm_typedarray_from_metadata))] export crate::object::global_this::bigint_promise::typed_array_from_thunk, 3; with_declared(3)),
        realm_typedarray_from_metadata!(length),
    );
    install_constructor_static(
        ctor,
        "of",
        crate::fn_info!(#[realm("%TypedArray%.of")] export crate::object::global_this::bigint_promise::typed_array_of_thunk, 1; with_rest(0)),
        0,
    );
    // Its own keys (`from`, `of`, `@@species`) are in: sealed, so a program
    // write to `%TypedArray%[@@species]` marks it
    // (`typedarray::species::default_certain`).
    // SAFETY: the live, just-built constructor.
    unsafe {
        crate::object::builtin_proto::seal_runtime_object(crate::closure::props::bag_of(
            ctor as usize,
        ))
    };
    crate::object::TYPED_ARRAY_INTRINSIC_PTR.store(ctor as i64, Ordering::Release);
    crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR.store(proto as i64, Ordering::Release);
    // Built after the realm's `Array` (phase B of a two-phase realm, or a
    // reader that asks for the intrinsic on its own between the phases): its
    // `toString` is `Array.prototype.toString` from this moment, as the
    // population makes it once both exist (ECMA-262 23.2.3.33). Built before
    // `Array` (the population's own call, a program without a realm): the
    // population aliases it.
    //
    // Only a two-phase realm can be in that state (a one-pass population
    // builds the intrinsic before it binds `Array`), so the alias is reached
    // through the realm's link-time hook: a program compiled without the
    // switch calls the empty default and does not link `alias_to_string_late`.
    if crate::array::intrinsic_prototype_addr_if_bound(
        crate::object::BuiltinConstructorIdentity::Array,
    ) != 0
    {
        fetch_globals::realm_typed_array_built_late();
    }
    (ctor, proto)
}

/// [`ensure_typed_array_intrinsic`] built the intrinsic after the realm's
/// `Array`: alias its `toString` now. Its own copy of the alias, out of line,
/// so the population keeps the inlined one it always had. Called from
/// `js_realm_family_phase` only (a two-phase program).
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.alias_to_string_late")
)]
#[cold]
#[inline(never)]
pub(super) fn alias_to_string_late() {
    super::populate::alias_typed_array_proto_to_string();
}

/// Public accessor for the `%TypedArray%.prototype` object. Returns the cached
/// pointer if `populate_global_this_builtins` has run (so the intrinsic is
/// initialised), else null. Used by `js_object_get_prototype_of` to resolve
/// `Object.getPrototypeOf(Int8Array.prototype)` to the shared prototype.
pub(crate) fn typed_array_intrinsic_proto_ptr() -> *mut ObjectHeader {
    crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(Ordering::Acquire) as *mut ObjectHeader
}

// ---------------------------------------------------------------------------
// #3664: generator / async-generator intrinsic prototype towers.
// ---------------------------------------------------------------------------

/// The original Uint8Array prototype is owned by the traced intrinsic
/// constructor, independent of writable globalThis.Uint8Array.
pub(crate) fn typed_array_uint8_intrinsic_prototype_value() -> f64 {
    // Births this thread's `Uint8Array` if it is unborn (a birth that
    // unwound is born again here): its birth, and only a birth of the
    // thread's realm, stores the original prototype in capture 0 of
    // `%TypedArray%`, which that birth builds first.
    crate::array::intrinsic_prototype_addr(crate::object::BuiltinConstructorIdentity::Uint8Array);
    let (ctor, _) = ensure_typed_array_intrinsic();
    crate::closure::js_closure_get_capture_f64(ctor, 0)
}

/// Shared typed native accessors keep exact declared receiver/body signatures.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_binary_accessors(
) -> [(u32, &'static str, &'static crate::closure::JsFunctionInfo); 9] {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    [
        (0, "byteLength", unsafe {
            &*crate::fn_info!(array_buffer_byte_length_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
        (0, "maxByteLength", unsafe {
            &*crate::fn_info!(array_buffer_max_byte_length_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
        (0, "resizable", unsafe {
            &*crate::fn_info!(array_buffer_resizable_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
        (0, "detached", unsafe {
            &*crate::fn_info!(array_buffer_detached_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
        (2, "length", unsafe {
            &*crate::fn_info!(typed_array_length_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
        (2, "byteLength", unsafe {
            &*crate::fn_info!(typed_array_byte_length_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
        (2, "byteOffset", unsafe {
            &*crate::fn_info!(typed_array_byte_offset_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
        (2, "buffer", unsafe {
            &*crate::fn_info!(typed_array_buffer_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
        (2, "[Symbol.toStringTag]", unsafe {
            &*crate::fn_info!(typed_array_to_string_tag_getter_thunk,0;with_declared(0),with_flags(FLAGS))
        }),
    ]
}
