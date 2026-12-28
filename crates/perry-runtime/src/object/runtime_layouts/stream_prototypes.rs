//! Fixed string-only stream prototype declarations.
use super::*;

macro_rules! atom {
    ($string:ident, $atom:ident, $name:literal, $bytes:literal, $image_export:literal, $atom_export:literal) => {
        #[cfg_attr(not(target_family = "wasm"), used(linker))]
        #[cfg_attr(
            target_vendor = "apple",
            unsafe(link_section = "__TEXT,__perry_strings")
        )]
        #[cfg_attr(target_os = "windows", unsafe(link_section = ".perrystr$m"))]
        #[cfg_attr(
            not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
            unsafe(link_section = "perry_strings")
        )]
        #[unsafe(export_name = $image_export)]
        static $string: ImageString<{ $bytes.len() }> = image(*$bytes);
        #[cfg_attr(not(target_family = "wasm"), used(linker))]
        #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
        #[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
        #[cfg_attr(
            not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
            unsafe(link_section = "perry_atoms")
        )]
        #[unsafe(export_name = $atom_export)]
        static $atom: StaticAtom = StaticAtom {
            hash: atom_hash($name),
            string: std::ptr::addr_of!($string.string),
            kind: crate::codegen_abi::ATOM_KIND_STRING,
            _pad: [0; 3],
            index: 0,
        };
    };
}
atom!(
    S0,
    A0,
    b"objectMode",
    b"objectMode\0",
    "perry_image_literal_0_6f626a6563744d6f6465",
    "perry_atom_6f626a6563744d6f6465"
);
atom!(
    S1,
    A1,
    b"pipesCount",
    b"pipesCount\0",
    "perry_image_literal_0_7069706573436f756e74",
    "perry_atom_7069706573436f756e74"
);
atom!(
    S2,
    A2,
    b"flowing",
    b"flowing\0",
    "perry_image_literal_0_666c6f77696e67",
    "perry_atom_666c6f77696e67"
);
atom!(
    S3,
    A3,
    b"ended",
    b"ended\0",
    "perry_image_literal_0_656e646564",
    "perry_atom_656e646564"
);
atom!(
    S4,
    A4,
    b"endEmitted",
    b"endEmitted\0",
    "perry_image_literal_0_656e64456d6974746564",
    "perry_atom_656e64456d6974746564"
);
atom!(
    S5,
    A5,
    b"readableListening",
    b"readableListening\0",
    "perry_image_literal_0_7265616461626c654c697374656e696e67",
    "perry_atom_7265616461626c654c697374656e696e67"
);
atom!(
    S6,
    A6,
    b"resumeScheduled",
    b"resumeScheduled\0",
    "perry_image_literal_0_726573756d655363686564756c6564",
    "perry_atom_726573756d655363686564756c6564"
);
atom!(
    S7,
    A7,
    b"errorEmitted",
    b"errorEmitted\0",
    "perry_image_literal_0_6572726f72456d6974746564",
    "perry_atom_6572726f72456d6974746564"
);
atom!(
    S8,
    A8,
    b"emitClose",
    b"emitClose\0",
    "perry_image_literal_0_656d6974436c6f7365",
    "perry_atom_656d6974436c6f7365"
);
atom!(
    S9,
    A9,
    b"autoDestroy",
    b"autoDestroy\0",
    "perry_image_literal_0_6175746f44657374726f79",
    "perry_atom_6175746f44657374726f79"
);
atom!(
    S10,
    A10,
    b"destroyed",
    b"destroyed\0",
    "perry_image_literal_0_64657374726f796564",
    "perry_atom_64657374726f796564"
);
atom!(
    S11,
    A11,
    b"closed",
    b"closed\0",
    "perry_image_literal_0_636c6f736564",
    "perry_atom_636c6f736564"
);
atom!(
    S12,
    A12,
    b"closeEmitted",
    b"closeEmitted\0",
    "perry_image_literal_0_636c6f7365456d6974746564",
    "perry_atom_636c6f7365456d6974746564"
);
atom!(
    S13,
    A13,
    b"dataEmitted",
    b"dataEmitted\0",
    "perry_image_literal_0_64617461456d6974746564",
    "perry_atom_64617461456d6974746564"
);
atom!(
    S14,
    A14,
    b"errored",
    b"errored\0",
    "perry_image_literal_0_6572726f726564",
    "perry_atom_6572726f726564"
);
atom!(
    S15,
    A15,
    b"encoding",
    b"encoding\0",
    "perry_image_literal_0_656e636f64696e67",
    "perry_atom_656e636f64696e67"
);
// node 26's `ReadableState.prototype.readingMore`: an accessor over the
// state's kReadingMore bit, like the other flags.
atom!(
    S60,
    A60,
    b"readingMore",
    b"readingMore\0",
    "perry_image_literal_0_72656164696e674d6f7265",
    "perry_atom_72656164696e674d6f7265"
);
atom!(
    S16,
    A16,
    b"finalCalled",
    b"finalCalled\0",
    "perry_image_literal_0_66696e616c43616c6c6564",
    "perry_atom_66696e616c43616c6c6564"
);
atom!(
    S17,
    A17,
    b"needDrain",
    b"needDrain\0",
    "perry_image_literal_0_6e656564447261696e",
    "perry_atom_6e656564447261696e"
);
atom!(
    S18,
    A18,
    b"ending",
    b"ending\0",
    "perry_image_literal_0_656e64696e67",
    "perry_atom_656e64696e67"
);
atom!(
    S19,
    A19,
    b"finished",
    b"finished\0",
    "perry_image_literal_0_66696e6973686564",
    "perry_atom_66696e6973686564"
);
atom!(
    S20,
    A20,
    b"decodeStrings",
    b"decodeStrings\0",
    "perry_image_literal_0_6465636f6465537472696e6773",
    "perry_atom_6465636f6465537472696e6773"
);
atom!(
    S21,
    A21,
    b"defaultEncoding",
    b"defaultEncoding\0",
    "perry_image_literal_0_64656661756c74456e636f64696e67",
    "perry_atom_64656661756c74456e636f64696e67"
);
atom!(
    S22,
    A22,
    b"writable",
    b"writable\0",
    "perry_image_literal_0_7772697461626c65",
    "perry_atom_7772697461626c65"
);
atom!(
    S23,
    A23,
    b"constructor",
    b"constructor\0",
    "perry_image_literal_0_636f6e7374727563746f72",
    "perry_atom_636f6e7374727563746f72"
);
atom!(
    S46,
    A46,
    b"emit",
    b"emit\0",
    "perry_image_literal_0_656d6974",
    "perry_atom_656d6974"
);
atom!(
    S56,
    A56,
    b"emitDestroy",
    b"emitDestroy\0",
    "perry_image_literal_0_656d697444657374726f79",
    "perry_atom_656d697444657374726f79"
);
atom!(
    S57,
    A57,
    b"asyncId",
    b"asyncId\0",
    "perry_image_literal_0_6173796e634964",
    "perry_atom_6173796e634964"
);
atom!(
    S58,
    A58,
    b"triggerAsyncId",
    b"triggerAsyncId\0",
    "perry_image_literal_0_747269676765724173796e634964",
    "perry_atom_747269676765724173796e634964"
);
atom!(
    S59,
    A59,
    b"asyncResource",
    b"asyncResource\0",
    "perry_image_literal_0_6173796e635265736f75726365",
    "perry_atom_6173796e635265736f75726365"
);

