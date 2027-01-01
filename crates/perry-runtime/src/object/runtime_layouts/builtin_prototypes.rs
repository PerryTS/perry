// `%Object.prototype%`, `%Function.prototype%` and `%Array.prototype%`'s
// named holder, plus the generator intrinsic holders, as static layouts
// (object model §3.6: builtin prototypes are
// families with runtime-defined static layouts; step 6 slice 3b-i). Each
// prototype is born on its layout and the realm's population fills every
// declared slot, so its own keys are exactly its key list (plus whatever the
// program adds later, which sets its shadow bit): no builtin of these families
// is answered outside the list, and a list miss proves absence.
//
// Keys are static atoms; the key order is the own-key order; the attribute
// bytes are the builtin descriptors.

/// The attribute byte of a builtin method: writable, not enumerable,
/// configurable.
const BUILTIN_METHOD: u8 = crate::object::key_attrs::ENTRY_NON_ENUMERABLE;
/// A function's `length` and `name`: read-only, not enumerable, configurable.
const BUILTIN_READ_ONLY: u8 =
    crate::object::key_attrs::ENTRY_NON_ENUMERABLE | crate::object::key_attrs::ENTRY_NON_WRITABLE;
/// `Object.prototype.__proto__`, and `Function.prototype.caller` /
/// `arguments`: an accessor with a getter and a setter, not enumerable,
/// configurable.
const BUILTIN_ACCESSOR: u8 = crate::object::key_attrs::ENTRY_NON_ENUMERABLE
    | crate::object::key_attrs::ENTRY_ACCESSOR
    | crate::object::key_attrs::ENTRY_HAS_GET
    | crate::object::key_attrs::ENTRY_HAS_SET;
/// `Function.prototype[@@hasInstance]` (ECMA-262 20.2.3.6): not writable,
/// not enumerable, not configurable.
const BUILTIN_FROZEN: u8 = crate::object::key_attrs::ENTRY_NON_WRITABLE
    | crate::object::key_attrs::ENTRY_NON_ENUMERABLE
    | crate::object::key_attrs::ENTRY_NON_CONFIGURABLE;

/// `ShapeObjectKind::OrdinaryUnmarked` / `CallableOrdinary` codes: a store is
/// never admitted on a builtin prototype by its layout alone, so every write
/// reaches the funnel that sets its shadow bit.
pub(crate) const LAYOUT_KIND_UNMARKED: u8 = 4;
pub(crate) const LAYOUT_KIND_CALLABLE: u8 = 11;

