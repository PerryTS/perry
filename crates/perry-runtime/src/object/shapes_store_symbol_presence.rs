//! Symbol presence derived from the authoritative immutable shape-key prefix.
use super::{ShapeObjectKind, ShapeRecord, RECORD_KEYS_NO_SYMBOLS};

impl ShapeRecord {
    /// An exact absence proof for a shape-owned immutable prefix. A symbol
    /// append forks the prefix; deleting/rebuilding publishes its new facts.
    #[inline]
    pub(crate) fn proves_no_symbols(&self) -> bool {
        self.family_and_enum & RECORD_KEYS_NO_SYMBOLS != 0
    }

    #[cfg(test)]
    pub(super) fn refresh_symbol_presence(&mut self) {
        let facts = unsafe { ListFacts::of(self) };
        self.refresh_symbol_presence_with(&facts);
    }

    fn refresh_symbol_presence_with(&mut self, facts: &ListFacts) {
        let absent = self.kind_is(ShapeObjectKind::Ordinary)
            && self.proto_id != super::super::PROTO_ID_PER_OBJECT
            && ((self.logical_key_count == 0 && self.keys == 0)
                || (facts.immutable && facts.dense && facts.no_pointer));
        self.family_and_enum = (self.family_and_enum & !RECORD_KEYS_NO_SYMBOLS)
            | if absent { RECORD_KEYS_NO_SYMBOLS } else { 0 };
    }

    /// Derive every key-list fact of the record (symbol absence, element
    /// kind, function-method absence, the enumeration bits and the ENUM facts
    /// byte) from `facts`, the facts of its key list ([`ListFacts::of`], or
    /// an image's for a list it proved plain).
    pub(in crate::object::shapes) fn refresh_key_list_facts(&mut self, facts: &ListFacts) {
        self.refresh_symbol_presence_with(facts);
        self.refresh_element_kind_with(facts);
        self.refresh_function_method_absence_with(facts);
        self.refresh_enum_facts_with(facts);
    }
}

/// What the record refreshes read from a key list, gathered in one pass
/// ([`Self::of`]). A function of the list, its length and the record's
/// attribute summary only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ListFacts {
    /// The keys are an immutable prefix (`keys_prefix_is_immutable`).
    immutable: bool,
    /// ... with at least `logical_key_count` dense slots.
    dense: bool,
    /// No key is a pointer value (a symbol).
    no_pointer: bool,
    /// Every string key is readable and none is a
    /// [`perry_abi::FUNCTION_METHOD_KEYS`] name.
    no_function_method: bool,
    /// A key with attributes is `length` or an array index.
    element_descriptors: bool,
    /// The keys' enumeration bits (`key_attrs::key_enum_bits`).
    enum_bits: u32,
}

impl ListFacts {
    /// The facts, spelled as their `Debug` form, onto a diagnostic line that
    /// formats nothing through `core::fmt`.
    pub(crate) fn report(&self, line: &mut crate::raw_stderr::Line) {
        let flag = |b: bool| if b { "true" } else { "false" };
        line.str("ListFacts { immutable: ")
            .str(flag(self.immutable))
            .str(", dense: ")
            .str(flag(self.dense))
            .str(", no_pointer: ")
            .str(flag(self.no_pointer))
            .str(", no_function_method: ")
            .str(flag(self.no_function_method))
            .str(", element_descriptors: ")
            .str(flag(self.element_descriptors))
            .str(", enum_bits: ")
            .dec(u64::from(self.enum_bits))
            .str(" }");
    }

    /// Nothing proven: no keys array, or a mutable list.
    const UNPROVEN: ListFacts = ListFacts {
        immutable: false,
        dense: false,
        no_pointer: false,
        no_function_method: false,
        element_descriptors: false,
        enum_bits: 0,
    };

    /// The facts of a non-empty image list whose keys are all strings
    /// without attributes and plain spellings (`perry_abi::SEED_KEYS_PLAIN`,
    /// `perry_abi::key_spelling_is_plain`), for a record with summary 0.
    pub(crate) const PLAIN: ListFacts = ListFacts {
        immutable: true,
        dense: true,
        no_pointer: true,
        no_function_method: true,
        element_descriptors: false,
        enum_bits: crate::object::key_attrs::ENUM_ANY,
    };

