// The declared layouts of the builtin prototypes born on the Freehand TUI
// first frame (CHAINIMG, R-DECL-FILL), beside `builtin_prototypes.rs`: each
// layout's keys are the realm's own-key order of that prototype and its
// attribute bytes the builtin descriptors; its positions name the slots the
// population fills.

const fn same_spelling(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// `Symbol.match` as a layout key (a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[linkage = "weak_odr"]
#[unsafe(export_name = "perry_atom_well_known_match")]
static ATOM_SYMBOL_MATCH: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(WELL_KNOWN_SYMBOL_MATCH),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: WELL_KNOWN_SYMBOL_MATCH,
};
const WELL_KNOWN_SYMBOL_MATCH: u32 = 7;
const _: () = assert!(
    same_spelling(
        crate::codegen_abi::WELL_KNOWN_SYMBOLS[WELL_KNOWN_SYMBOL_MATCH as usize],
        "match"
    ),
    "`match` is well-known symbol 7"
);

/// `Symbol.matchAll` as a layout key (a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[linkage = "weak_odr"]
#[unsafe(export_name = "perry_atom_well_known_matchAll")]
static ATOM_SYMBOL_MATCH_ALL: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(WELL_KNOWN_SYMBOL_MATCH_ALL),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: WELL_KNOWN_SYMBOL_MATCH_ALL,
};
const WELL_KNOWN_SYMBOL_MATCH_ALL: u32 = 8;
const _: () = assert!(
    same_spelling(
        crate::codegen_abi::WELL_KNOWN_SYMBOLS[WELL_KNOWN_SYMBOL_MATCH_ALL as usize],
        "matchAll"
    ),
    "`matchAll` is well-known symbol 8"
);

/// `Symbol.replace` as a layout key (a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[linkage = "weak_odr"]
#[unsafe(export_name = "perry_atom_well_known_replace")]
static ATOM_SYMBOL_REPLACE: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(WELL_KNOWN_SYMBOL_REPLACE),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: WELL_KNOWN_SYMBOL_REPLACE,
};
const WELL_KNOWN_SYMBOL_REPLACE: u32 = 9;
const _: () = assert!(
    same_spelling(
        crate::codegen_abi::WELL_KNOWN_SYMBOLS[WELL_KNOWN_SYMBOL_REPLACE as usize],
        "replace"
    ),
    "`replace` is well-known symbol 9"
);

/// `Symbol.search` as a layout key (a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[linkage = "weak_odr"]
#[unsafe(export_name = "perry_atom_well_known_search")]
static ATOM_SYMBOL_SEARCH: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(WELL_KNOWN_SYMBOL_SEARCH),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: WELL_KNOWN_SYMBOL_SEARCH,
};
const WELL_KNOWN_SYMBOL_SEARCH: u32 = 10;
const _: () = assert!(
    same_spelling(
        crate::codegen_abi::WELL_KNOWN_SYMBOLS[WELL_KNOWN_SYMBOL_SEARCH as usize],
        "search"
    ),
    "`search` is well-known symbol 10"
);

/// `Symbol.split` as a layout key (a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[linkage = "weak_odr"]
#[unsafe(export_name = "perry_atom_well_known_split")]
static ATOM_SYMBOL_SPLIT: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(WELL_KNOWN_SYMBOL_SPLIT),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: WELL_KNOWN_SYMBOL_SPLIT,
};
const WELL_KNOWN_SYMBOL_SPLIT: u32 = 11;
const _: () = assert!(
    same_spelling(
        crate::codegen_abi::WELL_KNOWN_SYMBOLS[WELL_KNOWN_SYMBOL_SPLIT as usize],
        "split"
    ),
    "`split` is well-known symbol 11"
);

