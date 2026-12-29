//! Only defining modules may publish class names and parent edges.

use crate::{CompileOptions, ImportedClass, compile_module};
use perry_hir::{Class, Module};

fn imported_class() -> ImportedClass {
    ImportedClass {
        name: "Original".to_string(),
        local_alias: None,
        namespace: None,
        source_prefix: "source_ts".to_string(),
        constructor_param_count: 0,
        has_own_constructor: false,
        constructor_has_rest: false,
        constructor_has_synthetic_arguments: false,
        constructor_reads_new_target: true,
        has_instance_fields: false,
        method_names: Vec::new(),
        proven_this_method_names: Vec::new(),
        proven_this_tower_method_names: Vec::new(),
        method_return_types: Vec::new(),
        method_param_counts: Vec::new(),
        method_has_rest: Vec::new(),
        method_has_synthetic_arguments: Vec::new(),
        method_arguments_length_only: Vec::new(),
        static_field_names: Vec::new(),
        static_method_names: Vec::new(),
        static_method_return_types: Vec::new(),
        static_method_param_counts: Vec::new(),
        static_method_has_rest: Vec::new(),
        static_method_has_user_rest: Vec::new(),
        static_method_has_synthetic_arguments: Vec::new(),
        getter_names: Vec::new(),
        getter_return_types: Vec::new(),
        setter_names: Vec::new(),
        parent_name: None,
        parent_is_global: false,
        field_names: Vec::new(),
        unlisted_fields: Vec::new(),
        field_types: Vec::new(),
        source_class_id: Some(42),
        return_shape_imports: Vec::new(),
        object_literal: None,
    }
}

