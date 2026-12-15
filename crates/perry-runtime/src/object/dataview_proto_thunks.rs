//! `DataView.prototype` accessor + method thunks (#168-DataView reflection).
//!
//! Pre-fix, `DataView.prototype` existed and was correctly linked
//! (`Object.getPrototypeOf(new DataView(buf)) === DataView.prototype`) but was
//! **empty** — its `byteLength`/`byteOffset`/`buffer` accessors and its
//! `get*`/`set*` numeric methods were not installed as own properties. So
//! `Object.getOwnPropertyDescriptor(DataView.prototype, "getInt32")` returned
//! `undefined`, `typeof DataView.prototype.getInt32` was `"undefined"`, and
//! test262's `built-ins/DataView/*` suite — which reads these off the prototype
//! and invokes them via `.call(receiver, …)` — failed with "Cannot read
//! properties of undefined".
//!
//! DataView *instances* already worked: `dv.getInt32(0)`, `dv.byteLength`, etc.
//! are routed through codegen / `buffer_dispatch::dispatch_buffer_method` on a
//! `BufferHeader` marked as a DataView. The thunks here only add the
//! *reflectable* own properties on the prototype; they take the receiver as
//! their `this` argument (supplied by the `.call`/`.apply` dispatch), brand-check that it
//! is a DataView (throwing `TypeError` otherwise, per spec — covering test262's
//! `this-has-no-*` / `this-is-not-object` cases), then dispatch to the SAME
//! runtime helpers the instance path uses.
//!
//! Installed onto `DataView.prototype` by
//! `global_this::populate_builtin_prototype_methods`.

use super::*;

/// Resolve the `this` receiver to a DataView `BufferHeader` address,
/// or `None` if the receiver is not a DataView. Mirrors `typed_array_receiver`
/// / `array_buffer_receiver_addr` in `global_this.rs` (NaN-boxed pointer or
/// raw-i64 form), then brand-checks `is_data_view`.
fn dataview_receiver_addr(this: crate::closure::JsThis) -> Option<usize> {
    let this_bits = this.bits();
    let this_jsv = crate::value::JSValue::from_bits(this_bits);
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
    if crate::buffer::is_registered_buffer(raw) && crate::buffer::is_data_view(raw) {
        Some(raw)
    } else {
        None
    }
}

/// Brand-check helper: returns the DataView address or throws a `TypeError`
/// for an incompatible receiver. Mirrors `typed_array_brand_error`.
fn require_dataview_receiver(this: crate::closure::JsThis) -> usize {
    match dataview_receiver_addr(this) {
        Some(addr) => addr,
        None => super::object_ops::throw_object_type_error(
            b"Method DataView.prototype called on incompatible receiver",
        ),
    }
}

fn undef() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

// ---------------------------------------------------------------------------
// Accessor getters (0-arg): byteLength / byteOffset / buffer.
// Reflect as `{ get, set: undefined, enumerable: false, configurable: true }`.
// ---------------------------------------------------------------------------

extern "C" fn dataview_byte_length_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let addr = require_dataview_receiver(this);
    let buf = addr as *const crate::buffer::BufferHeader;
    let len = crate::buffer::js_buffer_length(buf);
    if len == 0 && crate::buffer::is_out_of_bounds_data_view(addr) {
        crate::collection_iter::throw_type_error(
            "Cannot perform DataView.prototype.byteLength on an out-of-bounds view",
        );
    }
    len as f64
}

extern "C" fn dataview_byte_offset_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let addr = require_dataview_receiver(this);
    // ECMA-262 25.3.4.3 steps 4-6: a detached buffer or an out-of-bounds view
    // throws (GetViewByteLength's IsViewOutOfBounds covers both).
    if crate::buffer::is_detached_buffer(addr) || crate::buffer::is_out_of_bounds_data_view(addr) {
        crate::collection_iter::throw_type_error(
            "Cannot perform DataView.prototype.byteOffset on an out-of-bounds view",
        );
    }
    let offset = crate::buffer::buffer_byte_offset(addr);
    f64::from_bits(crate::value::JSValue::number(offset as f64).bits())
}

extern "C" fn dataview_buffer_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let addr = require_dataview_receiver(this);
    let backing = crate::buffer::buffer_backing_array_buffer(addr);
    f64::from_bits(crate::value::js_nanbox_pointer(backing as i64).to_bits())
}