/// The keys `%RegExp.prototype%` adds; a key another layout declares is reused.
mod regexp_prototype_atoms {
    use super::*;
    runtime_atom!(RX_ATOM_FLAGS, "flags", "666c616773");
    runtime_atom!(reuse RX_ATOM_SOURCE, "source", "736f75726365");
    runtime_atom!(reuse RX_ATOM_GLOBAL, "global", "676c6f62616c");
    runtime_atom!(RX_ATOM_IGNORE_CASE, "ignoreCase", "69676e6f726543617365");
    runtime_atom!(RX_ATOM_MULTILINE, "multiline", "6d756c74696c696e65");
    runtime_atom!(RX_ATOM_DOT_ALL, "dotAll", "646f74416c6c");
    runtime_atom!(RX_ATOM_STICKY, "sticky", "737469636b79");
    runtime_atom!(reuse RX_ATOM_UNICODE, "unicode", "756e69636f6465");
    runtime_atom!(
        RX_ATOM_UNICODE_SETS,
        "unicodeSets",
        "756e69636f646553657473"
    );
    runtime_atom!(RX_ATOM_HAS_INDICES, "hasIndices", "686173496e6469636573");
    runtime_atom!(RX_ATOM_EXEC, "exec", "65786563");
    runtime_atom!(RX_ATOM_TEST, "test", "74657374");
    runtime_atom!(RX_ATOM_COMPILE, "compile", "636f6d70696c65");
}
use regexp_prototype_atoms::*;

// `%RegExp.prototype%` (ECMA-262 §22.2.6), in the realm's own-key order: the
// flag accessors, the methods, then the symbol methods.
runtime_layout!(REGEXP_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0015, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    RX_ATOM_FLAGS => BUILTIN_GETTER,
    RX_ATOM_SOURCE => BUILTIN_GETTER,
    RX_ATOM_GLOBAL => BUILTIN_GETTER,
    RX_ATOM_IGNORE_CASE => BUILTIN_GETTER,
    RX_ATOM_MULTILINE => BUILTIN_GETTER,
    RX_ATOM_DOT_ALL => BUILTIN_GETTER,
    RX_ATOM_STICKY => BUILTIN_GETTER,
    RX_ATOM_UNICODE => BUILTIN_GETTER,
    RX_ATOM_UNICODE_SETS => BUILTIN_GETTER,
    RX_ATOM_HAS_INDICES => BUILTIN_GETTER,
    RX_ATOM_EXEC => BUILTIN_METHOD,
    RX_ATOM_TEST => BUILTIN_METHOD,
    RX_ATOM_COMPILE => BUILTIN_METHOD,
    BP_ATOM_TO_STRING => BUILTIN_METHOD,
    ATOM_SYMBOL_MATCH => BUILTIN_METHOD,
    ATOM_SYMBOL_MATCH_ALL => BUILTIN_METHOD,
    ATOM_SYMBOL_REPLACE => BUILTIN_METHOD,
    ATOM_SYMBOL_SEARCH => BUILTIN_METHOD,
    ATOM_SYMBOL_SPLIT => BUILTIN_METHOD,
], realm = ["RegExp.prototype"], chain_image = REGEXP_PROTOTYPE);

/// R-DECL-FILL: the key positions of [`REGEXP_PROTOTYPE`]. The ten flag
/// accessors take `FLAGS..FLAGS + 10` and the five symbol methods
/// `MATCH..MATCH + 5`, in the installers' order.
pub(crate) mod regexp_proto_pos {
    pub(crate) const CONSTRUCTOR: u32 = 0;
    pub(crate) const FLAGS: u32 = 1;
    pub(crate) const EXEC: u32 = 11;
    pub(crate) const TEST: u32 = 12;
    pub(crate) const COMPILE: u32 = 13;
    pub(crate) const TO_STRING: u32 = 14;
    pub(crate) const MATCH: u32 = 15;
}
const _: () = assert!(regexp_proto_pos::CONSTRUCTOR == DECL_FILL_CONSTRUCTOR);

/// A WebIDL operation: writable, enumerable, configurable.
const WEB_METHOD: u8 = 0;
/// A WebIDL read-only attribute: a getter-only accessor, enumerable,
/// configurable.
const WEB_GETTER: u8 =
    crate::object::key_attrs::ENTRY_ACCESSOR | crate::object::key_attrs::ENTRY_HAS_GET;
/// A builtin data property: writable, not enumerable, configurable.
const BUILTIN_DATA: u8 = crate::object::key_attrs::ENTRY_NON_ENUMERABLE;

