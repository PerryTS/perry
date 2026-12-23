//! A class slot is a named key's packed index only while nothing the packed
//! layout leaves out is defined before it (`chain_field_slot`).
use super::chain_field_slot;
use crate::UnlistedField;
use perry_hir::ClassField;

fn chain(source: &str, names: &[&str]) -> Vec<(String, Vec<ClassField>)> {
    let ast = perry_parser::parse_typescript(source, "slots.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "slots", "slots.ts").unwrap();
    names
        .iter()
        .map(|name| {
            let class = hir.classes.iter().find(|c| c.name == *name).unwrap();
            (name.to_string(), class.fields.clone())
        })
        .collect()
}

const SOURCE: &str = r#"
class Tag { a = 1; [Symbol.toStringTag] = "T"; b = 2; }
class Last { a = 1; ["k" + 1] = "K"; }
class Priv { a = 1; #p = 2; b = 3; get() { return this.#p; } }
class Sub { d = 4; }
class Members { a = 1; [Symbol.iterator]() {} get [Symbol.toStringTag]() { return "M"; } #m() {} b = 2; }
class Same { a = 1; ["a"] = 5; b = 2; }
"#;

/// The chain of a subclass, as the module that declares every class has it
/// and as one that imports the parent has it.
fn both(parent: &str) -> [Vec<(String, Vec<ClassField>)>; 2] {
    let local = chain(SOURCE, &[parent, "Sub"]);
    let mut listed = 0;
    let mut import = crate::ImportedClass {
        name: parent.into(),
        ..crate::expr::super_constructor::no_heritage_tests::same_named_import(parent)
    };
    import.field_names.clear();
    for f in &local[0].1 {
        if f.is_private {
            import
                .unlisted_fields
                .push((listed, UnlistedField::Private(f.name.clone())));
        } else if f.key_expr.is_some() {
            import
                .unlisted_fields
                .push((listed, UnlistedField::Computed));
        } else {
            listed += 1;
            import.field_names.push(f.name.clone());
        }
    }
    let mut stub = local.clone();
    stub[0].1 = import.stub_fields(|_| perry_hir::types::Type::Any);
    [local, stub]
}

#[test]
fn a_field_after_an_unlisted_entry_has_no_slot_in_any_module() {
    for parent in ["Tag", "Last", "Priv"] {
        for chain in both(parent) {
            assert_eq!(chain_field_slot(&chain, "a"), Ok(0), "{parent}");
            assert!(chain_field_slot(&chain, "d").is_err(), "{parent}.d");
            assert!(chain_field_slot(&chain, "b").is_err(), "{parent}.b");
            assert!(chain_field_slot(&chain, "").is_err());
        }
    }
    let same = chain(SOURCE, &["Same"]);
    assert!(chain_field_slot(&same, "b").is_err());
}

#[test]
fn a_method_or_accessor_between_fields_takes_no_slot() {
    for chain in both("Members") {
        assert_eq!(chain_field_slot(&chain, "b"), Ok(1));
        assert_eq!(chain_field_slot(&chain, "d"), Ok(2));
    }
}

/// Only the class that claims its private field leaves the shapes the guards
/// accept: a stub's entry marks a place, so the fields before it stay direct.
#[test]
fn a_private_entry_of_an_imported_stub_leaves_the_fields_before_it_direct() {
    let class = |fields: Vec<ClassField>| {
        let ast = perry_parser::parse_typescript("class C {}", "stub.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "stub", "stub.ts").unwrap();
        perry_hir::Class {
            fields,
            ..hir.classes[0].clone()
        }
    };
    let [local, stub] = both("Priv").map(|chain| class(chain[0].1.clone()));
    use crate::expr::class_field_inline_guard::adds_private_elements;
    assert!(adds_private_elements(&local));
    assert!(!adds_private_elements(&stub));
}

/// A key the importer knows to be a symbol cannot be the name of a method or
/// field; one it does not know can be any.
#[test]
fn an_imported_symbol_key_is_no_name() {
    let mut import = crate::expr::super_constructor::no_heritage_tests::same_named_import("Tag");
    import.unlisted_fields = vec![
        (0, UnlistedField::Private("#p".into())),
        (0, UnlistedField::WellKnownSymbol("toStringTag")),
        (0, UnlistedField::Computed),
    ];
    let fields = import.stub_fields(|_| perry_hir::types::Type::Any);
    let any_name: Vec<bool> = fields[..3]
        .iter()
        .map(ClassField::may_define_any_name)
        .collect();
    assert_eq!(any_name, [false, false, true]);
    let source = &chain(SOURCE, &["Tag", "Last"]);
    assert!(!source[0].1.iter().any(ClassField::may_define_any_name));
    assert!(source[1].1.iter().any(ClassField::may_define_any_name));
}