mod builtin_prototype_atoms {
    use super::*;
    runtime_atom!(BP_ATOM_NEXT, "next", "6e657874");
    runtime_atom!(BP_ATOM_RETURN, "return", "72657475726e");
    runtime_atom!(BP_ATOM_THROW, "throw", "7468726f77");
    runtime_atom!(reuse BP_ATOM_CONSTRUCTOR, "constructor", "636f6e7374727563746f72");
    runtime_atom!(
        BP_ATOM_DEFINE_GETTER,
        "__defineGetter__",
        "5f5f646566696e654765747465725f5f"
    );
    runtime_atom!(
        BP_ATOM_DEFINE_SETTER,
        "__defineSetter__",
        "5f5f646566696e655365747465725f5f"
    );
    runtime_atom!(
        BP_ATOM_HAS_OWN_PROPERTY,
        "hasOwnProperty",
        "6861734f776e50726f7065727479"
    );
    runtime_atom!(
        BP_ATOM_LOOKUP_GETTER,
        "__lookupGetter__",
        "5f5f6c6f6f6b75704765747465725f5f"
    );
    runtime_atom!(
        BP_ATOM_LOOKUP_SETTER,
        "__lookupSetter__",
        "5f5f6c6f6f6b75705365747465725f5f"
    );
    runtime_atom!(
        BP_ATOM_IS_PROTOTYPE_OF,
        "isPrototypeOf",
        "697350726f746f747970654f66"
    );
    runtime_atom!(
        BP_ATOM_PROPERTY_IS_ENUMERABLE,
        "propertyIsEnumerable",
        "70726f70657274794973456e756d657261626c65"
    );
    runtime_atom!(BP_ATOM_TO_STRING, "toString", "746f537472696e67");
    runtime_atom!(BP_ATOM_VALUE_OF, "valueOf", "76616c75654f66");
    runtime_atom!(BP_ATOM_PROTO, "__proto__", "5f5f70726f746f5f5f");
    runtime_atom!(
        BP_ATOM_TO_LOCALE_STRING,
        "toLocaleString",
        "746f4c6f63616c65537472696e67"
    );
    runtime_atom!(reuse BP_ATOM_LENGTH, "length", "6c656e677468");
    runtime_atom!(reuse BP_ATOM_NAME, "name", "6e616d65");
    runtime_atom!(BP_ATOM_APPLY, "apply", "6170706c79");
    runtime_atom!(BP_ATOM_BIND, "bind", "62696e64");
    runtime_atom!(BP_ATOM_CALL, "call", "63616c6c");
    runtime_atom!(BP_ATOM_ARGUMENTS, "arguments", "617267756d656e7473");
    runtime_atom!(BP_ATOM_CALLER, "caller", "63616c6c6572");
    runtime_atom!(BP_ATOM_SLICE, "slice", "736c696365");
    runtime_atom!(BP_ATOM_ENTRIES, "entries", "656e7472696573");
    runtime_atom!(BP_ATOM_FLAT_MAP, "flatMap", "666c61744d6170");
    runtime_atom!(BP_ATOM_KEYS, "keys", "6b657973");
    runtime_atom!(BP_ATOM_TO_REVERSED, "toReversed", "746f5265766572736564");
    runtime_atom!(BP_ATOM_TO_SORTED, "toSorted", "746f536f72746564");
    runtime_atom!(BP_ATOM_TO_SPLICED, "toSpliced", "746f53706c69636564");
    runtime_atom!(BP_ATOM_WITH, "with", "77697468");
    runtime_atom!(BP_ATOM_FLAT, "flat", "666c6174");
    runtime_atom!(BP_ATOM_VALUES, "values", "76616c756573");
    runtime_atom!(BP_ATOM_POP, "pop", "706f70");
    runtime_atom!(reuse BP_ATOM_SHIFT, "shift", "7368696674");
    runtime_atom!(BP_ATOM_REVERSE, "reverse", "72657665727365");
    runtime_atom!(BP_ATOM_PUSH, "push", "70757368");
    runtime_atom!(BP_ATOM_UNSHIFT, "unshift", "756e7368696674");
    runtime_atom!(BP_ATOM_SPLICE, "splice", "73706c696365");
    runtime_atom!(BP_ATOM_FILL, "fill", "66696c6c");
    runtime_atom!(BP_ATOM_COPY_WITHIN, "copyWithin", "636f707957697468696e");
    runtime_atom!(BP_ATOM_SORT, "sort", "736f7274");
    runtime_atom!(BP_ATOM_FOR_EACH, "forEach", "666f7245616368");
    runtime_atom!(reuse BP_ATOM_MAP, "map", "6d6170");
    runtime_atom!(BP_ATOM_FILTER, "filter", "66696c746572");
    runtime_atom!(BP_ATOM_SOME, "some", "736f6d65");
    runtime_atom!(BP_ATOM_EVERY, "every", "6576657279");
    runtime_atom!(BP_ATOM_FIND, "find", "66696e64");
    runtime_atom!(BP_ATOM_FIND_INDEX, "findIndex", "66696e64496e646578");
    runtime_atom!(BP_ATOM_FIND_LAST, "findLast", "66696e644c617374");
    runtime_atom!(
        BP_ATOM_FIND_LAST_INDEX,
        "findLastIndex",
        "66696e644c617374496e646578"
    );
    runtime_atom!(BP_ATOM_REDUCE, "reduce", "726564756365");
    runtime_atom!(
        BP_ATOM_REDUCE_RIGHT,
        "reduceRight",
        "7265647563655269676874"
    );
    runtime_atom!(BP_ATOM_INDEX_OF, "indexOf", "696e6465784f66");
    runtime_atom!(
        BP_ATOM_LAST_INDEX_OF,
        "lastIndexOf",
        "6c617374496e6465784f66"
    );
    runtime_atom!(BP_ATOM_INCLUDES, "includes", "696e636c75646573");
    runtime_atom!(BP_ATOM_AT, "at", "6174");
    runtime_atom!(BP_ATOM_JOIN, "join", "6a6f696e");
    runtime_atom!(BP_ATOM_CONCAT, "concat", "636f6e636174");
}
pub(crate) use builtin_prototype_atoms::*;