runtime_layout!(READABLE_STATE_PROTO, kind = 0, 0x53500001, 0, crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    A0: (accessor(get = "%ReadableStatePrototype%.objectMode.<get>", set = "%ReadableStatePrototype%.objectMode.<set>")) => 6,
    A1: (accessor(get = "%ReadableStatePrototype%.pipesCount.<get>")) => 6,
    A2: (accessor(get = "%ReadableStatePrototype%.flowing.<get>", set = "%ReadableStatePrototype%.flowing.<set>")) => 6,
    A3: (accessor(get = "%ReadableStatePrototype%.ended.<get>", set = "%ReadableStatePrototype%.ended.<set>")) => 6,
    A4: (accessor(get = "%ReadableStatePrototype%.endEmitted.<get>", set = "%ReadableStatePrototype%.endEmitted.<set>")) => 6,
    A5: (accessor(get = "%ReadableStatePrototype%.readableListening.<get>", set = "%ReadableStatePrototype%.readableListening.<set>")) => 6,
    A6: (accessor(get = "%ReadableStatePrototype%.resumeScheduled.<get>", set = "%ReadableStatePrototype%.resumeScheduled.<set>")) => 6,
    A7: (accessor(get = "%ReadableStatePrototype%.errorEmitted.<get>", set = "%ReadableStatePrototype%.errorEmitted.<set>")) => 6,
    A8: (accessor(get = "%ReadableStatePrototype%.emitClose.<get>", set = "%ReadableStatePrototype%.emitClose.<set>")) => 6,
    A9: (accessor(get = "%ReadableStatePrototype%.autoDestroy.<get>", set = "%ReadableStatePrototype%.autoDestroy.<set>")) => 6,
    A10: (accessor(get = "%ReadableStatePrototype%.destroyed.<get>", set = "%ReadableStatePrototype%.destroyed.<set>")) => 6,
    A11: (accessor(get = "%ReadableStatePrototype%.closed.<get>", set = "%ReadableStatePrototype%.closed.<set>")) => 6,
    A12: (accessor(get = "%ReadableStatePrototype%.closeEmitted.<get>", set = "%ReadableStatePrototype%.closeEmitted.<set>")) => 6,
    A13: (accessor(get = "%ReadableStatePrototype%.dataEmitted.<get>", set = "%ReadableStatePrototype%.dataEmitted.<set>")) => 6,
    A14: (accessor(get = "%ReadableStatePrototype%.errored.<get>", set = "%ReadableStatePrototype%.errored.<set>")) => 6,
    A15: (accessor(get = "%ReadableStatePrototype%.encoding.<get>", set = "%ReadableStatePrototype%.encoding.<set>")) => 6,
    A60: (accessor(get = "%ReadableStatePrototype%.readingMore.<get>", set = "%ReadableStatePrototype%.readingMore.<set>")) => 6,
], realm = ["node:stream.Readable", "node:stream.Duplex", "node:stream.Transform", "node:stream.PassThrough"]);
runtime_layout!(WRITABLE_STATE_PROTO, 0x53500002, 0, crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
    A0: (accessor(get = "%WritableStatePrototype%.objectMode.<get>", set = "%WritableStatePrototype%.objectMode.<set>")) => 6,
    A16: (accessor(get = "%WritableStatePrototype%.finalCalled.<get>", set = "%WritableStatePrototype%.finalCalled.<set>")) => 6,
    A17: (accessor(get = "%WritableStatePrototype%.needDrain.<get>", set = "%WritableStatePrototype%.needDrain.<set>")) => 6,
    A18: (accessor(get = "%WritableStatePrototype%.ending.<get>", set = "%WritableStatePrototype%.ending.<set>")) => 6,
    A3: (accessor(get = "%WritableStatePrototype%.ended.<get>", set = "%WritableStatePrototype%.ended.<set>")) => 6,
    A19: (accessor(get = "%WritableStatePrototype%.finished.<get>", set = "%WritableStatePrototype%.finished.<set>")) => 6,
    A10: (accessor(get = "%WritableStatePrototype%.destroyed.<get>", set = "%WritableStatePrototype%.destroyed.<set>")) => 6,
    A20: (accessor(get = "%WritableStatePrototype%.decodeStrings.<get>", set = "%WritableStatePrototype%.decodeStrings.<set>")) => 6,
    A7: (accessor(get = "%WritableStatePrototype%.errorEmitted.<get>", set = "%WritableStatePrototype%.errorEmitted.<set>")) => 6,
    A8: (accessor(get = "%WritableStatePrototype%.emitClose.<get>", set = "%WritableStatePrototype%.emitClose.<set>")) => 6,
    A9: (accessor(get = "%WritableStatePrototype%.autoDestroy.<get>", set = "%WritableStatePrototype%.autoDestroy.<set>")) => 6,
    A11: (accessor(get = "%WritableStatePrototype%.closed.<get>", set = "%WritableStatePrototype%.closed.<set>")) => 6,
    A12: (accessor(get = "%WritableStatePrototype%.closeEmitted.<get>", set = "%WritableStatePrototype%.closeEmitted.<set>")) => 6,
    A14: (accessor(get = "%WritableStatePrototype%.errored.<get>", set = "%WritableStatePrototype%.errored.<set>")) => 6,
    A21: (accessor(get = "%WritableStatePrototype%.defaultEncoding.<get>", set = "%WritableStatePrototype%.defaultEncoding.<set>")) => 6,
    A22: (accessor(get = "%WritableStatePrototype%.writable.<get>", set = "%WritableStatePrototype%.writable.<set>")) => 6,
], realm = ["node:stream.Writable", "node:stream.Duplex", "node:stream.Transform", "node:stream.PassThrough"]);
runtime_layout!(EE_ASYNC_RESOURCE_PROTO, untyped, 0x53500008, 0, crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [A23 => 2, A46 => 2, A56 => 2, A57 => 26, A58 => 26, A59 => 26], realm = ["node:events.EventEmitterAsyncResource.prototype"]);

