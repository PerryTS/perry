//! The own-key reservations of a class: its parameter properties and the
//! `this.x = v` stores of its constructor.
//!
//! A class declaration and a class expression evaluate the same class body
//! (ECMA-262 15.7.14 ClassDefinitionEvaluation), so both lowerings settle
//! their fields here: the layout does not depend on the form.

use super::*;

/// Completes `fields` (the class's own field elements) with the parameter
/// properties and with a reservation for every key the constructor stores
/// that the class does not inherit, in the constructor's order, and
/// registers the class's field, accessor and method names (own and
/// inherited) for the classes that extend it.
///
/// `parent` is the parent's class name when the heritage names one. With a
/// parent known only as a value nothing is known to be inherited.
pub(super) fn reserve_constructor_stores(
    ctx: &mut LoweringContext,
    class: &ast::Class,
    name: &str,
    parent: Option<&str>,
    fields: &mut Vec<ClassField>,
) {
    // Detect fields from TypeScript parameter properties (e.g., constructor(public name: string)).
    // SWC represents these as TsParamProp in the AST. They must be registered as class fields
    // so that `this.name` access in methods can find them by field index.
    {
        let declared_field_names: std::collections::HashSet<String> =
            fields.iter().map(|f| f.name.clone()).collect();
        // Defined fields: TypeScript (ES2022+) declares parameter properties
        // ahead of every class field, so their keys come first.
        let mut param_prop_fields = Vec::new();
        for member in &class.body {
            if let ast::ClassMember::Constructor(ctor) = member {
                for param in &ctor.params {
                    if let ast::ParamOrTsParamProp::TsParamProp(ts_prop) = param {
                        let (param_name, param_type) = match &ts_prop.param {
                            ast::TsParamPropParam::Ident(ident) => {
                                let pname = ident.id.sym.to_string();
                                let ty = ident
                                    .type_ann
                                    .as_ref()
                                    .map(|ann| extract_ts_type_with_ctx(&ann.type_ann, Some(ctx)))
                                    .unwrap_or(Type::Any);
                                (pname, ty)
                            }
                            ast::TsParamPropParam::Assign(assign) => {
                                let pname = get_pat_name(&assign.left).unwrap_or_default();
                                let ty = extract_param_type_with_ctx(&assign.left, Some(ctx));
                                (pname, ty)
                            }
                        };
                        if !param_name.is_empty() && !declared_field_names.contains(&param_name) {
                            // Assigned fields: the parameter property's store
                            // creates the key (`class_field_assign`).
                            let origin = if ctx.assign_class_fields {
                                crate::ClassFieldOrigin::ConstructorStore
                            } else {
                                crate::ClassFieldOrigin::Definition
                            };
                            param_prop_fields.push(ClassField {
                                byte_offset: ts_prop.span.lo.0,
                                origin,
                                name: param_name,
                                key_expr: None,
                                ty: param_type,
                                init: None,
                                is_private: false,
                                is_readonly: ts_prop.readonly,
                                decorators: lower_decorators(ctx, &ts_prop.decorators),
                            });
                        }
                    }
                }
            }
        }
        if ctx.assign_class_fields {
            fields.extend(param_prop_fields);
        } else {
            fields.splice(0..0, param_prop_fields);
        }
    }

    // Reserve layout facts for constructor `this.xxx = ...` stores (#12327).
    // These entries are not definitions; their keys appear at the actual store.
    // JavaScript classes (e.g., transpiled from TypeScript) often don't have ClassProp
    // declarations; instead they assign to `this` in the constructor body.
    //
    // IMPORTANT: Also exclude fields inherited from parent classes. If the parent already
    // declares `kind` and the subclass writes `this.kind = ...`, the subclass must NOT
    // add `kind` as a new own field. Otherwise, codegen's resolve_class_fields later
    // merges parent and own indices and the subclass's shadow `kind` gets a different
    // offset from the parent's, leaving TWO `kind` slots that disagree at runtime.
    {
        // Collect inherited field names by walking the parent chain via `parent`.
        // Every class lowered before has registered each class's full (own+inherited)
        // field set, so a single lookup on the direct parent yields the complete chain.
        let mut inherited_field_names: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        if let Some(parent_name) = parent {
            if let Some(parent_fields) = ctx.lookup_class_field_names(parent_name) {
                for f in parent_fields {
                    inherited_field_names.insert(f.clone());
                }
            }
        }

        // Issue #665 (sixth pass): collect own + inherited accessor (getter+setter)
        // property names. Real-world packages like rate-limiter-flexible
        // declare a `set points(v)` accessor AND write `this.points = opts.points`
        // from the constructor body. Pre-fix the bare-this scan below
        // mis-categorised `points` as an own data field, allocating an
        // inline slot that surfaced via `Object.keys` and shadowed the
        // accessor when a subclass instance's `.points` was read across
        // modules (the runtime's setter dispatch walks the class vtable
        // chain correctly, but the spurious own-data slot wins lookup).
        let mut accessor_names = runtime_instance_accessor_names(&class.body);
        // Pull in accessor names from the parent chain. The parent's
        // registration stored the own+inherited union, so a single lookup
        // on the direct parent suffices.
        if let Some(parent_name) = parent {
            if let Some(parent_accessors) = ctx.lookup_class_accessor_names(parent_name) {
                accessor_names.extend_from(parent_accessors);
            }
        }

        // Own instance method names. A constructor `this.method = this.method.bind(this)`
        // (zod's `ZodType` ctor self-binds ~20 methods; React class components do the
        // same) is a METHOD OVERRIDE, not a new data field — the assignment creates a
        // runtime own property handled by the method-override dispatch path. Allocating
        // an inline field slot for it makes the codegen field branch shadow the method on
        // every read, so `this.method` reads the uninitialised slot (`undefined`) BEFORE
        // the assignment runs — exactly what made `this.parse.bind(this)` throw "Bind must
        // be called on a function" in zod. Mirrors the accessor exclusion (#665).
        //
        // Instance methods only: a static method is an own property of the
        // class object (ECMA-262 15.7.14 ClassDefinitionEvaluation step 27:
        // static elements are defined on F, instance methods on proto). An
        // instances key space never meets the class objects, so a
        // constructor store `this.value = ..` beside `static value()` is a
        // plain own data field, as without the static.
        let mut method_names: std::collections::HashSet<String> = std::collections::HashSet::new();
        for member in &class.body {
            match member {
                ast::ClassMember::Method(m)
                    if !m.is_static && matches!(m.kind, ast::MethodKind::Method) =>
                {
                    let key = match &m.key {
                        ast::PropName::Ident(i) => i.sym.to_string(),
                        ast::PropName::Str(s) => s.value.as_str().unwrap_or("").to_string(),
                        _ => continue,
                    };
                    method_names.insert(key);
                }
                ast::ClassMember::PrivateMethod(m)
                    if !m.is_static && matches!(m.kind, ast::MethodKind::Method) =>
                {
                    method_names.insert(format!("#{}", m.key.name));
                }
                _ => {}
            }
        }
        // Issue #10487: pull in the parent chain's own+inherited method
        // names too, mirroring the accessor union just above. A subclass
        // constructor's `this.close = …` overriding a PARENT method (not
        // redeclared on this class) must be recognized as a method
        // override, not a new own data field, or the field wins the
        // dynamic-dispatch lookup and instance reads see `undefined`
        // until the assignment statement runs.
        if let Some(parent_name) = parent {
            if let Some(parent_methods) = ctx.lookup_class_method_names(parent_name) {
                for m in parent_methods {
                    method_names.insert(m.clone());
                }
            }
        }

        let declared_field_names: std::collections::HashSet<String> =
            fields.iter().map(|f| f.name.clone()).collect();
        // The constructor's stores in first-store order, branches included
        // (`constructor_store_keys`): the class's reservation order.
        let mut names: Vec<String> = Vec::new();
        for member in &class.body {
            if let ast::ClassMember::Constructor(ctor) = member {
                if let Some(ref body) = ctor.body {
                    constructor_store_keys_of(Some(class), &body.stmts, &mut names);
                }
            }
        }
        for fname in names {
            if !declared_field_names.contains(&fname)
                && !inherited_field_names.contains(&fname)
                && !accessor_names.contains_any(&fname)
                && !method_names.contains(&fname)
            {
                fields.push(ClassField {
                    // No source member: a constructor store reserves it, and
                    // that store carries its own position.
                    byte_offset: 0,
                    origin: crate::ClassFieldOrigin::ConstructorStore,
                    name: fname,
                    key_expr: None,
                    ty: Type::Any,
                    init: None,
                    is_private: false,
                    is_readonly: false,
                    decorators: Vec::new(),
                });
            }
        }
        // Dedup fields: keep first occurrence of each name
        let mut seen = std::collections::HashSet::new();
        fields.retain(|f| seen.insert(f.name.clone()));
        crate::lower_decl::class_field_assign::settle_reservations(ctx, class, fields);

        // Register this class's complete field set (own + inherited) so subclasses that
        // extend it can see the full inheritance chain during their own lowering.
        let mut complete_field_names: Vec<String> = inherited_field_names.into_iter().collect();
        for f in fields.iter() {
            if !complete_field_names.contains(&f.name) {
                complete_field_names.push(f.name.clone());
            }
        }
        ctx.register_class_field_names(name.to_string(), complete_field_names);

        // Issue #665: register own+inherited accessor names so subclasses
        // lowered after this one can also skip them when scanning ctor
        // bodies. `accessor_names` already contains the getter/setter names
        // from the parent-chain lookup above.
        ctx.register_class_accessor_names(name.to_string(), accessor_names);

        // Issue #10487: register this class's complete (own + inherited)
        // method-name set, mirroring the accessor registration just above,
        // so a further subclass lowered after this one sees the full
        // chain in one lookup.
        ctx.register_class_method_names(name.to_string(), method_names.into_iter().collect());
    }
}
