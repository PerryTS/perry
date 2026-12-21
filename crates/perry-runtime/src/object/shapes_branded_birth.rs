//! Declared WeakMap/WeakSet birth layouts, installed at agent creation.
//! These ids name immutable scalar facts and are retained by the layout,
//! just like the intrinsic function layouts. Nothing is learned at use.
use super::*;

// The first plain granule after the compiler's reserved static band.
pub(crate) const WEAKMAP_BIRTH_LAYOUT: u32 = SHAPE_ID_BASE + (4 << 20);
pub(crate) const WEAKSET_BIRTH_LAYOUT: u32 = WEAKMAP_BIRTH_LAYOUT + 1;
const _: () = assert!(WEAKMAP_BIRTH_LAYOUT == crate::codegen_abi::WEAKMAP_BIRTH_LAYOUT);
const _: () = assert!(WEAKSET_BIRTH_LAYOUT == crate::codegen_abi::WEAKSET_BIRTH_LAYOUT);
/// The ShapeId of the declared empty ordinary layout
/// (`codegen_abi::EMPTY_ORDINARY_BIRTH_LAYOUT_WORD`).
pub(crate) const EMPTY_ORDINARY_BIRTH_LAYOUT: u32 = WEAKSET_BIRTH_LAYOUT + 1;
pub(crate) const NATIVE_BIRTH_LAYOUT_END: u32 = EMPTY_ORDINARY_BIRTH_LAYOUT + 1;
const _: () = assert!(
    crate::codegen_abi::EMPTY_ORDINARY_TABLE_WORD
        == crate::codegen_abi::EMPTY_ORDINARY_BIRTH_LAYOUT_WORD
            | crate::object::overflow::SHADOW_BIT
);
const _: () = assert!(STATIC_SHAPE_ID_END <= WEAKMAP_BIRTH_LAYOUT);
const _: () = assert!(NATIVE_BIRTH_LAYOUT_END < SITE_SHAPE_ID_END);
const _: () = assert!(WEAKMAP_BIRTH_LAYOUT & SHAPE_ID_KIND_MASK == 0);

pub(crate) const fn branded_birth_layout(class_id: u32) -> u32 {
    match class_id {
        crate::weakref::CLASS_ID_WEAKMAP => crate::codegen_abi::WEAKMAP_BIRTH_LAYOUT_WORD,
        crate::weakref::CLASS_ID_WEAKSET => crate::codegen_abi::WEAKSET_BIRTH_LAYOUT_WORD,
        _ => panic!("no declared native birth layout for class"),
    }
}

#[cfg(test)]
#[path = "shapes_branded_birth_tests.rs"]
mod tests;

#[cfg(test)]
mod empty_ordinary_birth_tests {
    use crate::codegen_abi::{EMPTY_ORDINARY_BIRTH_LAYOUT_WORD, EMPTY_ORDINARY_TABLE_WORD};
    use crate::object::shapes::LayoutWord;

    fn record(word: u32) -> super::ShapeRecord {
        let r = super::ShapeSlab::agent_record_for_word_present(LayoutWord(word)).expect("present");
        // SAFETY: a present record of this agent, read immediately.
        unsafe { *r }
    }

    /// Premise P1a: every keyless plain birth whose [[Prototype]] is
    /// Object.prototype (kind `Ordinary`, no keys, no live slot) returns the
    /// seeded record; a table installed on it gives the table word. An
    /// unmarked runtime birth (kind `OrdinaryUnmarked`) has other facts and
    /// so another row.
    #[test]
    fn keyless_ordinary_births_carry_the_declared_empty_word() {
        let seed = record(EMPTY_ORDINARY_BIRTH_LAYOUT_WORD);
        assert_eq!(
            (seed.keys, seed.live_inline_slot_count, seed.proto_id),
            (0, 0, 0)
        );
        for _ in 0..3 {
            let obj = crate::object::alloc_basic::object_alloc_plain(0);
            assert_eq!(
                unsafe { (*obj).parent_class_id },
                EMPTY_ORDINARY_BIRTH_LAYOUT_WORD
            );
        }
        let unmarked = crate::object::js_object_alloc(0, 0);
        assert_ne!(
            unsafe { (*unmarked).parent_class_id },
            EMPTY_ORDINARY_BIRTH_LAYOUT_WORD
        );
        let obj = crate::object::alloc_basic::object_alloc_plain(0);
        let t = unsafe { crate::object::overflow::start_empty(obj, 0) };
        unsafe { crate::object::overflow::install(obj, t) };
        assert_eq!(unsafe { (*obj).parent_class_id }, EMPTY_ORDINARY_TABLE_WORD);
    }
}
