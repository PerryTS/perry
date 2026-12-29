//! Codegen views of classes and object literals a module imports.

/// Builds the complete codegen view of a foreign HIR class.
///
/// Callers choose only the import binding (when the route introduces one) and
/// the already-resolved defining-module prefix.  All other metadata must
/// describe the class definition itself, so keeping it here prevents import
/// routes from drifting as `ImportedClass` gains fields.
/// `extends Name` read from the global object: no binding of `Name` exists
/// in the defining module, so the parent is the global, not a class.
fn heritage_is_bare_global(class: &perry_hir::Class) -> bool {
    let Some(name) = class.extends_name.as_deref() else {
        return false;
    };
    matches!(
        class.extends_expr.as_deref(),
        Some(perry_hir::Expr::PropertyGet { object, property, .. })
            if matches!(object.as_ref(), perry_hir::Expr::GlobalGet(_)) && property == name
    )
}

pub(super) fn imported_class_from_hir(
    class: &perry_hir::Class,
    source_prefix: String,
    local_alias: Option<String>,
    proven_this_method_names: Vec<String>,
    proven_this_tower_method_names: Vec<String>,
) -> perry_codegen::ImportedClass {
    let ctor_abi = perry_codegen::context_free_ctor_abi(class).unwrap_or_default();
    perry_codegen::ImportedClass {
        name: class.name.clone(),
        local_alias,
        namespace: None,
        source_prefix,
        // Filled from the defining module's constructor contract after all
        // import routes have been prepared, before cache lookup or codegen.
        constructor_param_count: class
            .constructor
            .as_ref()
            .map_or(0, |ctor| ctor.params.len()),
        has_own_constructor: class.constructor.is_some(),
        // Trailing array slots this class's own constructor declares. A
        // no-own-ctor class emits a positional forwarder, so it reports none
        // until the constructor contract resolves its ancestor's ABI (#10484).
        constructor_has_rest: ctor_abi.has_rest,
        constructor_has_synthetic_arguments: ctor_abi.has_synthetic_arguments,
        constructor_reads_new_target: true,
        has_instance_fields: !class.fields.is_empty(),
        method_names: class
            .methods
            .iter()
            .map(|method| method.name.clone())
            .collect(),
        proven_this_method_names,
        proven_this_tower_method_names,
        method_return_types: class
            .methods
            .iter()
            .map(|method| method.return_type.clone())
            .collect(),
        method_param_counts: class
            .methods
            .iter()
            .map(|method| method.params.len())
            .collect(),
        method_has_rest: class
            .methods
            .iter()
            .map(|method| method.params.iter().any(|param| param.is_rest))
            .collect(),
        method_has_synthetic_arguments: class
            .methods
            .iter()
            .map(|method| {
                method
                    .params
                    .last()
                    .is_some_and(|param| param.arguments_object.is_some())
            })
            .collect(),
        method_arguments_length_only: class
            .methods
            .iter()
            .map(perry_codegen::method_supports_arguments_length_direct_abi)
            .collect(),
        static_field_names: class
            .static_fields
            .iter()
            .filter(|field| field.key_expr.is_none())
            .map(|field| field.name.clone())
            .collect(),
        static_method_names: class
            .static_methods
            .iter()
            .map(|method| method.name.clone())
            .collect(),
        static_method_return_types: class
            .static_methods
            .iter()
            .map(|method| method.return_type.clone())
            .collect(),
        static_method_param_counts: class
            .static_methods
            .iter()
            .map(|method| method.params.len())
            .collect(),
        static_method_has_rest: class
            .static_methods
            .iter()
            .map(|method| method.params.iter().any(|param| param.is_rest))
            .collect(),
        static_method_has_user_rest: class
            .static_methods
            .iter()
            .map(|method| {
                method
                    .params
                    .iter()
                    .any(|param| param.is_rest && param.arguments_object.is_none())
            })
            .collect(),
        static_method_has_synthetic_arguments: class
            .static_methods
            .iter()
            .map(|method| {
                method
                    .params
                    .last()
                    .is_some_and(|param| param.arguments_object.is_some())
            })
            .collect(),
        getter_names: class.getters.iter().map(|(name, _)| name.clone()).collect(),
        getter_return_types: class
            .getters
            .iter()
            .map(|(_, getter)| getter.return_type.clone())
            .collect(),
        setter_names: class.setters.iter().map(|(name, _)| name.clone()).collect(),
        parent_name: class.extends_name.clone(),
        parent_is_global: class.extends.is_none() && heritage_is_bare_global(class),
        // The keys the definer's instances carry: a private name (`#p`) is
        // no key (the definer's own keys global drops it), so an importer
        // stub spells the definer's list and holds the definer's cell.
        field_names: class
            .fields
            .iter()
            .filter(|field| field.key_expr.is_none() && !field.is_private)
            .map(|field| field.name.clone())
            .collect(),
        field_types: class
            .fields
            .iter()
            .filter(|field| field.key_expr.is_none() && !field.is_private)
            .map(|field| field.ty.clone())
            .collect(),
        unlisted_fields: unlisted_fields(&class.fields),
        source_class_id: Some(class.id),
        return_shape_imports: Vec::new(),
        object_literal: None,
    }
}

