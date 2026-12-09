//! Binary factory kinds 3..=14 of a native-host realm: DataView (kind 3) and
//! the typed arrays of every element type other than Uint8 (kinds 4..=14).
//!
//! Kind `k` names an allocation-realm family pair: DataView is prototype
//! family 38 / constructor 138; the typed-array brand `b` (1..=11,
//! `obj_type & 0x1f`, brand 0 is Uint8Array = kind 1) is kind `3 + b`,
//! prototype family `44 + b` (45..=55) and constructor family `144 + b`.
use super::{attach, boxed, define_data, descriptor, factory_function, fail, symbol, text};
use super::{get_prototype_from_constructor, Identity};
use crate::{closure::JsFunctionInfo, gc::RuntimeHandleScope, value::POINTER_MASK};

/// Allocation-realm prototype family of `DataView.prototype`.
pub(crate) const DATA_VIEW_FAMILY: u32 = 38;
pub(crate) const DATA_VIEW_FACTORY_KIND: u32 = 3;
const TYPED_BRAND_FACTORY_BASE: u32 = 3;
const TYPED_BRAND_FAMILY_BASE: u32 = 44;
/// The number of binary factory kinds (0 ArrayBuffer, 1 Uint8Array,
/// 2 %TypedArray%, 3 DataView, 4..=14 the other typed arrays).
pub(crate) const FACTORY_KINDS: u32 = 15;
const TYPED_BRAND_IDENTITIES: [Identity; 11] = [
    Identity::Uint8ClampedArray,
    Identity::Int8Array,
    Identity::Uint16Array,
    Identity::Int16Array,
    Identity::Uint32Array,
    Identity::Int32Array,
    Identity::Float16Array,
    Identity::Float32Array,
    Identity::Float64Array,
    Identity::BigInt64Array,
    Identity::BigUint64Array,
];

/// Prototype family of a non-Uint8 typed array (45..=55).
pub(crate) fn is_typed_brand_family(family: u32) -> bool {
    family > TYPED_BRAND_FAMILY_BASE && family <= TYPED_BRAND_FAMILY_BASE + 11
}
fn typed_brand_of_identity(identity: Identity) -> Option<u8> {
    TYPED_BRAND_IDENTITIES
        .iter()
        .position(|candidate| *candidate == identity)
        .map(|index| index as u8 + 1)
}
pub(super) fn typed_brand_of_factory_kind(kind: u32) -> Option<u8> {
    (kind > TYPED_BRAND_FACTORY_BASE && kind <= TYPED_BRAND_FACTORY_BASE + 11)
        .then(|| (kind - TYPED_BRAND_FACTORY_BASE) as u8)
}

/// The constructor identity of factory kinds 3..=14.
pub(super) fn factory_identity(kind: u32) -> Option<Identity> {
    if kind == DATA_VIEW_FACTORY_KIND {
        return Some(Identity::DataView);
    }
    typed_brand_of_factory_kind(kind).map(|brand| TYPED_BRAND_IDENTITIES[brand as usize - 1])
}

/// `length` of the kind-3..=14 constructors: DataView 1, typed arrays 3.
pub(super) fn constructor_length(kind: u32) -> u32 {
    if kind == DATA_VIEW_FACTORY_KIND {
        1
    } else {
        3
    }
}

/// The family of a host-owned byte cell of these kinds, by its type byte:
/// a DataView is always a registered view cell; typed arrays own their
/// bytes or view them.
pub(super) fn owner_family(obj_type: u8) -> Option<u32> {
    match obj_type & !crate::codegen_abi::BYTES_TYPE_VIEW {
        crate::gc::GC_TYPE_BUFFER_DATA_VIEW
            if obj_type & crate::codegen_abi::BYTES_TYPE_VIEW != 0 =>
        {
            Some(DATA_VIEW_FAMILY)
        }
        brand @ 0x41..=0x4b => Some(TYPED_BRAND_FAMILY_BASE + (brand & 0x1f) as u32),
        _ => None,
    }
}

pub(super) fn is_constructor_identity(identity: Identity) -> bool {
    identity == Identity::DataView || typed_brand_of_identity(identity).is_some()
}

