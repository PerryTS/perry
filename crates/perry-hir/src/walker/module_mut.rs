//! Whole-module descent for passes that rewrite code: every place a module
//! holds code of its own, handed out once.

use super::*;

/// One place a module holds code: a function's body, the module body, or an
/// expression outside every body (a field initializer, a computed key, a
/// parameter default, a decorator argument, a heritage expression), which is
/// handed out as a list of one expression statement.
///
/// Closure bodies nested in it belong to it: a pass reaches them from here.
pub struct CodeRoot<'a> {
    pub stmts: &'a mut Vec<Stmt>,
    /// The class whose instance is `this` here. `None` where `this` is
    /// anything else: a class itself in a static member, the surrounding
    /// `this` in a computed key.
    pub instance_class: Option<&'a str>,
    /// The body of an `async function*` / `async *m() {}`, before its lowering
    /// clears the flags. Never set for an expression.
    pub is_async_generator: bool,
}

/// Hand every [`CodeRoot`] of `module` to `f`: functions first, then the
/// module body, then the classes, then global initializers.
///
/// A closure can sit in any expression a module evaluates, so a pass over
/// function bodies has to reach all of these places. The patterns below name
/// every field of the nodes they open: a new field does not compile until it
/// is listed here, as code or as none.
pub fn module_for_each_code_root_mut(module: &mut Module, f: &mut impl FnMut(CodeRoot<'_>)) {
    let f: &mut dyn FnMut(CodeRoot<'_>) = f;
    let Module {
        functions,
        init,
        classes,
        globals,
        native_class_image: _,
        native_module_facts: _,
        native_mode: _,
        browser_code_type: _,
        native_script_completion_local: _,
        native_function_sources: _,
        native_function_kinds: _,
        name: _,
        class_family_syntax: _,
        imports: _,
        exports: _,
        interfaces: _,
        type_aliases: _,
        enums: _,
        script_global_functions: _,
        references_global_this: _,
        annexb_global_undefined_names: _,
        init_is_strict: _,
        classic_for_lexical_bindings: _,
        module_lexical_ids: _,
        exported_native_instances: _,
        exported_func_return_native_instances: _,
        exported_objects: _,
        exported_functions: _,
        widgets: _,
        tools: _,
        uses_fetch: _,
        uses_webassembly: _,
        extern_funcs: _,
        init_was_unrolled: _,
        has_top_level_await: _,
        byte_offset: _,
        async_init_function: _,
        init_kind: _,
        async_step_closures: _,
        closure_display_names: _,
        class_display_names: _,
        non_constructor_funcs: _,
        closure_source_text: _,
        class_source_text: _,
        async_generator_funcs: _,
        local_source_spans: _,
        mixed_class_locals: _,
        gen_param_prologue_len: _,
        requested_modules: _,
        locally_redeclared_imports: _,
        type_exports: _,
        type_augmentations: _,
        imported_globals: _,
    } = module;
    for func in functions {
        function(func, None, f);
    }
    f(CodeRoot {
        stmts: init,
        instance_class: None,
        is_async_generator: false,
    });
    for c in classes {
        class(c, f);
    }
    for Global {
        init,
        id: _,
        name: _,
        ty: _,
        mutable: _,
    } in globals
    {
        exprs(init, None, f);
    }
}

fn class(class: &mut Class, f: &mut dyn FnMut(CodeRoot<'_>)) {
    let Class {
        name,
        extends_expr,
        fields,
        constructor,
        methods,
        getters,
        setters,
        static_accessor_fn_ids,
        static_fields,
        static_methods,
        computed_members,
        decorators: class_decorators,
        id: _,
        type_params: _,
        extends: _,
        extends_name: _,
        native_extends: _,
        heritage_lexically_shadowed: _,
        static_accessor_names: _,
        is_exported: _,
        aliases: _,
        is_nested: _,
        decl_stmt: _,
        alloc_width_hint: _,
        specialized_from: _,
    } = class;
    let instance = Some(name.as_str());
    exprs(extends_expr.as_deref_mut(), None, f);
    decorators(class_decorators, f);
    for func in constructor.iter_mut().chain(methods) {
        function(func, instance, f);
    }
    for func in static_methods {
        function(func, None, f);
    }
    // Getters and setters list the static accessors too.
    for (_, func) in getters.iter_mut().chain(setters) {
        let this = instance.filter(|_| !static_accessor_fn_ids.contains(&func.id));
        function(func, this, f);
    }
    for ClassComputedMember {
        key_expr,
        function: func,
        is_static,
        kind: _,
        source_order: _,
        names_declaration: _,
    } in computed_members
    {
        exprs(Some(key_expr), None, f);
        function(func, instance.filter(|_| !*is_static), f);
    }
    let fields = fields.iter_mut().map(|field| (field, instance));
    let static_fields = static_fields.iter_mut().map(|field| (field, None));
    for (field, this) in fields.chain(static_fields) {
        let ClassField {
            key_expr,
            init,
            decorators: field_decorators,
            origin: _,
            name: _,
            ty: _,
            is_private: _,
            is_readonly: _,
            byte_offset: _,
        } = field;
        decorators(field_decorators, f);
        exprs(key_expr, None, f);
        exprs(init, this, f);
    }
}

fn function(func: &mut Function, instance_class: Option<&str>, f: &mut dyn FnMut(CodeRoot<'_>)) {
    let Function {
        params,
        body,
        is_async,
        is_generator,
        decorators: function_decorators,
        id: _,
        byte_offset: _,
        name: _,
        type_params: _,
        return_type: _,
        is_strict: _,
        construct_only: _,
        is_exported: _,
        captures: _,
        was_plain_async: _,
        was_unrolled: _,
    } = func;
    decorators(function_decorators, f);
    for Param {
        default,
        decorators: param_decorators,
        id: _,
        name: _,
        ty: _,
        is_rest: _,
        optional: _,
        arguments_object: _,
        byte_offset: _,
    } in params
    {
        decorators(param_decorators, f);
        exprs(default, instance_class, f);
    }
    f(CodeRoot {
        stmts: body,
        instance_class,
        is_async_generator: *is_async && *is_generator,
    });
}

fn decorators(decorators: &mut [Decorator], f: &mut dyn FnMut(CodeRoot<'_>)) {
    for Decorator {
        args,
        name: _,
        is_factory: _,
        is_reflect_metadata: _,
        byte_offset: _,
    } in decorators
    {
        exprs(args, None, f);
    }
}

fn exprs<'e>(
    exprs: impl IntoIterator<Item = &'e mut Expr>,
    instance_class: Option<&str>,
    f: &mut dyn FnMut(CodeRoot<'_>),
) {
    for expr in exprs {
        let mut stmts = vec![Stmt::Expr(std::mem::replace(expr, Expr::Undefined))];
        f(CodeRoot {
            stmts: &mut stmts,
            instance_class,
            is_async_generator: false,
        });
        match (stmts.pop(), stmts.is_empty()) {
            (Some(Stmt::Expr(rewritten)), true) => *expr = rewritten,
            _ => unreachable!("a pass put statements where only an expression can stand"),
        }
    }
}

#[cfg(test)]
#[path = "module_mut_tests.rs"]
mod tests;