/// `ImportedClass::unlisted_fields` of a class declared with `fields`.
fn unlisted_fields(fields: &[perry_hir::ClassField]) -> Vec<(u32, perry_codegen::UnlistedField)> {
    use perry_codegen::UnlistedField;
    let mut listed = 0;
    let mut out = Vec::new();
    for field in fields {
        if field.is_private {
            out.push((listed, UnlistedField::Private(field.name.clone())));
        } else if let Some(key) = &field.key_expr {
            let key = match key {
                perry_hir::Expr::WellKnownSymbol(symbol) => UnlistedField::WellKnownSymbol(symbol),
                _ => UnlistedField::Computed,
            };
            out.push((listed, key));
        } else {
            listed += 1;
        }
    }
    out
}

pub(super) fn imported_object_literal_from_capability(
    capability: &perry_codegen::ExportedObjectLiteralCapability,
    source_prefix: String,
    source_export_name: String,
    local_binding: String,
) -> perry_codegen::ImportedClass {
    // Keep the anonymous shape distinct from user-visible class/import names
    // in the consumer while retaining the producer's class name for external
    // keys/constructor symbol formation.
    let receiver_class_name = format!(
        "__ImportedObject_{}_{}_{}",
        source_prefix, capability.global_id, local_binding
    );
    perry_codegen::ImportedClass {
        name: capability.class_name.clone(),
        local_alias: Some(receiver_class_name.clone()),
        namespace: None,
        source_prefix: source_prefix.clone(),
        constructor_param_count: capability.field_names.len(),
        has_own_constructor: true,
        constructor_has_rest: false,
        constructor_has_synthetic_arguments: false,
        constructor_reads_new_target: true,
        has_instance_fields: !capability.field_names.is_empty(),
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
        field_names: capability.field_names.clone(),
        field_types: vec![perry_hir::types::Type::Any; capability.field_names.len()],
        unlisted_fields: Vec::new(),
        source_class_id: Some(capability.class_id),
        return_shape_imports: Vec::new(),
        object_literal: Some(perry_codegen::ImportedObjectLiteral {
            local_binding,
            source_export_name,
            source_prefix,
            receiver_class_name,
            source_global_id: capability.global_id,
            final_shape: capability.final_shape.clone(),
            methods: capability.methods.clone(),
        }),
    }
}

pub(super) fn proven_this_methods_for_import(
    class: &perry_hir::Class,
    published: &std::collections::HashMap<usize, Vec<String>>,
) -> Vec<String> {
    published
        .get(&(class as *const perry_hir::Class as usize))
        .cloned()
        .unwrap_or_default()
}

/// Collect class names reachable through a declared type. Imported class
/// metadata is non-owning compile-time information, so following container,
/// object, and callable types is conservative: it can make a later derived
/// value eligible for guarded dispatch without creating a runtime import or
/// changing module initialization order. For callable values only the result
/// type is reachable; parameter types do not describe anything the consumer
/// receives and must not expand its class metadata.
pub(super) fn collect_named_class_refs(
    ty: &perry_hir::types::Type,
    refs: &mut std::collections::BTreeSet<String>,
) {
    use perry_hir::types::Type;

    match ty {
        Type::Named(name) => {
            refs.insert(name.clone());
        }
        Type::Generic { base, type_args } => {
            refs.insert(base.clone());
            for arg in type_args {
                collect_named_class_refs(arg, refs);
            }
        }
        Type::Array(element) | Type::Promise(element) => {
            collect_named_class_refs(element, refs);
        }
        Type::Tuple(elements) | Type::Union(elements) => {
            for element in elements {
                collect_named_class_refs(element, refs);
            }
        }
        Type::Object(object) => {
            if let Some(name) = &object.name {
                refs.insert(name.clone());
            }
            for property in object.properties.values() {
                collect_named_class_refs(&property.ty, refs);
            }
            if let Some(index) = &object.index_signature {
                collect_named_class_refs(index, refs);
            }
        }
        Type::Function(function) => {
            collect_named_class_refs(&function.return_type, refs);
        }
        Type::Void
        | Type::Null
        | Type::Boolean
        | Type::Number
        | Type::Int32
        | Type::BigInt
        | Type::String
        | Type::StringLiteral(_)
        | Type::Symbol
        | Type::Any
        | Type::Unknown
        | Type::Never
        | Type::TypeVar(_) => {}
    }
}

#[cfg(test)]
mod imported_class_return_type_tests {
    use super::collect_named_class_refs;
    use perry_hir::types::{FunctionType, Type};

    #[test]
    fn follows_callable_results_without_importing_parameter_classes() {
        let ty = Type::Function(FunctionType {
            params: vec![("input".into(), Type::Named("InputOnly".into()), false)],
            return_type: Box::new(Type::Array(Box::new(Type::Named("Returned".into())))),
            is_async: false,
            is_generator: false,
        });
        let mut refs = std::collections::BTreeSet::new();

        collect_named_class_refs(&ty, &mut refs);

        assert_eq!(refs.into_iter().collect::<Vec<_>>(), ["Returned"]);
    }
}