/// The keys `%TextDecoder.prototype%`, `%EventTarget.prototype%` and
/// `%Error.prototype%` add.
mod web_prototype_atoms {
    use super::*;
    runtime_atom!(TD_ATOM_DECODE, "decode", "6465636f6465");
    runtime_atom!(reuse TD_ATOM_ENCODING, "encoding", "656e636f64696e67");
    runtime_atom!(TD_ATOM_FATAL, "fatal", "666174616c");
    runtime_atom!(TD_ATOM_IGNORE_BOM, "ignoreBOM", "69676e6f7265424f4d");
    runtime_atom!(
        ET_ATOM_ADD_EVENT_LISTENER,
        "addEventListener",
        "6164644576656e744c697374656e6572"
    );
    runtime_atom!(
        ET_ATOM_REMOVE_EVENT_LISTENER,
        "removeEventListener",
        "72656d6f76654576656e744c697374656e6572"
    );
    runtime_atom!(
        ET_ATOM_DISPATCH_EVENT,
        "dispatchEvent",
        "64697370617463684576656e74"
    );
    runtime_atom!(reuse ER_ATOM_MESSAGE, "message", "6d657373616765");
}
use web_prototype_atoms::*;

// `%TextDecoder.prototype%` (WHATWG Encoding §5.2), in the realm's own-key order.
runtime_layout!(TEXT_DECODER_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0016, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    TD_ATOM_DECODE => WEB_METHOD,
    TD_ATOM_ENCODING => WEB_GETTER,
    TD_ATOM_FATAL => WEB_GETTER,
    TD_ATOM_IGNORE_BOM => WEB_GETTER,
    ATOM_SYMBOL_TO_STRING_TAG => BUILTIN_READ_ONLY,
], realm = ["TextDecoder.prototype"], chain_image = TEXT_DECODER_PROTOTYPE);

// `%EventTarget.prototype%` (WHATWG DOM §2.7), in the realm's own-key order.
runtime_layout!(EVENT_TARGET_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0017, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    ET_ATOM_ADD_EVENT_LISTENER => WEB_METHOD,
    ET_ATOM_REMOVE_EVENT_LISTENER => WEB_METHOD,
    ET_ATOM_DISPATCH_EVENT => WEB_METHOD,
    ATOM_SYMBOL_TO_STRING_TAG => BUILTIN_READ_ONLY,
], realm = ["EventTarget.prototype"], chain_image = EVENT_TARGET_PROTOTYPE);

/// R-DECL-FILL: the key positions of [`TEXT_DECODER_PROTOTYPE`].
pub(crate) mod text_decoder_proto_pos {
    pub(crate) const DECODE: u32 = 1;
    pub(crate) const ENCODING: u32 = 2;
    pub(crate) const FATAL: u32 = 3;
    pub(crate) const IGNORE_BOM: u32 = 4;
    pub(crate) const TO_STRING_TAG: u32 = 5;
}

/// R-DECL-FILL: the key positions of [`EVENT_TARGET_PROTOTYPE`]: its three
/// operations take `ADD_EVENT_LISTENER..+3` in the installer's order.
pub(crate) mod event_target_proto_pos {
    pub(crate) const ADD_EVENT_LISTENER: u32 = 1;
    pub(crate) const TO_STRING_TAG: u32 = 4;
}

// `%Error.prototype%` (ECMA-262 §20.5.3), in the realm's own-key order.
runtime_layout!(ERROR_PROTOTYPE, untyped, kind = LAYOUT_KIND_UNMARKED, 0x5254_0018, 0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    BP_ATOM_CONSTRUCTOR => BUILTIN_METHOD,
    BP_ATOM_TO_STRING => BUILTIN_METHOD,
    BP_ATOM_NAME => BUILTIN_DATA,
    ER_ATOM_MESSAGE => BUILTIN_DATA,
], realm = ["Error.prototype"], chain_image = ERROR_PROTOTYPE);

/// R-DECL-FILL: the key positions of [`ERROR_PROTOTYPE`].
pub(crate) mod error_proto_pos {
    pub(crate) const TO_STRING: u32 = 1;
    pub(crate) const NAME: u32 = 2;
    pub(crate) const MESSAGE: u32 = 3;
}

#[cfg(test)]
mod family_fill_positions {
    use super::*;

    unsafe fn at(d: *const PerryLayoutDesc, pos: u32) -> *const StaticAtom {
        (*(*d).keys.add(pos as usize)).atom
    }