    /// R-STATIC-BAND S4.4 (R-RECORD-IMAGE): the facts of an image list of
    /// string keys (immutable, dense, no symbol) that the driver read key by
    /// key with this type's rules: a band descriptor row's, or an index-key
    /// seed row's.
    pub(crate) const fn of_image_list(
        no_function_method: bool,
        element_descriptors: bool,
        enum_bits: u32,
    ) -> ListFacts {
        ListFacts {
            immutable: true,
            dense: true,
            no_pointer: true,
            no_function_method,
            element_descriptors,
            enum_bits,
        }
    }

    /// The facts of `record`'s key list, read key by key.
    ///
    /// # Safety
    /// `record.keys` is 0 or a live keys array of the record.
    pub(crate) unsafe fn of(record: &ShapeRecord) -> ListFacts {
        use crate::object::key_attrs as ka;
        let keys = record.keys as usize as *const crate::ArrayHeader;
        if record.keys == 0 || !super::super::keys_prefix_is_immutable(keys) {
            return Self::UNPROVEN;
        }
        let n = record.logical_key_count;
        let summary = record.summary();
        let (slots, available) = crate::object::keys_array_dense_slots(keys);
        if available < n as usize {
            return ListFacts {
                immutable: true,
                element_descriptors: summary != 0
                    && crate::array::named_props::keys_hold_element_descriptors(keys, n),
                ..Self::UNPROVEN
            };
        }
        let enum_attrs = summary & (ka::SUMMARY_NON_ENUMERABLE | ka::SUMMARY_PRIVATE) != 0;
        let mut facts = ListFacts {
            immutable: true,
            dense: true,
            no_pointer: true,
            no_function_method: true,
            element_descriptors: false,
            enum_bits: 0,
        };
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        for i in 0..n {
            let bits = (*slots.add(i as usize)).to_bits();
            let v = crate::JSValue::from_bits(bits);
            let entry = if summary != 0 {
                ka::keys_entry(keys, i)
            } else {
                0
            };
            facts.no_pointer &= !v.is_pointer();
            facts.enum_bits |= ka::key_enum_bits(bits, if enum_attrs { entry } else { 0 });
            let string = v.is_any_string();
            if !string && entry == 0 {
                continue;
            }
            let bytes = crate::string::js_string_key_bytes(v, &mut scratch);
            if string {
                facts.no_function_method &=
                    bytes.is_some_and(|b| !perry_abi::FUNCTION_METHOD_KEYS.contains(&b));
            }
            if entry != 0
                && bytes.is_some_and(|b| {
                    b == b"length" || crate::object::canonical_array_index_bytes(b).is_some()
                })
            {
                facts.element_descriptors = true;
            }
        }
        facts
    }
}

impl ShapeRecord {
    /// See [`RECORD_KEYS_NO_FUNCTION_METHODS`].
    #[inline(always)]
    pub(crate) fn proves_no_function_method_keys(&self) -> bool {
        self.keys_node_and_element_kind & RECORD_KEYS_NO_FUNCTION_METHODS != 0
    }

    fn refresh_function_method_absence_with(&mut self, facts: &ListFacts) {
        let absent = (self.logical_key_count == 0 && self.keys == 0)
            || (self.keys != 0 && facts.immutable && facts.dense && facts.no_function_method);
        self.keys_node_and_element_kind = (self.keys_node_and_element_kind
            & !RECORD_KEYS_NO_FUNCTION_METHODS)
            | if absent {
                RECORD_KEYS_NO_FUNCTION_METHODS
            } else {
                0
            };
    }

    fn refresh_element_kind_with(&mut self, facts: &ListFacts) {
        let kind: u8 = if self.summary() == 0 {
            0
        } else if self.keys == 0 || !facts.immutable {
            2
        } else if facts.element_descriptors {
            1
        } else {
            0
        };
        // The kind owns the word's low byte, so this is one byte store and
        // the node above it is untouched.
        self.keys_node_and_element_kind =
            (self.keys_node_and_element_kind & !RECORD_ELEMENT_KIND_MASK) | u32::from(kind);
    }

