// The declared layouts of `%TypedArray%.prototype` and the twelve typed-array
// kind prototypes (CHAINIMG P2's typed-array parents), beside
// `family_prototypes.rs`: each layout's keys are the realm's own-key order of
// that prototype and its attribute bytes the builtin descriptors. R-UNBORN-CALL
// reads them (`ATOMS`, `runtime_layouts::declared_key`) to answer a call
// through an unborn kind prototype without its birth; the premise test
// `global_this::unborn_call_tests::declared_methods_are_born_builtins` keeps
// each one equal to the prototype the realm births.

/// The keys `%TypedArray%.prototype` and the kind prototypes add; a key
/// another layout or the literal image declares is reused.
mod typed_array_prototype_atoms {
    use super::*;
    runtime_atom!(reuse TA_ATOM_BUFFER, "buffer", "627566666572");
    runtime_atom!(TA_ATOM_BYTE_LENGTH, "byteLength", "627974654c656e677468");
    runtime_atom!(TA_ATOM_BYTE_OFFSET, "byteOffset", "627974654f6666736574");
    runtime_atom!(reuse TA_ATOM_MAP, "map", "6d6170");
    runtime_atom!(reuse TA_ATOM_SET, "set", "736574");
    runtime_atom!(TA_ATOM_SUBARRAY, "subarray", "7375626172726179");
    runtime_atom!(TA_ATOM_BYTES_PER_ELEMENT, "BYTES_PER_ELEMENT", "42595445535f5045525f454c454d454e54");
    runtime_atom!(TA_ATOM_TO_BASE64, "toBase64", "746f426173653634");
    runtime_atom!(TA_ATOM_SET_FROM_BASE64, "setFromBase64", "73657446726f6d426173653634");
    runtime_atom!(TA_ATOM_TO_HEX, "toHex", "746f486578");
    runtime_atom!(TA_ATOM_SET_FROM_HEX, "setFromHex", "73657446726f6d486578");
}
use typed_array_prototype_atoms::*;

// `%TypedArray%.prototype` (ECMA-262 §23.2.3), in the realm's own-key order:
// `constructor`, the four accessors, the methods, then the symbol keys.
// `toString` is `%Array.prototype.toString%`, `@@iterator` is `values`.
runtime_layout!(TYPED_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0019, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BUFFER => BUILTIN_GETTER,
    TA_ATOM_BYTE_LENGTH => BUILTIN_GETTER,
    TA_ATOM_BYTE_OFFSET => BUILTIN_GETTER,
    BP_ATOM_LENGTH => BUILTIN_GETTER,
    BP_ATOM_ENTRIES => BUILTIN_METHOD,
    BP_ATOM_KEYS => BUILTIN_METHOD,
    BP_ATOM_VALUES => BUILTIN_METHOD,
    BP_ATOM_AT => BUILTIN_METHOD,
    BP_ATOM_COPY_WITHIN => BUILTIN_METHOD,
    BP_ATOM_EVERY => BUILTIN_METHOD,
    BP_ATOM_FILL => BUILTIN_METHOD,
    BP_ATOM_FILTER => BUILTIN_METHOD,
    BP_ATOM_FIND => BUILTIN_METHOD,
    BP_ATOM_FIND_INDEX => BUILTIN_METHOD,
    BP_ATOM_FIND_LAST => BUILTIN_METHOD,
    BP_ATOM_FIND_LAST_INDEX => BUILTIN_METHOD,
    BP_ATOM_FOR_EACH => BUILTIN_METHOD,
    BP_ATOM_INCLUDES => BUILTIN_METHOD,
    BP_ATOM_INDEX_OF => BUILTIN_METHOD,
    BP_ATOM_JOIN => BUILTIN_METHOD,
    BP_ATOM_LAST_INDEX_OF => BUILTIN_METHOD,
    TA_ATOM_MAP => BUILTIN_METHOD,
    BP_ATOM_REVERSE => BUILTIN_METHOD,
    BP_ATOM_REDUCE => BUILTIN_METHOD,
    BP_ATOM_REDUCE_RIGHT => BUILTIN_METHOD,
    TA_ATOM_SET => BUILTIN_METHOD,
    BP_ATOM_SLICE => BUILTIN_METHOD,
    BP_ATOM_SOME => BUILTIN_METHOD,
    BP_ATOM_SORT => BUILTIN_METHOD,
    TA_ATOM_SUBARRAY => BUILTIN_METHOD,
    BP_ATOM_TO_REVERSED => BUILTIN_METHOD,
    BP_ATOM_TO_SORTED => BUILTIN_METHOD,
    BP_ATOM_WITH => BUILTIN_METHOD,
    BP_ATOM_TO_LOCALE_STRING => BUILTIN_METHOD,
    BP_ATOM_TO_STRING => BUILTIN_METHOD,
    ATOM_SYMBOL_TO_STRING_TAG => BUILTIN_GETTER,
    ATOM_SYMBOL_ITERATOR => BUILTIN_METHOD,
]);