    fn check(name: &str, d: *const PerryLayoutDesc, rows: &[(u32, &StaticAtom)]) {
        unsafe {
            assert_eq!((*d).key_count as usize, rows.len(), "{name}: key count");
            for &(pos, atom) in rows {
                assert!(std::ptr::eq(at(d, pos), atom), "{name} position {pos}");
            }
        }
    }

    /// Every named fill position is the layout key of that member.
    #[test]
    fn family_fill_positions_name_their_layout_keys() {
        crate::object::layout_desc::register_static_layouts();
        use regexp_proto_pos as rp;
        check(
            "RegExp.prototype",
            REGEXP_PROTOTYPE::desc(),
            &[
                (rp::CONSTRUCTOR, &BP_ATOM_CONSTRUCTOR),
                (rp::FLAGS, &RX_ATOM_FLAGS),
                (rp::FLAGS + 1, &RX_ATOM_SOURCE),
                (rp::FLAGS + 2, &RX_ATOM_GLOBAL),
                (rp::FLAGS + 3, &RX_ATOM_IGNORE_CASE),
                (rp::FLAGS + 4, &RX_ATOM_MULTILINE),
                (rp::FLAGS + 5, &RX_ATOM_DOT_ALL),
                (rp::FLAGS + 6, &RX_ATOM_STICKY),
                (rp::FLAGS + 7, &RX_ATOM_UNICODE),
                (rp::FLAGS + 8, &RX_ATOM_UNICODE_SETS),
                (rp::FLAGS + 9, &RX_ATOM_HAS_INDICES),
                (rp::EXEC, &RX_ATOM_EXEC),
                (rp::TEST, &RX_ATOM_TEST),
                (rp::COMPILE, &RX_ATOM_COMPILE),
                (rp::TO_STRING, &BP_ATOM_TO_STRING),
                (rp::MATCH, &ATOM_SYMBOL_MATCH),
                (rp::MATCH + 1, &ATOM_SYMBOL_MATCH_ALL),
                (rp::MATCH + 2, &ATOM_SYMBOL_REPLACE),
                (rp::MATCH + 3, &ATOM_SYMBOL_SEARCH),
                (rp::MATCH + 4, &ATOM_SYMBOL_SPLIT),
            ],
        );
        use text_decoder_proto_pos as tp;
        check(
            "TextDecoder.prototype",
            TEXT_DECODER_PROTOTYPE::desc(),
            &[
                (DECL_FILL_CONSTRUCTOR, &BP_ATOM_CONSTRUCTOR),
                (tp::DECODE, &TD_ATOM_DECODE),
                (tp::ENCODING, &TD_ATOM_ENCODING),
                (tp::FATAL, &TD_ATOM_FATAL),
                (tp::IGNORE_BOM, &TD_ATOM_IGNORE_BOM),
                (tp::TO_STRING_TAG, &ATOM_SYMBOL_TO_STRING_TAG),
            ],
        );
        use event_target_proto_pos as ep;
        check(
            "EventTarget.prototype",
            EVENT_TARGET_PROTOTYPE::desc(),
            &[
                (DECL_FILL_CONSTRUCTOR, &BP_ATOM_CONSTRUCTOR),
                (ep::ADD_EVENT_LISTENER, &ET_ATOM_ADD_EVENT_LISTENER),
                (ep::ADD_EVENT_LISTENER + 1, &ET_ATOM_REMOVE_EVENT_LISTENER),
                (ep::ADD_EVENT_LISTENER + 2, &ET_ATOM_DISPATCH_EVENT),
                (ep::TO_STRING_TAG, &ATOM_SYMBOL_TO_STRING_TAG),
            ],
        );
        use error_proto_pos as xp;
        check(
            "Error.prototype",
            ERROR_PROTOTYPE::desc(),
            &[
                (DECL_FILL_CONSTRUCTOR, &BP_ATOM_CONSTRUCTOR),
                (xp::TO_STRING, &BP_ATOM_TO_STRING),
                (xp::NAME, &BP_ATOM_NAME),
                (xp::MESSAGE, &ER_ATOM_MESSAGE),
            ],
        );
    }
}