// ---------------------------------------------------------------------------
// get* methods (spec length 1): getInt8 … getFloat64. Signature
// `(closure, this, byteOffset, rest)` where `rest` bundles the optional
// `littleEndian` flag (big-endian default).
// ---------------------------------------------------------------------------

fn rest_first_arg(rest: f64) -> f64 {
    let value = crate::value::JSValue::from_bits(rest.to_bits());
    if !value.is_pointer() {
        return undef();
    }
    let arr = value.as_pointer::<crate::array::ArrayHeader>();
    if arr.is_null() || crate::array::js_array_length(arr) == 0 {
        return undef();
    }
    crate::array::js_array_get_f64(arr, 0)
}

// One shared body per direction: a thunk only names its kind, so the accessor
// code is not specialized into every member.
#[inline(never)]
fn dataview_get(
    this: crate::closure::JsThis,
    kind: crate::buffer::DataViewKind,
    offset: f64,
    rest: f64,
) -> f64 {
    let addr = require_dataview_receiver(this);
    let little = crate::value::js_is_truthy(rest_first_arg(rest)) != 0;
    let buf_f64 = f64::from_bits(crate::value::JSValue::pointer(addr as *mut u8).bits());
    crate::buffer::js_data_view_get(buf_f64, offset, kind, little)
}

#[inline(never)]
fn dataview_set(
    this: crate::closure::JsThis,
    kind: crate::buffer::DataViewKind,
    offset: f64,
    value: f64,
    rest: f64,
) -> f64 {
    let addr = require_dataview_receiver(this);
    let little = crate::value::js_is_truthy(rest_first_arg(rest)) != 0;
    let buf_f64 = f64::from_bits(crate::value::JSValue::pointer(addr as *mut u8).bits());
    crate::buffer::js_data_view_set(buf_f64, offset, value, kind, little)
}

macro_rules! dataview_get_thunk {
    ($name:ident, $kind:ident) => {
        extern "C" fn $name(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            offset: f64,
            rest: f64,
        ) -> f64 {
            dataview_get(this, crate::buffer::DataViewKind::$kind, offset, rest)
        }
    };
}

macro_rules! dataview_set_thunk {
    ($name:ident, $kind:ident) => {
        extern "C" fn $name(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            offset: f64,
            value: f64,
            rest: f64,
        ) -> f64 {
            dataview_set(
                this,
                crate::buffer::DataViewKind::$kind,
                offset,
                value,
                rest,
            )
        }
    };
}

dataview_get_thunk!(dv_get_int8, Int8);
dataview_get_thunk!(dv_get_uint8, Uint8);
dataview_get_thunk!(dv_get_int16, Int16);
dataview_get_thunk!(dv_get_uint16, Uint16);
dataview_get_thunk!(dv_get_int32, Int32);
dataview_get_thunk!(dv_get_uint32, Uint32);
dataview_get_thunk!(dv_get_float32, Float32);
dataview_get_thunk!(dv_get_float64, Float64);
dataview_get_thunk!(dv_get_bigint64, BigInt64);
dataview_get_thunk!(dv_get_biguint64, BigUint64);
dataview_get_thunk!(dv_get_float16, Float16);

dataview_set_thunk!(dv_set_int8, Int8);
dataview_set_thunk!(dv_set_uint8, Uint8);
dataview_set_thunk!(dv_set_int16, Int16);
dataview_set_thunk!(dv_set_uint16, Uint16);
dataview_set_thunk!(dv_set_int32, Int32);
dataview_set_thunk!(dv_set_uint32, Uint32);
dataview_set_thunk!(dv_set_float32, Float32);
dataview_set_thunk!(dv_set_float64, Float64);
dataview_set_thunk!(dv_set_bigint64, BigInt64);
dataview_set_thunk!(dv_set_biguint64, BigUint64);
dataview_set_thunk!(dv_set_float16, Float16);