// The kind prototypes (ECMA-262 §23.2.7): `constructor` and the read-only
// `BYTES_PER_ELEMENT`; every method is inherited from `%TypedArray%.prototype`.
runtime_layout!(INT8_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_001A, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
// `%Uint8Array.prototype%` adds the base64 / hex methods (ECMA-262 §23.3.2).
runtime_layout!(UINT8_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_001B, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
    TA_ATOM_TO_BASE64 => BUILTIN_METHOD,
    TA_ATOM_SET_FROM_BASE64 => BUILTIN_METHOD,
    TA_ATOM_TO_HEX => BUILTIN_METHOD,
    TA_ATOM_SET_FROM_HEX => BUILTIN_METHOD,
]);
runtime_layout!(UINT8_CLAMPED_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_001C, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(INT16_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_001D, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(UINT16_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_001E, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(INT32_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_001F, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(UINT32_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0020, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(FLOAT16_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0021, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(FLOAT32_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0022, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(FLOAT64_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0023, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(BIGINT64_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0024, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);
runtime_layout!(BIGUINT64_ARRAY_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0025, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TA_ATOM_BYTES_PER_ELEMENT => BUILTIN_FROZEN,
]);

/// The declaration of element `kind`'s intrinsic prototype (`ATOMS` of its
/// layout above), or None for a non-kind.
pub(crate) fn typed_array_kind_prototype_atoms(kind: u8) -> Option<&'static [LayoutAtom]> {
    use crate::typedarray as k;
    Some(match kind {
        k::KIND_INT8 => INT8_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_UINT8 => UINT8_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_UINT8_CLAMPED => UINT8_CLAMPED_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_INT16 => INT16_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_UINT16 => UINT16_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_INT32 => INT32_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_UINT32 => UINT32_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_FLOAT16 => FLOAT16_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_FLOAT32 => FLOAT32_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_FLOAT64 => FLOAT64_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_BIGINT64 => BIGINT64_ARRAY_PROTOTYPE::ATOMS,
        k::KIND_BIGUINT64 => BIGUINT64_ARRAY_PROTOTYPE::ATOMS,
        _ => return None,
    })
}

/// The position of the `%TypedArray%.prototype` method whose key hashes to
/// `hash` (`atom_hash`) in that prototype's declaration, proven when the
/// constant is evaluated: exactly one key of `TYPED_ARRAY_PROTOTYPE` has the
/// hash and it is a builtin METHOD, and no kind prototype declares a key of
/// that hash. So `Get` on a typed array whose kind prototype holds only its
/// declared keys reaches the method on `%TypedArray%.prototype`, whose born
/// own-key list is the declaration (premise test
/// `unborn_call_tests::declared_methods_are_born_builtins`): the key sits at
/// this position. The caller compares the key there when it reads it.
pub(crate) const fn typed_array_method_position(hash: u64) -> u32 {
    let atoms = TYPED_ARRAY_PROTOTYPE::ATOMS;
    let mut position = u32::MAX;
    let mut i = 0;
    while i < atoms.len() {
        if atoms[i].1 == hash {
            assert!(position == u32::MAX, "two %TypedArray%.prototype keys share the hash");
            assert!(atoms[i].2 == BUILTIN_METHOD, "the key is not a declared builtin method");
            position = i as u32;
        }
        i += 1;
    }
    assert!(position != u32::MAX, "%TypedArray%.prototype declares no such key");
    let kinds: [&[LayoutAtom]; 12] = [
        INT8_ARRAY_PROTOTYPE::ATOMS,
        UINT8_ARRAY_PROTOTYPE::ATOMS,
        UINT8_CLAMPED_ARRAY_PROTOTYPE::ATOMS,
        INT16_ARRAY_PROTOTYPE::ATOMS,
        UINT16_ARRAY_PROTOTYPE::ATOMS,
        INT32_ARRAY_PROTOTYPE::ATOMS,
        UINT32_ARRAY_PROTOTYPE::ATOMS,
        FLOAT16_ARRAY_PROTOTYPE::ATOMS,
        FLOAT32_ARRAY_PROTOTYPE::ATOMS,
        FLOAT64_ARRAY_PROTOTYPE::ATOMS,
        BIGINT64_ARRAY_PROTOTYPE::ATOMS,
        BIGUINT64_ARRAY_PROTOTYPE::ATOMS,
    ];
    let mut k = 0;
    while k < kinds.len() {
        let mut j = 0;
        while j < kinds[k].len() {
            assert!(kinds[k][j].1 != hash, "a kind prototype declares the key");
            j += 1;
        }
        k += 1;
    }
    position
}