    /// Element properties of this key prefix (see the packed field).
    #[inline]
    pub(crate) fn element_kind(&self) -> u32 {
        self.keys_node_and_element_kind & RECORD_ELEMENT_KIND_MASK
    }

    /// The canonical trie node of this record's key list, or
    /// `canonical_keys::NO_NODE`.
    #[inline]
    pub(crate) fn keys_node(&self) -> u32 {
        if self.keys == 0 {
            // No keys array is the empty list, whose node is the trie root:
            // the keyless family lives there (CKI S2).
            return crate::object::canonical_keys::ROOT_NODE;
        }
        (self.keys_node_and_element_kind >> RECORD_KEYS_NODE_SHIFT).wrapping_sub(1)
    }

    /// Carry `node` as this record's key-list node. A node past the packed
    /// field's capacity is unreachable: the trie aborts before minting one.
    #[inline]
    pub(crate) fn set_keys_node(&mut self, node: u32) {
        let stored = if node < crate::object::canonical_keys::NODE_ID_LIMIT {
            (node + 1) << RECORD_KEYS_NODE_SHIFT
        } else {
            0
        };
        self.keys_node_and_element_kind =
            (self.keys_node_and_element_kind & RECORD_KEY_FACTS_MASK) | stored;
    }

    /// This record carrying `node` as its key-list node.
    #[inline]
    pub(crate) fn with_keys_node(mut self, node: u32) -> ShapeRecord {
        self.set_keys_node(node);
        self
    }
}

/// Bit 7 of the packed field's low byte: an exact absence proof that this
/// record's immutable key prefix names none of `%Function.prototype%`'s
/// `call`, `apply` and `bind`. Derived once at slab publication from the
/// key list, as `RECORD_KEYS_NO_SYMBOLS`; a key append, delete or rebuild
/// publishes a new record with its own fact. Clear = not proven (an owned
/// mutable list, a key whose bytes are not read here).
const RECORD_KEYS_NO_FUNCTION_METHODS: u32 = 0x80;
const RECORD_ELEMENT_KIND_MASK: u32 = 0x03;
/// The key-prefix facts byte: the element kind (bits 0-1) and the E2
/// enumeration bits (bits 2-4).
const RECORD_KEY_FACTS_MASK: u32 = 0xFF;
const RECORD_ENUM_SHIFT: u32 = 2;
const RECORD_ENUM_MASK: u32 = 0x7 << RECORD_ENUM_SHIFT;
/// Bits 5-6: the runtime base of this record (`shapes_runtime_base`), a
/// code: 0 none, 1 `INCOMING_MESSAGE`, 2 `SERVER_RESPONSE`, 3 a native
/// payload birth (`[[NativePayload]]` first, in slot 0). Derived when the
/// record is published, like the bits beside it, so a reader loads it.
const RECORD_RUNTIME_BASE_SHIFT: u32 = 5;
const RECORD_RUNTIME_BASE_MASK: u32 = 0x3 << RECORD_RUNTIME_BASE_SHIFT;
const _: () = assert!(
    RECORD_RUNTIME_BASE_MASK
        & (RECORD_ELEMENT_KIND_MASK | RECORD_ENUM_MASK | RECORD_KEYS_NO_FUNCTION_METHODS)
        == 0
);
const _: () = assert!(RECORD_RUNTIME_BASE_MASK & !RECORD_KEY_FACTS_MASK == 0);

impl ShapeRecord {
    /// The runtime base code (see [`RECORD_RUNTIME_BASE_SHIFT`]).
    #[inline(always)]
    pub(in crate::object) fn runtime_base_code(&self) -> u32 {
        (self.keys_node_and_element_kind & RECORD_RUNTIME_BASE_MASK) >> RECORD_RUNTIME_BASE_SHIFT
    }

    /// Restate the runtime base code from the record's facts; `word` is the
    /// record's own layout word.
    pub(in crate::object) fn refresh_runtime_base(&mut self, word: crate::codegen_abi::LayoutWord) {
        let code = super::super::shapes_runtime_base::runtime_base_code_of(self, word.0);
        debug_assert!(code <= 3);
        self.keys_node_and_element_kind = (self.keys_node_and_element_kind
            & !RECORD_RUNTIME_BASE_MASK)
            | (code << RECORD_RUNTIME_BASE_SHIFT);
    }
}