/// Install the `DataView.prototype` accessors + numeric methods. Called from
/// `global_this::populate_builtin_prototype_methods`'s `"DataView"` arm.
pub(crate) fn install_dataview_proto_methods(proto_obj: *mut ObjectHeader) {
    use super::global_this::{install_proto_method_rest, install_proto_method_rest_with_length};
    if proto_obj.is_null() {
        return;
    }

    // Accessor getters (0-arg). Reflect as `{ get, set: undefined,
    // enumerable: false, configurable: true }`.
    unsafe {
        let mk = |f: *const crate::closure::JsFunctionInfo| -> u64 {
            let c = crate::closure::js_closure_alloc(f, 0);
            if c.is_null() {
                0
            } else {
                crate::value::js_nanbox_pointer(c as i64).to_bits()
            }
        };
        let bf = mk(crate::fn_info!(#[realm("DataView.prototype.buffer.<get>", provider = intrinsic_closure, effects = { returns(islot(this, ViewedArrayBuffer)) })] export crate::object::dataview_proto_thunks::dataview_buffer_getter_thunk, 0; with_name("get buffer"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
        if bf != 0 {
            super::object_ops::install_builtin_getter(proto_obj, "buffer", bf);
            let bl = mk(crate::fn_info!(#[realm("DataView.prototype.byteLength.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::dataview_proto_thunks::dataview_byte_length_getter_thunk, 0; with_name("get byteLength"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            if bl != 0 {
                super::object_ops::install_builtin_getter(proto_obj, "byteLength", bl);
            }
            let bo = mk(crate::fn_info!(#[realm("DataView.prototype.byteOffset.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::dataview_proto_thunks::dataview_byte_offset_getter_thunk, 0; with_name("get byteOffset"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            if bo != 0 {
                super::object_ops::install_builtin_getter(proto_obj, "byteOffset", bo);
            }
        }
    }

    // get* methods: spec `.length === 1`, fixed call arity 1 (`byteOffset`),
    // the optional `littleEndian` flag is collected into `rest`.
    // node's own-key order: each get<Kind> beside its set<Kind>, Float16 last.
    // A getter takes (offset, ...rest) and has length 1; a setter takes
    // (offset, value, ...rest) and has length 2.
    let methods: &[(&str, *const crate::closure::JsFunctionInfo, u32)] = &[
        (
            "getInt8",
            crate::fn_info!(#[realm(DataView.prototype.getInt8)] export crate::object::dataview_proto_thunks::dv_get_int8, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setInt8",
            crate::fn_info!(#[realm(DataView.prototype.setInt8)] export crate::object::dataview_proto_thunks::dv_set_int8, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getUint8",
            crate::fn_info!(#[realm(DataView.prototype.getUint8)] export crate::object::dataview_proto_thunks::dv_get_uint8, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setUint8",
            crate::fn_info!(#[realm(DataView.prototype.setUint8)] export crate::object::dataview_proto_thunks::dv_set_uint8, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getInt16",
            crate::fn_info!(#[realm(DataView.prototype.getInt16)] export crate::object::dataview_proto_thunks::dv_get_int16, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setInt16",
            crate::fn_info!(#[realm(DataView.prototype.setInt16)] export crate::object::dataview_proto_thunks::dv_set_int16, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getUint16",
            crate::fn_info!(#[realm(DataView.prototype.getUint16)] export crate::object::dataview_proto_thunks::dv_get_uint16, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setUint16",
            crate::fn_info!(#[realm(DataView.prototype.setUint16)] export crate::object::dataview_proto_thunks::dv_set_uint16, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getInt32",
            crate::fn_info!(#[realm(DataView.prototype.getInt32)] export crate::object::dataview_proto_thunks::dv_get_int32, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setInt32",
            crate::fn_info!(#[realm(DataView.prototype.setInt32)] export crate::object::dataview_proto_thunks::dv_set_int32, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getUint32",
            crate::fn_info!(#[realm(DataView.prototype.getUint32)] export crate::object::dataview_proto_thunks::dv_get_uint32, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setUint32",
            crate::fn_info!(#[realm(DataView.prototype.setUint32)] export crate::object::dataview_proto_thunks::dv_set_uint32, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getFloat16",
            crate::fn_info!(#[realm(DataView.prototype.getFloat16)] export crate::object::dataview_proto_thunks::dv_get_float16, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setFloat16",
            crate::fn_info!(#[realm(DataView.prototype.setFloat16)] export crate::object::dataview_proto_thunks::dv_set_float16, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getFloat32",
            crate::fn_info!(#[realm(DataView.prototype.getFloat32)] export crate::object::dataview_proto_thunks::dv_get_float32, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setFloat32",
            crate::fn_info!(#[realm(DataView.prototype.setFloat32)] export crate::object::dataview_proto_thunks::dv_set_float32, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getFloat64",
            crate::fn_info!(#[realm(DataView.prototype.getFloat64)] export crate::object::dataview_proto_thunks::dv_get_float64, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setFloat64",
            crate::fn_info!(#[realm(DataView.prototype.setFloat64)] export crate::object::dataview_proto_thunks::dv_set_float64, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getBigInt64",
            crate::fn_info!(#[realm(DataView.prototype.getBigInt64)] export crate::object::dataview_proto_thunks::dv_get_bigint64, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setBigInt64",
            crate::fn_info!(#[realm(DataView.prototype.setBigInt64)] export crate::object::dataview_proto_thunks::dv_set_bigint64, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
        (
            "getBigUint64",
            crate::fn_info!(#[realm(DataView.prototype.getBigUint64)] export crate::object::dataview_proto_thunks::dv_get_biguint64, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        (
            "setBigUint64",
            crate::fn_info!(#[realm(DataView.prototype.setBigUint64)] export crate::object::dataview_proto_thunks::dv_set_biguint64, 3; with_rest(2), with_flags(crate::closure::FN_BUILTIN)),
            2,
        ),
    ];
    for (name, ptr, len) in methods.iter().copied() {
        if len == 1 {
            install_proto_method_rest_with_length(proto_obj, name, ptr, 1);
        } else {
            install_proto_method_rest(proto_obj, name, ptr, 2);
        }
    }
}

/// The reflectable `DataView.prototype` accessor getters of a native-host
/// realm (binary factory kind 3), as `(name, info)`. One static info per
/// getter: the host binary intrinsics authenticate calls by these pointers.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_dataview_accessors(
) -> [(&'static str, &'static crate::closure::JsFunctionInfo); 3] {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    unsafe {
        [
            ("buffer", &*crate::fn_info!(dataview_buffer_getter_thunk, 0; with_declared(0), with_flags(FLAGS))),
            ("byteLength", &*crate::fn_info!(dataview_byte_length_getter_thunk, 0; with_declared(0), with_flags(FLAGS))),
            ("byteOffset", &*crate::fn_info!(dataview_byte_offset_getter_thunk, 0; with_declared(0), with_flags(FLAGS))),
        ]
    }
}

/// Every `DataView.prototype` get/set method of a native-host realm as
/// `(name, spec length, info)`: get* take `(byteOffset, ...rest)`, set* take
/// `(byteOffset, value, ...rest)`; `littleEndian` is the first rest element.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_dataview_methods(
) -> [(&'static str, u32, &'static crate::closure::JsFunctionInfo); 22] {
    use crate::closure::{FN_BUILTIN, FN_NON_CONSTRUCTOR, FN_STRICT};
    macro_rules! get {
        ($name:literal, $f:ident) => {
            ($name, 1, unsafe { &*crate::fn_info!($f, 2; with_rest(1), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR | FN_STRICT)) })
        };
    }
    macro_rules! set {
        ($name:literal, $f:ident) => {
            ($name, 2, unsafe { &*crate::fn_info!($f, 3; with_rest(2), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR | FN_STRICT)) })
        };
    }
    [
        get!("getInt8", dv_get_int8),
        get!("getUint8", dv_get_uint8),
        get!("getInt16", dv_get_int16),
        get!("getUint16", dv_get_uint16),
        get!("getInt32", dv_get_int32),
        get!("getUint32", dv_get_uint32),
        get!("getFloat16", dv_get_float16),
        get!("getFloat32", dv_get_float32),
        get!("getFloat64", dv_get_float64),
        get!("getBigInt64", dv_get_bigint64),
        get!("getBigUint64", dv_get_biguint64),
        set!("setInt8", dv_set_int8),
        set!("setUint8", dv_set_uint8),
        set!("setInt16", dv_set_int16),
        set!("setUint16", dv_set_uint16),
        set!("setInt32", dv_set_int32),
        set!("setUint32", dv_set_uint32),
        set!("setFloat16", dv_set_float16),
        set!("setFloat32", dv_set_float32),
        set!("setFloat64", dv_set_float64),
        set!("setBigInt64", dv_set_bigint64),
        set!("setBigUint64", dv_set_biguint64),
    ]
}