#[cfg(test)]
mod source_equivalence_tests {
    use super::*;
    #[test]
    fn accessor_halves_determine_writer_signature_and_layout_flags() {
        use crate::closure::ClosureHeader;
        use crate::object::ObjectHeader;
        runtime_layout!(@keys typed,
            Getter: (accessor(get = "G")) @ 0,
            Setter: (accessor(set = "S")) @ 1,
            Both: (accessor(set = "S", get = "G")) @ 2,
        );
        let _: unsafe fn(*mut ObjectHeader, *mut ClosureHeader) = Getter::install_pair;
        let _: unsafe fn(*mut ObjectHeader, *mut ClosureHeader) = Setter::install_pair;
        let _: unsafe fn(*mut ObjectHeader, *mut ClosureHeader, *mut ClosureHeader) =
            Both::install_pair;
        assert_eq!(runtime_layout!(@entry_attrs [(accessor(get = "G"))] 2), 26);
        assert_eq!(runtime_layout!(@entry_attrs [(accessor(set = "S"))] 4), 44);
        assert_eq!(
            runtime_layout!(@entry_attrs [(accessor(set = "S", get = "G"))] 2),
            58
        );
    }

    #[test]
    fn legacy_stream_prototype_descriptor_facts_survive_single_source_migration() {
        use crate::object::key_attrs::{
            ENTRY_ACCESSOR, ENTRY_HAS_GET, ENTRY_HAS_SET, ENTRY_NON_CONFIGURABLE,
            ENTRY_NON_ENUMERABLE,
        };
        let getter = ENTRY_ACCESSOR | ENTRY_HAS_GET | ENTRY_NON_CONFIGURABLE | ENTRY_NON_ENUMERABLE;
        let pair = getter | ENTRY_HAS_SET;
        unsafe {
            super::super::source_equivalence_tests::check(
                READABLE_STATE_PROTO::desc(),
                "READABLE_STATE_PROTO",
                0x53500001,
                crate::codegen_abi::native_layout_word("READABLE_STATE_PROTO", 0),
                crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
                &[
                    (A0.hash, 0, pair),
                    (A1.hash, 1, getter),
                    (A2.hash, 2, pair),
                    (A3.hash, 3, pair),
                    (A4.hash, 4, pair),
                    (A5.hash, 5, pair),
                    (A6.hash, 6, pair),
                    (A7.hash, 7, pair),
                    (A8.hash, 8, pair),
                    (A9.hash, 9, pair),
                    (A10.hash, 10, pair),
                    (A11.hash, 11, pair),
                    (A12.hash, 12, pair),
                    (A13.hash, 13, pair),
                    (A14.hash, 14, pair),
                    (A15.hash, 15, pair),
                    (A60.hash, 16, pair),
                ],
                &[
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    11,
                    12,
                    u32::MAX,
                    9,
                    14,
                    4,
                    2,
                    10,
                    u32::MAX,
                    16,
                    u32::MAX,
                    u32::MAX,
                    6,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    8,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    3,
                    u32::MAX,
                    1,
                    u32::MAX,
                    7,
                    u32::MAX,
                    0,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    13,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    15,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    5,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                ],
            );
            super::super::source_equivalence_tests::check(
                WRITABLE_STATE_PROTO::desc(),
                "WRITABLE_STATE_PROTO",
                0x53500002,
                crate::codegen_abi::native_layout_word("WRITABLE_STATE_PROTO", 0),
                crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
                &[
                    (A0.hash, 0, pair),
                    (A16.hash, 1, pair),
                    (A17.hash, 2, pair),
                    (A18.hash, 3, pair),
                    (A3.hash, 4, pair),
                    (A19.hash, 5, pair),
                    (A10.hash, 6, pair),
                    (A20.hash, 7, pair),
                    (A7.hash, 8, pair),
                    (A8.hash, 9, pair),
                    (A9.hash, 10, pair),
                    (A11.hash, 11, pair),
                    (A12.hash, 12, pair),
                    (A14.hash, 13, pair),
                    (A21.hash, 14, pair),
                    (A22.hash, 15, pair),
                ],
                &[
                    u32::MAX,
                    0,
                    u32::MAX,
                    5,
                    u32::MAX,
                    11,
                    1,
                    12,
                    10,
                    13,
                    u32::MAX,
                    7,
                    6,
                    u32::MAX,
                    u32::MAX,
                    14,
                    u32::MAX,
                    2,
                    15,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    3,
                    9,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    4,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    8,
                ],
            );
            super::super::source_equivalence_tests::check(
                EE_ASYNC_RESOURCE_PROTO::desc(),
                "EE_ASYNC_RESOURCE_PROTO",
                0x53500008,
                crate::codegen_abi::native_layout_word("EE_ASYNC_RESOURCE_PROTO", 0),
                crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
                &[
                    (A23.hash, 0, 2),
                    (A46.hash, 1, 2),
                    (A56.hash, 2, 2),
                    (A57.hash, 3, 26),
                    (A58.hash, 4, 26),
                    (A59.hash, 5, 26),
                ],
                &[
                    4,
                    u32::MAX,
                    3,
                    u32::MAX,
                    2,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    1,
                    5,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    0,
                ],
            );
        }
    }
}
