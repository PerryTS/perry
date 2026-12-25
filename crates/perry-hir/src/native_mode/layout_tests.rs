use super::ir::{Scalar, Struct};
use super::layout::structs;
use super::lower_tests::hir;
use std::collections::HashMap;

fn layout(classes: &str) -> anyhow::Result<Vec<Struct>> {
    let scalars = ["u8", "i32", "u32", "u64", "i64"].map(|name| {
        (
            name.to_string(),
            Scalar::from_name(name).expect("a number type"),
        )
    });
    let module = hir(classes);
    let mut types = HashMap::from(scalars);
    super::class::add_types(&module, 0, &mut types);
    structs(&module, &types)
}

/// The offsets of the fields, then the size and the alignment.
fn places(class: &Struct) -> (Vec<u32>, u32, u32) {
    let offsets = class.fields.iter().map(|field| field.offset).collect();
    (offsets, class.size, class.align)
}

#[test]
fn fields_lie_where_c_puts_them() {
    let classes = layout(
        "class Slot { key: u64 = 0n; off: u32 = 0; len: u32 = 0 }
         class Mixed { a: u8 = 0; b: u64 = 0n; c: boolean = false; d: i32 = 0; e: u8 = 0 }
         class Small { a: u8 = 0; b: boolean = true; #c: u8 = 0 }
         class Tail { a: number = 0; b: u8 = 0 }
         class Empty {}",
    )
    .expect("the classes have a layout");
    let places: Vec<_> = classes.iter().map(places).collect();
    assert_eq!(places[0], (vec![0, 8, 12], 16, 8));
    assert_eq!(places[1], (vec![0, 8, 16, 20, 24], 32, 8));
    assert_eq!(places[2], (vec![0, 1, 2], 3, 1));
    assert_eq!(places[3], (vec![0, 8], 16, 8));
    assert_eq!(places[4], (vec![], 1, 1));
}

#[test]
fn a_reference_is_one_pointer() {
    let classes = layout(
        "class Stack { size: u32 = 0; top: Item | null = null }
         class Item { next: Item | null = null; owner: Stack; constructor(s: Stack) { this.owner = s } }",
    )
    .expect("the classes have a layout");
    assert_eq!(places(&classes[0]), (vec![0, 8], 16, 8));
    assert_eq!(places(&classes[1]), (vec![0, 8], 16, 8));
    assert_eq!(classes[0].fields[1].ty, Scalar::Pointer(1));
    assert_eq!(classes[1].fields[1].ty, Scalar::Pointer(0));
}

#[test]
fn a_number_that_can_be_null_has_no_layout() {
    let error = layout("class A { x: u32 | null = null }").expect_err("no layout");
    assert!(error.to_string().contains("the field `x`"), "{error}");
}