/// The keys `%Map.prototype%` and `%Set.prototype%` add (CHAINIMG P2); a key
/// another layout already declares is reused.
mod collection_prototype_atoms {
    use super::*;
    runtime_atom!(reuse CP_ATOM_SIZE, "size", "73697a65");
    runtime_atom!(reuse CP_ATOM_GET, "get", "676574");
    runtime_atom!(reuse CP_ATOM_HAS, "has", "686173");
    runtime_atom!(reuse CP_ATOM_SET, "set", "736574");
    runtime_atom!(
        CP_ATOM_GET_OR_INSERT,
        "getOrInsert",
        "6765744f72496e73657274"
    );
    runtime_atom!(
        CP_ATOM_GET_OR_INSERT_COMPUTED,
        "getOrInsertComputed",
        "6765744f72496e73657274436f6d7075746564"
    );
    runtime_atom!(CP_ATOM_CLEAR, "clear", "636c656172");
    runtime_atom!(CP_ATOM_DELETE, "delete", "64656c657465");
    runtime_atom!(CP_ATOM_ADD, "add", "616464");
    runtime_atom!(CP_ATOM_UNION, "union", "756e696f6e");
    runtime_atom!(
        CP_ATOM_INTERSECTION,
        "intersection",
        "696e74657273656374696f6e"
    );
    runtime_atom!(CP_ATOM_DIFFERENCE, "difference", "646966666572656e6365");
    runtime_atom!(
        CP_ATOM_SYMMETRIC_DIFFERENCE,
        "symmetricDifference",
        "73796d6d6574726963446966666572656e6365"
    );
    runtime_atom!(CP_ATOM_IS_SUBSET_OF, "isSubsetOf", "69735375627365744f66");
    runtime_atom!(
        CP_ATOM_IS_SUPERSET_OF,
        "isSupersetOf",
        "697353757065727365744f66"
    );
    runtime_atom!(
        CP_ATOM_IS_DISJOINT_FROM,
        "isDisjointFrom",
        "69734469736a6f696e7446726f6d"
    );
}
use collection_prototype_atoms::*;
pub(crate) use native_constructor_atoms::NC_ATOM_PROTOTYPE as BP_ATOM_PROTOTYPE;

/// `Symbol.hasInstance` as a layout key (a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[linkage = "weak_odr"]
#[unsafe(export_name = "perry_atom_well_known_hasInstance")]
static ATOM_SYMBOL_HAS_INSTANCE: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(WELL_KNOWN_SYMBOL_HAS_INSTANCE),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: WELL_KNOWN_SYMBOL_HAS_INSTANCE,
};
const WELL_KNOWN_SYMBOL_HAS_INSTANCE: u32 = 2;

/// `Symbol.toStringTag` as a layout key (a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[linkage = "weak_odr"]
#[unsafe(export_name = "perry_atom_well_known_toStringTag")]
static ATOM_SYMBOL_TO_STRING_TAG: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(WELL_KNOWN_SYMBOL_TO_STRING_TAG),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: WELL_KNOWN_SYMBOL_TO_STRING_TAG,
};
const WELL_KNOWN_SYMBOL_TO_STRING_TAG: u32 = 4;
const _: () = assert!(
    crate::codegen_abi::WELL_KNOWN_SYMBOLS[WELL_KNOWN_SYMBOL_TO_STRING_TAG as usize].len() == 11,
    "`toStringTag` is well-known symbol 4"
);

/// `Symbol.unscopables` as a layout key (a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[linkage = "weak_odr"]
#[unsafe(export_name = "perry_atom_well_known_unscopables")]
static ATOM_SYMBOL_UNSCOPABLES: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(WELL_KNOWN_SYMBOL_UNSCOPABLES),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: WELL_KNOWN_SYMBOL_UNSCOPABLES,
};
const WELL_KNOWN_SYMBOL_UNSCOPABLES: u32 = 12;
const _: () = assert!(
    crate::codegen_abi::WELL_KNOWN_SYMBOLS[WELL_KNOWN_SYMBOL_UNSCOPABLES as usize].len() == 11,
    "`unscopables` is well-known symbol 12"
);

