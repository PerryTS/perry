//! Interleaved static field/static-block init statement emission.
//!
//! Split out of `class_decl.rs` to stay under the file-size CI gate.

use swc_ecma_ast as ast;

use crate::ir::*;

fn to_property_key(key: Expr, byte_offset: u32) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: "js_to_property_key".to_string(),
            param_types: vec![crate::types::Type::Any],
            return_type: crate::types::Type::Any,
        }),
        args: vec![key],
        type_args: Vec::new(),
        byte_offset,
        callee_text: None,
    }
}

/// Hidden slot/value pairs for public computed fields in source order, with
/// each element's absolute ClassBody position (used to merge field names with
/// computed methods/accessors). The values include the required ToPropertyKey
/// coercion.
pub(crate) fn computed_field_key_initializers_with_order(
    class_body: &[ast::ClassMember],
    fields: &[ClassField],
    static_fields: &[ClassField],
) -> Vec<(usize, String, Expr, u32)> {
    let mut result = Vec::new();
    let mut field_idx = 0usize;
    let mut static_field_idx = 0usize;
    for (source_order, member) in class_body.iter().enumerate() {
        match member {
            ast::ClassMember::ClassProp(prop) if !prop.declare && !prop.is_abstract => {
                let field = if prop.is_static {
                    let field = static_fields.get(static_field_idx);
                    static_field_idx += 1;
                    field
                } else {
                    let field = fields.get(field_idx);
                    field_idx += 1;
                    field
                };
                if let Some(field) = field
                    && let Some(key) = field.key_expr.as_ref()
                {
                    result.push((
                        source_order,
                        field.name.clone(),
                        to_property_key(key.clone(), field.byte_offset),
                        field.byte_offset,
                    ));
                }
            }
            ast::ClassMember::PrivateProp(prop) => {
                if prop.is_static {
                    static_field_idx += 1;
                } else {
                    field_idx += 1;
                }
            }
            _ => {}
        }
    }
    result
}

/// Whether a static accessor of the class has the name of its static field
/// `name`, or a computed name, which can be the same.
pub(crate) fn static_accessor_can_own(class_body: &[ast::ClassMember], name: &str) -> bool {
    class_body.iter().any(|member| match member {
        ast::ClassMember::Method(m) if m.is_static && m.kind != ast::MethodKind::Method => {
            !name.starts_with('#')
                && super::class_decl::static_method_key(m).is_none_or(|key| key == name)
        }
        _ => false,
    })
}

/// DefineField of a static field that an accessor of the class can own: the
/// field replaces the accessor, where a store would run its setter.
pub(crate) fn define_static_over_accessor(class_name: &str, name: &str, value: Expr) -> Expr {
    Expr::ClassStaticSymbolSet {
        class_name: class_name.to_string(),
        key: Box::new(Expr::String(name.to_string())),
        value: Box::new(value),
    }
}

/// Per ClassDefinitionEvaluation step 34, a class's static fields and
/// static blocks evaluate in a single pass over source order — a static
/// block sequenced between two static fields must run between them, not
/// after every field has already been set. `static_fields` and
/// `static_methods` (which folds each `static { ... }` block in as a
/// synthetic `__perry_static_init_N` method, see the `StaticBlock` arm
/// above) are each individually in source order relative to their own
/// kind — the first pass over `class_body` appends to exactly one of the
/// two per relevant member, never reordering within a kind — so replaying
/// `class_body` and advancing one cursor per kind reconstructs the true
/// interleaving without matching by name (a computed-key field's `name` is
/// only a synthetic placeholder, see `ClassField::key_expr`).
///
/// test262 language/statements/class/static-init-sequence.js and
/// static-init-abrupt.js cover this (a throw inside an earlier block must also skip
/// the later-positioned field).
///
/// The caller has already evaluated and stored all computed names in source
/// order (`prepare_ordered_class_computed_names`).
pub(crate) fn build_interleaved_static_init_stmts_after_computed_names(
    class_body: &[ast::ClassMember],
    class_name: &str,
    static_fields: &[ClassField],
    static_methods: &[Function],
) -> Vec<Stmt> {
    let emit_field = |out: &mut Vec<Stmt>, sf: &ClassField| {
        // ClassDefinitionEvaluation defines every static field, one without an
        // initializer with the value `undefined` (DefineField, 7.3.34), at its
        // source position: the own property's order, and a class evaluated
        // again gets a fresh `undefined`. A computed key that evaluates to
        // "prototype" throws here as well (test262 fields-computed-name-static-
        // *propname-prototype).
        // `this` in a static field initializer is the class constructor.
        let mut init_value = sf.init.clone().unwrap_or(Expr::Undefined);
        crate::analysis::substitute_lexical_this_in_expr(
            &mut init_value,
            &Expr::ClassRef(class_name.to_string()),
        );
        out.push(if sf.key_expr.is_some() {
            Stmt::Expr(Expr::ClassStaticSymbolSet {
                class_name: class_name.to_string(),
                key: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::ClassRef(class_name.to_string())),
                    property: sf.name.clone(),
                    byte_offset: 0,
                }),
                value: Box::new(init_value),
            })
        } else if static_accessor_can_own(class_body, &sf.name) {
            Stmt::Expr(define_static_over_accessor(
                class_name, &sf.name, init_value,
            ))
        } else {
            Stmt::Expr(Expr::StaticFieldSet {
                byte_offset: sf.byte_offset,
                class_name: class_name.to_string(),
                field_name: sf.name.clone(),
                value: Box::new(init_value),
            })
        });
    };

    let mut out = Vec::new();
    // Static fields and blocks initialize only after all computed keys above
    // have been resolved. Their relative source order is still preserved.
    let mut field_idx = 0usize;
    let mut block_idx = 0usize;
    for member in class_body {
        match member {
            ast::ClassMember::ClassProp(prop)
                if !prop.declare && !prop.is_abstract && prop.is_static =>
            {
                if let Some(sf) = static_fields.get(field_idx) {
                    emit_field(&mut out, sf);
                }
                field_idx += 1;
            }
            ast::ClassMember::PrivateProp(prop) if prop.is_static => {
                if let Some(sf) = static_fields.get(field_idx) {
                    emit_field(&mut out, sf);
                }
                field_idx += 1;
            }
            ast::ClassMember::StaticBlock(block) => {
                let method_name = format!("__perry_static_init_{}", block_idx);
                block_idx += 1;
                if static_methods.iter().any(|m| m.name == method_name) {
                    out.push(Stmt::Expr(Expr::StaticMethodCall {
                        callee_text: None,
                        byte_offset: block.span.lo.0,
                        class_name: class_name.to_string(),
                        method_name,
                        args: Vec::new(),
                    }));
                }
            }
            _ => {}
        }
    }
    out
}