fn local_class(id: u32, name: &str) -> Class {
    Class {
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: Vec::new(),
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        computed_members: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

fn ir(module: &Module, imported: Vec<ImportedClass>) -> String {
    String::from_utf8(
        compile_module(
            module,
            CompileOptions {
                emit_ir_only: true,
                imported_classes: imported,
                ..Default::default()
            },
        )
        .expect("class metadata compiles"),
    )
    .expect("LLVM IR is UTF-8")
}

fn name_registrations(ir: &str) -> Vec<&str> {
    ir.lines()
        .filter(|line| line.contains("call void @js_register_class_name("))
        .collect()
}

#[test]
fn self_namespace_import_shares_the_local_keys_global() {
    let mut module = Module::new("source.ts");
    module.classes.push(local_class(42, "Original"));
    let mut imported = imported_class();
    imported.namespace = Some("self".to_string());
    let ir = ir(&module, vec![imported]);
    let globals: Vec<_> = ir
        .lines()
        .filter_map(|line| line.strip_prefix("@perry_class_keys_")?.split_once(" = "))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(globals, ["source_ts__Original"]);
}

#[test]
fn imported_namespace_classes_do_not_register_display_names() {
    let module = Module::new("namespace_consumer.ts");
    let mut imported = imported_class();
    imported.namespace = Some("NS".to_string());
    let ir = ir(&module, vec![imported]);
    assert!(
        ir.contains("call void @js_register_class_id(i32 42)"),
        "imported class must be present in the fixture"
    );
    assert!(
        name_registrations(&ir).is_empty(),
        "the defining module owns the display name: {:?}",
        name_registrations(&ir)
    );
}

#[test]
fn imported_aliases_do_not_register_display_names() {
    let module = Module::new("alias_consumer.ts");
    let mut imported = imported_class();
    imported.local_alias = Some("Renamed".to_string());
    let ir = ir(&module, vec![imported]);
    assert!(
        ir.contains("call void @js_register_class_id(i32 42)"),
        "imported class must be present in the fixture"
    );
    assert!(
        name_registrations(&ir).is_empty(),
        "a local alias must not overwrite the source name: {:?}",
        name_registrations(&ir)
    );
}

#[test]
fn local_classes_register_their_recorded_display_name_once() {
    let mut module = Module::new("class_source.ts");
    let mut class = local_class(42, "InternalUniqueName");
    class.aliases.push("SelfBinding".to_string());
    module.classes.push(class);
    module.class_display_names.insert(42, "Visible".to_string());
    let ir = ir(&module, Vec::new());
    let registrations = name_registrations(&ir);
    assert_eq!(
        registrations.len(),
        1,
        "the local class must still register its name once"
    );
    assert!(registrations[0].contains("i32 42"));
    assert!(
        ir.contains(r#"c"Visible\00""#),
        "the recorded JS display name must be emitted"
    );
}

fn parent_registrations(ir: &str) -> Vec<&str> {
    ir.lines()
        .filter(|line| line.contains("call void @js_register_class_parent("))
        .collect()
}

#[test]
fn imported_classes_do_not_publish_parent_edges() {
    for namespace in [None, Some("NS".to_string())] {
        let module = Module::new("parent_consumer.ts");
        let mut imported = imported_class();
        imported.parent_name = Some("Error".to_string());
        imported.local_alias = Some("Renamed".to_string());
        imported.namespace = namespace;
        let ir = ir(&module, vec![imported]);
        assert!(ir.contains("call void @js_register_class_id(i32 42)"));
        assert!(
            parent_registrations(&ir).is_empty(),
            "the defining module publishes the imported class's parent edge: {:?}",
            parent_registrations(&ir)
        );
    }
}

#[test]
fn local_class_aliases_publish_one_parent_edge() {
    let mut module = Module::new("parent_source.ts");
    let mut class = local_class(42, "InternalUniqueName");
    class.aliases.push("SelfBinding".to_string());
    class.extends_name = Some("Error".to_string());
    module.classes.push(class);
    let ir = ir(&module, Vec::new());
    let registrations = parent_registrations(&ir);
    assert_eq!(registrations.len(), 1, "{registrations:?}");
    assert!(registrations[0].contains("i32 42, i32 4294901761"));
}

#[test]
fn local_subclass_resolves_its_imported_parent_alias() {
    let mut module = Module::new("local_child.ts");
    let mut imported = imported_class();
    imported.local_alias = Some("Renamed".to_string());
    imported.parent_name = Some("Error".to_string());
    let mut child = local_class(43, "Child");
    child.extends_name = Some("Renamed".to_string());
    module.classes.push(child);
    let ir = ir(&module, vec![imported]);
    let registrations = parent_registrations(&ir);
    assert_eq!(registrations.len(), 1, "{registrations:?}");
    assert!(registrations[0].contains("i32 43, i32 42"));
}

/// R-CLASS-RECORD-STATIC: a local class's declaration constant is its static
/// record. It carries the record flag, the class `.length` and each method's
/// spec length; module init registers neither the id, the length, the
/// method's string member order nor its bind length.
#[test]
fn a_local_class_declaration_is_its_static_record() {
    let mut module = Module::new("record.ts");
    let mut class = local_class(42, "Rec");
    let mut next_local = 0;
    let mut param = |name: &str, default: bool| {
        next_local += 1;
        perry_hir::Param {
            id: next_local,
            name: name.to_string(),
            ty: perry_hir::types::Type::Any,
            default: default.then_some(perry_hir::Expr::Number(1.0)),
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
            byte_offset: 0,
        }
    };
    let function = |id: u32, name: &str, params: Vec<perry_hir::Param>| perry_hir::Function {
        id,
        byte_offset: 0,
        name: name.to_string(),
        type_params: Vec::new(),
        params,
        return_type: perry_hir::types::Type::Any,
        body: Vec::new(),
        is_async: false,
        is_generator: false,
        is_strict: true,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
    };
    let ctor_params = vec![param("a", false), param("b", false), param("c", true)];
    let method_params = vec![param("x", false), param("y", true)];
    class.constructor = Some(function(899, "constructor", ctor_params));
    class.methods.push(function(900, "m", method_params));
    module.classes.push(class);
    let ir = ir(&module, Vec::new());
    for call in [
        "js_register_class_id(i32 42",
        "js_register_class_length(i32 42",
        "js_register_class_string_member_order(i64 42",
        "js_register_class_method_bind_length(i64 42",
    ] {
        assert!(!ir.contains(call), "recorded, not registered: {call}");
    }
    let decl = ir
        .lines()
        .find(|l| l.starts_with("@__perry_class_decl_42 = "))
        .expect("declaration constant");
    // Length, then the instance key list fields (none: no instance keys).
    assert!(
        decl.ends_with("i32 2, i32 0, ptr null, i64 0, ptr null }"),
        "length 2 in the record: {decl}"
    );
    let values = decl.split(" } { ").nth(1).expect("constant value");
    let flags: u32 = values
        .split(", ")
        .nth(3)
        .unwrap()
        .trim_start_matches("i32 ")
        .parse()
        .unwrap();
    assert_ne!(flags & 64, 0, "record flag: {decl}");
    let members = ir
        .lines()
        .find(|l| l.starts_with("@__perry_class_decl_members_42 = "))
        .expect("member records");
    assert!(
        members.contains("i32 900, i32 2, i8 0, i8 4, i16 1 }"),
        "spec length 1: {members}"
    );
}