/// A getter-only accessor (`Map.prototype.size`): not enumerable,
/// configurable.
const BUILTIN_GETTER: u8 = crate::object::key_attrs::ENTRY_NON_ENUMERABLE
    | crate::object::key_attrs::ENTRY_ACCESSOR
    | crate::object::key_attrs::ENTRY_HAS_GET;
const _: () = assert!(
    crate::codegen_abi::WELL_KNOWN_SYMBOLS[WELL_KNOWN_SYMBOL_HAS_INSTANCE as usize].len() == 11,
    "`hasInstance` is well-known symbol 2"
);

// `%Object.prototype%`: ECMA-262 §20.1.3 and Annex B §B.2.2, in V8's own-key
// order. Its [[Prototype]] is null.
runtime_layout!(OBJECT_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0010, 0,
    crate::object::layout_desc::LAYOUT_PROTO_NULL, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    BP_ATOM_DEFINE_GETTER => BUILTIN_METHOD,
    BP_ATOM_DEFINE_SETTER => BUILTIN_METHOD,
    BP_ATOM_HAS_OWN_PROPERTY @ perry_abi::OBJECT_PROTO_HAS_OWN_SLOT => BUILTIN_METHOD,
    BP_ATOM_LOOKUP_GETTER => BUILTIN_METHOD,
    BP_ATOM_LOOKUP_SETTER => BUILTIN_METHOD,
    BP_ATOM_IS_PROTOTYPE_OF => BUILTIN_METHOD,
    BP_ATOM_PROPERTY_IS_ENUMERABLE => BUILTIN_METHOD,
    BP_ATOM_TO_STRING => BUILTIN_METHOD,
    BP_ATOM_VALUE_OF => BUILTIN_METHOD,
    BP_ATOM_PROTO => BUILTIN_ACCESSOR,
    BP_ATOM_TO_LOCALE_STRING => BUILTIN_METHOD,
], realm = ["Object.prototype"], chain_image = OBJECT_PROTOTYPE);

// `%Function.prototype%` (a callable ordinary object): ECMA-262 §20.2.3 and
// the restricted `caller` / `arguments` accessors of §10.2.4
// (AddRestrictedFunctionProperties), in V8's own-key order: the restricted
// accessors are created last, after `toString`. `valueOf` and
// `toLocaleString` are not its own: it inherits them from
// `%Object.prototype%`. The storage slots are independent of the key order:
// `builtin_method::function_receiver` reads apply/bind/call at slots 5/6/7.
runtime_layout!(FUNCTION_PROTOTYPE, untyped, kind = LAYOUT_KIND_CALLABLE, 0x5254_0011, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_LENGTH @ 0 => BUILTIN_READ_ONLY,
    BP_ATOM_NAME @ 1 => BUILTIN_READ_ONLY,
    BP_ATOM_CONSTRUCTOR @ 4 => BUILTIN_METHOD,
    BP_ATOM_APPLY @ perry_abi::FUNCTION_PROTO_APPLY_SLOT => BUILTIN_METHOD,
    BP_ATOM_BIND @ perry_abi::FUNCTION_PROTO_BIND_SLOT => BUILTIN_METHOD,
    BP_ATOM_CALL @ perry_abi::FUNCTION_PROTO_CALL_SLOT => BUILTIN_METHOD,
    BP_ATOM_TO_STRING @ 8 => BUILTIN_METHOD,
    BP_ATOM_ARGUMENTS @ 2 => BUILTIN_ACCESSOR,
    BP_ATOM_CALLER @ 3 => BUILTIN_ACCESSOR,
    ATOM_SYMBOL_HAS_INSTANCE => BUILTIN_FROZEN,
], realm = ["Function.prototype"], chain_image = FUNCTION_PROTOTYPE);