/// [[Construct]] of DataView and of the non-Uint8 typed arrays. The shared
/// runtime constructors perform argument validation (RequireInternalSlot,
/// ToIndex, detach, bounds, alignment, iterable and array-like forms,
/// BigInt element conversion) and build the byte cell over the actual owner;
/// OrdinaryCreateFromConstructor then reads the realm prototype.
pub(super) fn construct(
    identity: Identity,
    target: f64,
    arg: &dyn Fn(usize) -> f64,
) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    if identity == Identity::DataView {
        let buffer = scope.root_nanbox_f64(arg(0));
        let raw = scope.root_nanbox_f64(crate::buffer::js_data_view_new(
            buffer.get_nanbox_f64(),
            arg(1),
            arg(2),
        ));
        let prototype = scope.root_nanbox_f64(get_prototype_from_constructor(
            target.get_nanbox_f64(),
            DATA_VIEW_FAMILY,
        ));
        // The prototype Get can run author code that detaches the buffer.
        if crate::buffer::is_detached_buffer((buffer.get_nanbox_u64() & POINTER_MASK) as usize) {
            fail(b"Cannot perform Construct on a detached ArrayBuffer")
        }
        attach(raw.get_nanbox_f64(), prototype.get_nanbox_f64());
        return Some(raw.get_nanbox_f64());
    }
    let brand = typed_brand_of_identity(identity)?;
    let prototype = scope.root_nanbox_f64(get_prototype_from_constructor(
        target.get_nanbox_f64(),
        TYPED_BRAND_FAMILY_BASE + brand as u32,
    ));
    let raw = crate::typedarray_view::js_typed_array_view(
        crate::byte_cell_support::kind_for_brand(brand) as i32,
        arg(0),
        arg(1),
        arg(2),
    );
    let result = scope.root_nanbox_f64(boxed(raw as usize));
    attach(result.get_nanbox_f64(), prototype.get_nanbox_f64());
    Some(result.get_nanbox_f64())
}

/// The DataView accessors, which precede `constructor` on the prototype.
pub(super) fn install_accessors(kind: u32, proto: u64, function_proto: u64) {
    if kind != DATA_VIEW_FACTORY_KIND {
        return;
    }
    let scope = RuntimeHandleScope::new();
    let proto = scope.root_nanbox_u64(proto);
    let fp = scope.root_nanbox_u64(function_proto);
    for (name, info) in crate::object::dataview_proto_thunks::native_dataview_accessors() {
        let getter = scope.root_nanbox_f64(factory_function(
            &format!("get {name}"),
            info,
            0,
            false,
            fp.get_nanbox_u64(),
        ));
        descriptor(
            proto.get_nanbox_u64(),
            text(name),
            getter.get_nanbox_u64(),
            true,
            false,
        )
    }
}

/// DataView methods and @@toStringTag; BYTES_PER_ELEMENT of a typed array
/// (ECMA-262 23.2.6.1 / 23.2.7.1) on its constructor and prototype.
pub(super) fn install_members(kind: u32, ctor: u64, proto: u64, function_proto: u64) {
    let scope = RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_u64(ctor);
    let proto = scope.root_nanbox_u64(proto);
    let fp = scope.root_nanbox_u64(function_proto);
    if kind == DATA_VIEW_FACTORY_KIND {
        for (name, len, info) in crate::object::dataview_proto_thunks::native_dataview_methods() {
            let f = scope.root_nanbox_f64(factory_function(
                name,
                info,
                len,
                false,
                fp.get_nanbox_u64(),
            ));
            define_data(
                proto.get_nanbox_u64(),
                name,
                f.get_nanbox_u64(),
                true,
                false,
                true,
            )
        }
        let tag = scope.root_nanbox_f64(text("DataView"));
        descriptor(
            proto.get_nanbox_u64(),
            symbol("toStringTag"),
            tag.get_nanbox_u64(),
            false,
            false,
        );
        return;
    }
    let Some(brand) = typed_brand_of_factory_kind(kind) else {
        return;
    };
    let size =
        crate::typedarray::elem_size_for_kind(crate::byte_cell_support::kind_for_brand(brand));
    for owner in [&ctor, &proto] {
        define_data(
            owner.get_nanbox_u64(),
            "BYTES_PER_ELEMENT",
            (size as f64).to_bits(),
            false,
            false,
            false,
        )
    }
}