impl ShapeRecord {
    /// E2: the enumeration bits (`key_attrs::ENUM_*`) of this record's key
    /// prefix, derived once when the record is published, like its symbol
    /// presence. A list that is not an immutable prefix proves nothing.
    fn refresh_enum_facts_with(&mut self, facts: &ListFacts) {
        use crate::object::key_attrs as ka;
        let bits = if self.logical_key_count == 0 {
            0
        } else if self.keys == 0 || !facts.immutable || !facts.dense {
            ka::ENUM_BITS
        } else {
            facts.enum_bits
        };
        self.keys_node_and_element_kind = (self.keys_node_and_element_kind & !RECORD_ENUM_MASK)
            | ((bits >> 8) << RECORD_ENUM_SHIFT);
        let facts = self.enum_facts_by_facts();
        self.set_enum_facts(facts);
    }

    /// The ENUM facts byte (`shapes_store::EF_*`) from the facts written
    /// before it: kind, summary, symbol presence and the E2 bits (exact only
    /// for an immutable prefix; any other list carries every E2 bit, so it
    /// gets no [`super::EF_KEYS`]). [`super::EF_SLOTS`] reads the prefix's
    /// attribute words once (records without them answer from a header bit).
    fn enum_facts_by_facts(&self) -> u8 {
        use crate::object::key_attrs as ka;
        let n = self.logical_key_count;
        let summary = self.summary();
        if !matches!(
            self.object_kind(),
            crate::object::shapes::ShapeObjectKind::Ordinary
                | crate::object::shapes::ShapeObjectKind::OrdinaryUnmarked
        ) || self.keys == 0
            || n == 0
            || n >= 1 << 28
            || summary & ka::SUMMARY_PRIVATE != 0
            || self.enum_bits() & (ka::ENUM_INDEX_KEY | ka::ENUM_INTERNAL_KEY) != 0
            || !self.proves_no_symbols()
        {
            return 0;
        }
        let mut facts = super::EF_KEYS;
        if summary & ka::SUMMARY_NON_ENUMERABLE == 0 {
            facts |= super::EF_ALL_ENUM;
        }
        if !crate::object::key_view::summary_may_have_holes(summary) {
            facts |= super::EF_NO_HOLES;
        }
        if n <= self.live_inline_slot_count && !unsafe { self.keys_have_slots() } {
            facts |= super::EF_SLOTS;
            if self.trailing_by_facts() {
                facts |= super::EF_TRAIL;
            }
        }
        facts
    }

    /// [`super::EF_TRAIL`]'s list half, for a record already proved
    /// [`super::EF_KEYS`] and [`super::EF_SLOTS`]: optional keys, none an
    /// accessor, no tombstone, and no required key after an optional one.
    fn trailing_by_facts(&self) -> bool {
        use crate::object::key_attrs as ka;
        let summary = self.summary();
        if summary & ka::SUMMARY_HOLES == 0
            || summary & ka::SUMMARY_ACCESSOR != 0
            || self.hole_count != 0
        {
            return false;
        }
        let keys = self.keys as usize as *const crate::ArrayHeader;
        let mut optional = false;
        for i in 0..self.logical_key_count {
            // SAFETY: the caller proved an immutable prefix of the record's keys.
            let entry_optional = unsafe { ka::keys_entry(keys, i) } & ka::ENTRY_OPTIONAL != 0;
            if optional && !entry_optional {
                return false;
            }
            optional |= entry_optional;
        }
        optional
    }

    /// The E2 enumeration bits, in `key_attrs::ENUM_*` positions.
    #[inline]
    pub(crate) fn enum_bits(&self) -> u32 {
        ((self.keys_node_and_element_kind & RECORD_ENUM_MASK) >> RECORD_ENUM_SHIFT) << 8
    }
}
const RECORD_KEYS_NODE_SHIFT: u32 = perry_abi::shape_record::RECORD_KEYS_NODE_SHIFT;
const _: () = assert!(
    crate::object::canonical_keys::NODE_ID_LIMIT as u64
        == (1u64 << (32 - RECORD_KEYS_NODE_SHIFT)) - 1
);