// `%Array.prototype%`'s named layout (`ArrayHeader.named`, object model step
// 7): `Symbol.iterator` is its fixed slot 0, so array iteration reads one
// slot; every builtin method follows it.
runtime_layout!(ARRAY_PROTOTYPE_NAMED, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_000C, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    ATOM_SYMBOL_ITERATOR => BUILTIN_METHOD,
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    BP_ATOM_SLICE => BUILTIN_METHOD,
    BP_ATOM_TO_STRING => BUILTIN_METHOD,
    BP_ATOM_ENTRIES => BUILTIN_METHOD,
    BP_ATOM_FLAT_MAP => BUILTIN_METHOD,
    BP_ATOM_KEYS => BUILTIN_METHOD,
    BP_ATOM_TO_LOCALE_STRING => BUILTIN_METHOD,
    BP_ATOM_TO_REVERSED => BUILTIN_METHOD,
    BP_ATOM_TO_SORTED => BUILTIN_METHOD,
    BP_ATOM_TO_SPLICED => BUILTIN_METHOD,
    BP_ATOM_WITH => BUILTIN_METHOD,
    BP_ATOM_FLAT => BUILTIN_METHOD,
    BP_ATOM_VALUES => BUILTIN_METHOD,
    BP_ATOM_POP => BUILTIN_METHOD,
    BP_ATOM_SHIFT => BUILTIN_METHOD,
    BP_ATOM_REVERSE => BUILTIN_METHOD,
    BP_ATOM_PUSH => BUILTIN_METHOD,
    BP_ATOM_UNSHIFT => BUILTIN_METHOD,
    BP_ATOM_SPLICE => BUILTIN_METHOD,
    BP_ATOM_FILL => BUILTIN_METHOD,
    BP_ATOM_COPY_WITHIN => BUILTIN_METHOD,
    BP_ATOM_SORT => BUILTIN_METHOD,
    BP_ATOM_FOR_EACH => BUILTIN_METHOD,
    BP_ATOM_MAP => BUILTIN_METHOD,
    BP_ATOM_FILTER => BUILTIN_METHOD,
    BP_ATOM_SOME => BUILTIN_METHOD,
    BP_ATOM_EVERY => BUILTIN_METHOD,
    BP_ATOM_FIND => BUILTIN_METHOD,
    BP_ATOM_FIND_INDEX => BUILTIN_METHOD,
    BP_ATOM_FIND_LAST => BUILTIN_METHOD,
    BP_ATOM_FIND_LAST_INDEX => BUILTIN_METHOD,
    BP_ATOM_REDUCE => BUILTIN_METHOD,
    BP_ATOM_REDUCE_RIGHT => BUILTIN_METHOD,
    BP_ATOM_INDEX_OF => BUILTIN_METHOD,
    BP_ATOM_LAST_INDEX_OF => BUILTIN_METHOD,
    BP_ATOM_INCLUDES => BUILTIN_METHOD,
    BP_ATOM_AT => BUILTIN_METHOD,
    BP_ATOM_JOIN => BUILTIN_METHOD,
    BP_ATOM_CONCAT => BUILTIN_METHOD,
    ATOM_SYMBOL_UNSCOPABLES => BUILTIN_READ_ONLY,
], realm = ["Array.prototype"], chain_image = ARRAY_PROTOTYPE_NAMED);
// `%Map.prototype%` (ECMA-262 §24.1.3), in the realm's own-key order (the
// order its population defines them). `@@iterator` is `entries` itself.
runtime_layout!(MAP_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0013, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    CP_ATOM_SIZE => BUILTIN_GETTER,
    CP_ATOM_CLEAR => BUILTIN_METHOD,
    CP_ATOM_DELETE => BUILTIN_METHOD,
    BP_ATOM_ENTRIES => BUILTIN_METHOD,
    BP_ATOM_FOR_EACH => BUILTIN_METHOD,
    CP_ATOM_GET => BUILTIN_METHOD,
    CP_ATOM_HAS => BUILTIN_METHOD,
    BP_ATOM_KEYS => BUILTIN_METHOD,
    CP_ATOM_SET => BUILTIN_METHOD,
    BP_ATOM_VALUES => BUILTIN_METHOD,
    CP_ATOM_GET_OR_INSERT => BUILTIN_METHOD,
    CP_ATOM_GET_OR_INSERT_COMPUTED => BUILTIN_METHOD,
    ATOM_SYMBOL_TO_STRING_TAG => BUILTIN_READ_ONLY,
    ATOM_SYMBOL_ITERATOR => BUILTIN_METHOD,
], realm = ["Map.prototype", "performance.createHistogram", "performance.monitorEventLoopDelay", "node:sys.getSystemErrorMap"], chain_image = MAP_PROTOTYPE);