pub(super) fn is_method_info(info: &JsFunctionInfo) -> bool {
    crate::object::dataview_proto_thunks::native_dataview_methods()
        .iter()
        .any(|(_, _, x)| std::ptr::eq(*x, info))
        || crate::object::dataview_proto_thunks::native_dataview_accessors()
            .iter()
            .any(|(_, x)| std::ptr::eq(*x, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_brand_tables_agree_with_the_runtime_element_kinds() {
        for brand in 1u8..=11 {
            let identity = TYPED_BRAND_IDENTITIES[brand as usize - 1];
            assert_eq!(typed_brand_of_identity(identity), Some(brand));
            assert_eq!(
                factory_identity(TYPED_BRAND_FACTORY_BASE + brand as u32),
                Some(identity)
            );
            assert!(is_constructor_identity(identity));
            assert!(is_typed_brand_family(
                TYPED_BRAND_FAMILY_BASE + brand as u32
            ));
            let kind = crate::byte_cell_support::kind_for_brand(brand);
            assert_eq!(crate::typedarray::type_for_kind(kind) & 0x1f, brand);
            assert_eq!(
                owner_family(crate::typedarray::type_for_kind(kind)),
                Some(44 + brand as u32)
            );
            let expected = match identity {
                Identity::Uint8ClampedArray | Identity::Int8Array => 1,
                Identity::Uint16Array | Identity::Int16Array | Identity::Float16Array => 2,
                Identity::Uint32Array | Identity::Int32Array | Identity::Float32Array => 4,
                _ => 8,
            };
            assert_eq!(
                crate::typedarray::elem_size_for_kind(kind),
                expected,
                "{brand}"
            );
        }
        assert_eq!(factory_identity(3), Some(Identity::DataView));
        assert_eq!(typed_brand_of_identity(Identity::Uint8Array), None);
        assert_eq!(factory_identity(2), None);
        assert_eq!(factory_identity(FACTORY_KINDS), None);
        assert!(!is_typed_brand_family(15) && !is_typed_brand_family(DATA_VIEW_FAMILY));
        assert!(!is_typed_brand_family(56));
        let data_view = crate::gc::GC_TYPE_BUFFER_DATA_VIEW | crate::codegen_abi::BYTES_TYPE_VIEW;
        assert_eq!(owner_family(data_view), Some(DATA_VIEW_FAMILY));
        assert_eq!(owner_family(crate::gc::GC_TYPE_BUFFER_UINT8ARRAY), None);
    }

    #[test]
    fn data_view_tables_are_complete_and_pointer_stable() {
        let methods = crate::object::dataview_proto_thunks::native_dataview_methods();
        for suffix in [
            "Int8",
            "Uint8",
            "Int16",
            "Uint16",
            "Int32",
            "Uint32",
            "Float16",
            "Float32",
            "Float64",
            "BigInt64",
            "BigUint64",
        ] {
            for (prefix, length) in [("get", 1), ("set", 2)] {
                let name = format!("{prefix}{suffix}");
                let entry = methods
                    .iter()
                    .find(|(n, _, _)| *n == name)
                    .expect("method listed");
                assert_eq!(entry.1, length, "{name}.length");
                assert!(is_method_info(entry.2));
            }
        }
        let again = crate::object::dataview_proto_thunks::native_dataview_methods();
        for (a, b) in methods.iter().zip(again.iter()) {
            assert!(std::ptr::eq(a.2, b.2));
        }
        let accessors = crate::object::dataview_proto_thunks::native_dataview_accessors();
        let names: Vec<_> = accessors.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["buffer", "byteLength", "byteOffset"]);
        for (_, info) in accessors {
            assert!(super::super::is_method_info(info));
        }
    }
}