// `%Set.prototype%` (ECMA-262 §24.2.4 and the set-methods proposal), in the
// realm's own-key order. `values` and `@@iterator` are `keys` itself. An HTTP
// server keeps its `uniqueHeaders` in a Set.
runtime_layout!(SET_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0014, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    CP_ATOM_SIZE => BUILTIN_GETTER,
    CP_ATOM_UNION => BUILTIN_METHOD,
    CP_ATOM_INTERSECTION => BUILTIN_METHOD,
    CP_ATOM_DIFFERENCE => BUILTIN_METHOD,
    CP_ATOM_SYMMETRIC_DIFFERENCE => BUILTIN_METHOD,
    CP_ATOM_IS_SUBSET_OF => BUILTIN_METHOD,
    CP_ATOM_IS_SUPERSET_OF => BUILTIN_METHOD,
    CP_ATOM_IS_DISJOINT_FROM => BUILTIN_METHOD,
    CP_ATOM_ADD => BUILTIN_METHOD,
    CP_ATOM_CLEAR => BUILTIN_METHOD,
    CP_ATOM_DELETE => BUILTIN_METHOD,
    BP_ATOM_ENTRIES => BUILTIN_METHOD,
    BP_ATOM_FOR_EACH => BUILTIN_METHOD,
    CP_ATOM_HAS => BUILTIN_METHOD,
    BP_ATOM_KEYS => BUILTIN_METHOD,
    BP_ATOM_VALUES => BUILTIN_METHOD,
    ATOM_SYMBOL_TO_STRING_TAG => BUILTIN_READ_ONLY,
    ATOM_SYMBOL_ITERATOR => BUILTIN_METHOD,
], realm = ["Set.prototype", "node:http.Server", "node:http.createServer", "node:https.Server", "node:https.createServer"], chain_image = SET_PROTOTYPE);

/// The fixed slot of `Symbol.iterator` in [`ARRAY_PROTOTYPE_NAMED`].
pub(crate) const ARRAY_PROTOTYPE_ITERATOR_SLOT: u32 = 0;

/// Is `obj` on a builtin prototype's declared layout? Such a
/// prototype's layout is its authority for life (only a program write moves
/// it, and sets its shadow bit): nothing the runtime learns about it is
/// stamped as another layout id. A compare against the layouts' fixed words,
/// which are constants whether or not the program defines the layout: a
/// program whose realm does not reach `Set.prototype` carries no
/// `SET_PROTOTYPE` descriptor, and asking about another prototype must not
/// read it (`desc()` aborts there).
///
/// # Safety
/// `obj` is a live `ObjectHeader`.
pub(crate) unsafe fn on_declared_prototype_layout(obj: *const crate::object::ObjectHeader) -> bool {
    let id = crate::object::layout_desc::layout_id_of_word((*obj).parent_class_id);
    [
        OBJECT_PROTOTYPE::WORD,
        FUNCTION_PROTOTYPE::WORD,
        ARRAY_PROTOTYPE_NAMED::WORD,
        MAP_PROTOTYPE::WORD,
        SET_PROTOTYPE::WORD,
        REGEXP_PROTOTYPE::WORD,
        TEXT_DECODER_PROTOTYPE::WORD,
        EVENT_TARGET_PROTOTYPE::WORD,
        ERROR_PROTOTYPE::WORD,
    ]
    .contains(&id)
}

/// Is layout `id` one the runtime fills slot by slot (R-DECL-FILL,
/// `layout_desc::DeclFill`)? Its prototype's chain node is established after
/// the last fill, not at birth. A compare against the fixed words.
#[inline]
pub(crate) fn declared_fill_layout(id: u32) -> bool {
    id == MAP_PROTOTYPE::WORD
        || id == SET_PROTOTYPE::WORD
        || id == REGEXP_PROTOTYPE::WORD
        || id == TEXT_DECODER_PROTOTYPE::WORD
        || id == EVENT_TARGET_PROTOTYPE::WORD
        || id == ERROR_PROTOTYPE::WORD
        || typed_array_prototype_desc(id).is_some()
}

/// The fill of `obj` when it is a prototype newborn on a layout the runtime
/// fills ([`declared_fill_layout`]), else None.
///
/// # Safety
/// `obj` is null or a live `ObjectHeader`.
pub(crate) unsafe fn decl_fill_of(
    obj: *mut crate::object::ObjectHeader,
) -> Option<crate::object::layout_desc::DeclFill> {
    if obj.is_null() {
        return None;
    }
    let word = (*obj).parent_class_id;
    let desc = match word {
        w if w == MAP_PROTOTYPE::WORD => MAP_PROTOTYPE::desc(),
        w if w == SET_PROTOTYPE::WORD => SET_PROTOTYPE::desc(),
        w if w == REGEXP_PROTOTYPE::WORD => REGEXP_PROTOTYPE::desc(),
        w if w == TEXT_DECODER_PROTOTYPE::WORD => TEXT_DECODER_PROTOTYPE::desc(),
        w if w == EVENT_TARGET_PROTOTYPE::WORD => EVENT_TARGET_PROTOTYPE::desc(),
        w if w == ERROR_PROTOTYPE::WORD => ERROR_PROTOTYPE::desc(),
        w => typed_array_prototype_desc(w)?,
    };
    Some(crate::object::layout_desc::DeclFill::of(obj, desc, word))
}

/// The fill position of `@@toStringTag` in `obj`'s declared layout, when the
/// layout is filled and declares one: the WebIDL tag installer fills it.
///
/// # Safety
/// `obj` is null or a live `ObjectHeader`.
pub(crate) unsafe fn decl_fill_tag_position(
    obj: *const crate::object::ObjectHeader,
) -> Option<u32> {
    if obj.is_null() {
        return None;
    }
    match (*obj).parent_class_id {
        w if w == MAP_PROTOTYPE::WORD => Some(map_proto_pos::TO_STRING_TAG),
        w if w == SET_PROTOTYPE::WORD => Some(set_proto_pos::TO_STRING_TAG),
        w if w == TEXT_DECODER_PROTOTYPE::WORD => Some(text_decoder_proto_pos::TO_STRING_TAG),
        w if w == EVENT_TARGET_PROTOTYPE::WORD => Some(event_target_proto_pos::TO_STRING_TAG),
        _ => None,
    }
}

/// `constructor`'s position in every filled layout: its first key.
pub(crate) const DECL_FILL_CONSTRUCTOR: u32 = 0;
const _: () = assert!(map_proto_pos::CONSTRUCTOR == DECL_FILL_CONSTRUCTOR);
const _: () = assert!(set_proto_pos::CONSTRUCTOR == DECL_FILL_CONSTRUCTOR);

/// R-DECL-FILL: the key positions of [`MAP_PROTOTYPE`] (its key order).
pub(crate) mod map_proto_pos {
    pub(crate) const CONSTRUCTOR: u32 = 0;
    pub(crate) const SIZE: u32 = 1;
    pub(crate) const CLEAR: u32 = 2;
    pub(crate) const DELETE: u32 = 3;
    pub(crate) const ENTRIES: u32 = 4;
    pub(crate) const FOR_EACH: u32 = 5;
    pub(crate) const GET: u32 = 6;
    pub(crate) const HAS: u32 = 7;
    pub(crate) const KEYS: u32 = 8;
    pub(crate) const SET: u32 = 9;
    pub(crate) const VALUES: u32 = 10;
    pub(crate) const GET_OR_INSERT: u32 = 11;
    pub(crate) const GET_OR_INSERT_COMPUTED: u32 = 12;
    pub(crate) const TO_STRING_TAG: u32 = 13;
    pub(crate) const ITERATOR: u32 = 14;
}

/// R-DECL-FILL: the key positions of [`SET_PROTOTYPE`] (its key order). The
/// seven set-methods members take `UNION..UNION + 7` in
/// `set_methods::methods()` order.
pub(crate) mod set_proto_pos {
    pub(crate) const CONSTRUCTOR: u32 = 0;
    pub(crate) const SIZE: u32 = 1;
    pub(crate) const UNION: u32 = 2;
    pub(crate) const ADD: u32 = 9;
    pub(crate) const CLEAR: u32 = 10;
    pub(crate) const DELETE: u32 = 11;
    pub(crate) const ENTRIES: u32 = 12;
    pub(crate) const FOR_EACH: u32 = 13;
    pub(crate) const HAS: u32 = 14;
    pub(crate) const KEYS: u32 = 15;
    pub(crate) const VALUES: u32 = 16;
    pub(crate) const TO_STRING_TAG: u32 = 17;
    pub(crate) const ITERATOR: u32 = 18;
}

#[cfg(test)]
mod decl_fill_positions {
    use super::*;

    /// Every named fill position is the layout key of that member.
    #[test]
    fn map_and_set_fill_positions_name_their_layout_keys() {
        crate::object::layout_desc::register_static_layouts();
        unsafe fn at(d: *const PerryLayoutDesc, pos: u32) -> *const StaticAtom {
            (*(*d).keys.add(pos as usize)).atom
        }
        let m = MAP_PROTOTYPE::desc();
        let s = SET_PROTOTYPE::desc();
        use map_proto_pos as mp;
        use set_proto_pos as sp;
        let map_rows: [(u32, &StaticAtom); 15] = [
            (mp::CONSTRUCTOR, &BP_ATOM_CONSTRUCTOR),
            (mp::SIZE, &CP_ATOM_SIZE),
            (mp::CLEAR, &CP_ATOM_CLEAR),
            (mp::DELETE, &CP_ATOM_DELETE),
            (mp::ENTRIES, &BP_ATOM_ENTRIES),
            (mp::FOR_EACH, &BP_ATOM_FOR_EACH),
            (mp::GET, &CP_ATOM_GET),
            (mp::HAS, &CP_ATOM_HAS),
            (mp::KEYS, &BP_ATOM_KEYS),
            (mp::SET, &CP_ATOM_SET),
            (mp::VALUES, &BP_ATOM_VALUES),
            (mp::GET_OR_INSERT, &CP_ATOM_GET_OR_INSERT),
            (mp::GET_OR_INSERT_COMPUTED, &CP_ATOM_GET_OR_INSERT_COMPUTED),
            (mp::TO_STRING_TAG, &ATOM_SYMBOL_TO_STRING_TAG),
            (mp::ITERATOR, &ATOM_SYMBOL_ITERATOR),
        ];
        let set_rows: [(u32, &StaticAtom); 19] = [
            (sp::CONSTRUCTOR, &BP_ATOM_CONSTRUCTOR),
            (sp::SIZE, &CP_ATOM_SIZE),
            (sp::UNION, &CP_ATOM_UNION),
            (sp::UNION + 1, &CP_ATOM_INTERSECTION),
            (sp::UNION + 2, &CP_ATOM_DIFFERENCE),
            (sp::UNION + 3, &CP_ATOM_SYMMETRIC_DIFFERENCE),
            (sp::UNION + 4, &CP_ATOM_IS_SUBSET_OF),
            (sp::UNION + 5, &CP_ATOM_IS_SUPERSET_OF),
            (sp::UNION + 6, &CP_ATOM_IS_DISJOINT_FROM),
            (sp::ADD, &CP_ATOM_ADD),
            (sp::CLEAR, &CP_ATOM_CLEAR),
            (sp::DELETE, &CP_ATOM_DELETE),
            (sp::ENTRIES, &BP_ATOM_ENTRIES),
            (sp::FOR_EACH, &BP_ATOM_FOR_EACH),
            (sp::HAS, &CP_ATOM_HAS),
            (sp::KEYS, &BP_ATOM_KEYS),
            (sp::VALUES, &BP_ATOM_VALUES),
            (sp::TO_STRING_TAG, &ATOM_SYMBOL_TO_STRING_TAG),
            (sp::ITERATOR, &ATOM_SYMBOL_ITERATOR),
        ];
        unsafe {
            assert_eq!((*m).key_count as usize, map_rows.len());
            assert_eq!((*s).key_count as usize, set_rows.len());
            for (pos, atom) in map_rows {
                assert!(
                    std::ptr::eq(at(m, pos), atom),
                    "Map.prototype position {pos}"
                );
            }
            for (pos, atom) in set_rows {
                assert!(
                    std::ptr::eq(at(s, pos), atom),
                    "Set.prototype position {pos}"
                );
            }
        }
        let names: Vec<&str> = crate::object::collection_proto_thunks::set_methods::methods()
            .iter()
            .map(|(n, _, _)| *n)
            .collect();
        assert_eq!(
            names,
            [
                "union",
                "intersection",
                "difference",
                "symmetricDifference",
                "isSubsetOf",
                "isSupersetOf",
                "isDisjointFrom"
            ]
        );
    }
}
