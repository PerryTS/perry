//! Unit tests for `LoweringContext` registration and lookup helpers.
//!
//! Extracted from the inline `#[cfg(test)] mod tests { ... }` block at
//! the bottom of `lower/mod.rs` so the entry-point file stays under the
//! 2,000-LOC soft cap. Test bodies are unchanged — only the indentation
//! and the surrounding `mod tests` wrapper were stripped.

#![cfg(test)]

use super::*;
use crate::ir::{EnumValue, Expr, ImportSpecifier, Stmt};
use crate::types::{Type, TypeParam};

fn make_ctx() -> LoweringContext {
    LoweringContext::new("test.ts")
}

#[test]
fn import_defer_preserves_static_phase() {
    let parsed = perry_parser::parse_typescript(
        "import defer * as lazy from './lazy.js'; import * as eager from './eager.js';",
        "defer-phase.ts",
    )
    .expect("source parses");
    let hir = super::lower_module(&parsed, "defer-phase", "defer-phase.ts").expect("source lowers");
    assert!(hir.imports[0].is_deferred);
    assert!(!hir.imports[1].is_deferred);
    let mut evaluation_phase = hir.clone();
    evaluation_phase.imports[0].is_deferred = false;
    assert_ne!(
        crate::stable_hash::hash_module(&hir),
        crate::stable_hash::hash_module(&evaluation_phase)
    );
}

#[test]
fn import_defer_preserves_dynamic_phase() {
    let parsed = perry_parser::parse_typescript(
        "const lazy = import.defer('./lazy.js'); const eager = import('./eager.js');",
        "dynamic-defer-phase.ts",
    )
    .expect("source parses");
    let hir = super::lower_module(&parsed, "dynamic-defer-phase", "dynamic-defer-phase.ts")
        .expect("source lowers");
    let mut phases = Vec::new();
    fn collect_phases(expr: &Expr, phases: &mut Vec<bool>) {
        if let Expr::DynamicImport { deferred, .. } = expr {
            phases.push(*deferred);
        }
        crate::walker::walk_expr_children(expr, &mut |child| collect_phases(child, phases));
    }
    for stmt in &hir.init {
        crate::walker::stmt_any_expr(stmt, &mut |expr| {
            collect_phases(expr, &mut phases);
            false
        });
    }
    assert_eq!(phases, vec![true, false]);
    assert_eq!(format!("{:?}", hir.init), format!("{:?}", hir.clone().init));
}

#[test]
fn a_computed_instance_field_key_is_not_a_constructor_capture() {
    let source = r#"
        function make() {
            const items = Symbol("items");
            const payload = { ok: true };
            class Base {
                [items] = [];
                getPayload() { return payload; }
            }
            return Base;
        }
    "#;
    let module =
        perry_parser::parse_typescript(source, "computed-field-key.ts").expect("source parses");
    let hir = super::lower_module(&module, "computed-field-key", "computed-field-key.ts")
        .expect("source lowers");
    let class = hir
        .classes
        .iter()
        .find(|class| class.name == "Base")
        .expect("nested class is lowered");

    assert_eq!(
        class
            .fields
            .iter()
            .filter(|field| field.origin.is_capture())
            .count(),
        1,
        "the method value is captured, but the definition-time key is not"
    );
    assert!(class.fields[0].key_expr.is_some());
    assert!(
        class.constructor.is_some(),
        "the unrelated method capture keeps a synthesized constructor"
    );
}

#[test]
fn a_lexical_fetch_result_is_not_registered_as_a_native_response() {
    let source = r#"
        function fetch(_url: string) {
            return Promise.resolve({ text() { return "userland"; } });
        }
        async function run() {
            const response = await fetch("http://localhost/");
            return response.text();
        }
    "#;
    let module = perry_parser::parse_typescript(source, "fetch-shadow.ts").expect("source parses");
    let hir =
        super::lower_module(&module, "fetch-shadow", "fetch-shadow.ts").expect("source lowers");
    let dump = format!("{hir:?}");
    assert!(
        !dump.contains("NativeMethodCall { module: \"fetch\", class_name: Some(\"Response\")"),
        "a lexical fetch function must keep userland Response dispatch: {dump}"
    );
}

#[test]
fn an_imported_fetch_result_keeps_userland_method_dispatch() {
    let source = r#"
        import { fetch } from "./registry-fetch";
        async function run() {
            const response = await fetch("http://localhost/");
            return response.json();
        }
    "#;
    let module =
        perry_parser::parse_typescript(source, "imported-fetch.ts").expect("source parses");
    let mut hir =
        super::lower_module(&module, "imported-fetch", "imported-fetch.ts").expect("source lowers");
    crate::ir::clear_current_module_source();
    crate::js_transform::fix_local_native_instances(&mut hir);
    let dump = format!("{hir:?}");
    assert!(
        !dump.contains("NativeMethodCall { module: \"fetch\", class_name: Some(\"Response\")"),
        "an imported fetch function must keep userland Response dispatch: {dump}"
    );
}

mod buffer_static_values;
mod class_decl_self_binding;
mod fresh_class_extends_renamed;
mod instanceof_rhs;
mod literal_shape;
mod object_method_identity;
mod typed_array_from_map_fn;

#[test]
fn static_source_import_is_visible_before_its_declaration() {
    let source = r#"
        export const node = LayerNode.make(42);
        import { LayerNode } from "./layer-node";
    "#;
    let module =
        perry_parser::parse_typescript(source, "forward-import.ts").expect("source parses");
    let hir =
        super::lower_module(&module, "forward-import", "forward-import.ts").expect("source lowers");
    let dump = format!("{hir:?}");
    assert!(
        !dump.contains("js_global_get_or_throw_unresolved"),
        "the hoisted import was lowered as an unresolved global: {dump}"
    );
    assert!(
        hir.imports.iter().any(|import| import.specifiers.iter().any(
            |specifier| matches!(specifier, ImportSpecifier::Named { local, .. } if local == "LayerNode")
        )),
        "the later import declaration must still be emitted: {dump}"
    );
}

#[test]
fn property_values_call_is_not_assumed_to_be_an_array_iterator() {
    let source = r#"
        const backing = new Map<string, number>([["a", 1], ["b", 2]]);
        const manifest = {
            Latest: Object.freeze({
                values: () => backing.values(),
                [Symbol.iterator]: () => backing[Symbol.iterator](),
            }),
        };
        const schemas = manifest.Latest.values()
            .flatMap((value) => value === 1 ? [] : [value, value * 10])
            .toArray();
        console.log([...schemas]);
    "#;
    let module =
        perry_parser::parse_typescript(source, "readonly-map-facade.ts").expect("source parses");
    let hir = super::lower_module(&module, "readonly-map-facade", "readonly-map-facade.ts")
        .expect("source lowers");
    let dump = format!("{hir:?}");
    assert!(
        !dump.contains("ArrayValues"),
        "a property receiver with its own values() method is not proven to be an Array: {dump}"
    );
    assert!(
        !dump.contains("ArrayFlatMap"),
        "flatMap() on the returned iterator must stay on dynamic iterator-helper dispatch: {dump}"
    );
}

#[test]
fn all_type_named_specifiers_are_runtime_erased_but_not_whole_type_only() {
    let source = r#"
        import { type RpcShape, type RpcEvent } from "./worker";
    "#;
    let module = perry_parser::parse_typescript(source, "main.ts").expect("source parses");
    let hir = super::lower_module(&module, "main", "main.ts").expect("source lowers");
    let import = hir.imports.first().expect("lowered import");
    assert!(!import.type_only, "the source remains metadata-collectible");
    assert!(
        import.runtime_erased,
        "all per-specifier type bindings create no runtime init edge"
    );

    let mixed = r#"
        import { type RpcShape, createClient } from "./worker";
    "#;
    let module = perry_parser::parse_typescript(mixed, "mixed.ts").expect("source parses");
    let hir = super::lower_module(&module, "mixed", "mixed.ts").expect("source lowers");
    assert!(
        !hir.imports[0].runtime_erased,
        "a mixed declaration keeps its runtime value edge"
    );
}

#[test]
fn test_lower_define_and_lookup_local() {
    let mut ctx = make_ctx();
    let id = ctx.define_local("x".to_string(), Type::Number);
    assert_eq!(ctx.lookup_local("x"), Some(id));
    assert_eq!(ctx.lookup_local("y"), None);
    // Verify the type is stored correctly
    assert_eq!(ctx.lookup_local_type("x"), Some(&Type::Number));
}

#[test]
fn array_inference_is_revoked_after_plain_object_assignment() {
    let source = r#"
        var value = [1];
        value.unshift(0);
        value = { 0: 1 };
        value.unshift(0);
    "#;
    let module =
        perry_parser::parse_typescript(source, "array-reassign.js").expect("source parses");
    let hir =
        super::lower_module(&module, "array-reassign", "array-reassign.js").expect("source lowers");
    let value_type = hir.init.iter().find_map(|stmt| match stmt {
        Stmt::Let { name, ty, .. } if name == "value" => Some(ty),
        _ => None,
    });
    assert_eq!(value_type, Some(&Type::Any));

    let dump = format!("{hir:?}");
    assert_eq!(
        dump.matches("ArrayUnshift").count(),
        1,
        "only the call before the object reassignment may stay specialized: {dump}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
/// Each star of a node module makes the compiler link that module.
#[test]
fn a_type_only_star_of_a_node_module_exports_nothing() {
    let stars = |source: &str| {
        let module = perry_parser::parse_typescript(source, "star.ts").expect("source parses");
        let hir = super::lower_module(&module, "star", "star.ts").expect("source lowers");
        hir.exports.len()
    };
    assert_eq!(stars("export type * from 'node:http';"), 0);
    assert_eq!(stars("export type * from 'fs';"), 0);
    assert_eq!(stars("export * from 'node:http'; export * from 'fs';"), 2);
}

#[test]
fn array_iterator_helper_chain_is_not_lowered_as_array_map() {
    let source = "const helper = [1, 2].values().map((x) => x * 2);";
    let module =
        perry_parser::parse_typescript(source, "iterator-helper-map.ts").expect("source parses");
    let hir = super::lower_module(&module, "iterator-helper-map", "iterator-helper-map.ts")
        .expect("source lowers");
    let dump = format!("{hir:#?}");

    assert!(
        dump.contains("ArrayValues"),
        "the Array iterator producer must remain in the lowered chain: {dump}"
    );
    assert!(
        !dump.contains("ArrayMap"),
        "an iterator's `.map()` must use dynamic helper dispatch, not Array.prototype.map: {dump}"
    );
}

#[test]
fn local_declaration_span_survives_ast_to_hir_lowering() {
    let source = "function build() {\n  const boxed = makeValue();\n  return boxed;\n}\n";
    let module = perry_parser::parse_typescript(source, "span.ts").expect("source parses");
    let hir = super::lower_module(&module, "span.ts", "span.ts").expect("source lowers");
    let function = hir
        .functions
        .iter()
        .find(|function| function.name == "build")
        .expect("function is lowered");
    let local_id = function
        .body
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let { id, name, .. } if name == "boxed" => Some(*id),
            _ => None,
        })
        .expect("boxed local is lowered");
    let span = hir
        .local_source_spans
        .get(&local_id)
        .expect("boxed local retains its declaration span");
    let start = source.find("boxed").expect("binding occurs") as u32 + 1;
    assert_eq!(span.start, start);
    assert_eq!(span.end, start + "boxed".len() as u32);
}

#[test]
fn source_spans_cover_export_loop_catch_and_method_bindings() {
    let source = r#"export const exportedBox = {};
function build(paramBox: unknown) {
  for (let loopBox = 0; loopBox < 1; loopBox++) {}
  try { throw 1; } catch (caughtBox) {}
  const objBox = { method(methodBox: unknown) { return methodBox; } };
  return paramBox;
}
"#;
    let module = perry_parser::parse_typescript(source, "span-kinds.ts").expect("source parses");
    let hir =
        super::lower_module(&module, "span-kinds.ts", "span-kinds.ts").expect("source lowers");
    let starts: std::collections::HashSet<u32> = hir
        .local_source_spans
        .values()
        .map(|span| span.start)
        .collect();

    for name in [
        "exportedBox",
        "paramBox",
        "loopBox",
        "caughtBox",
        "objBox",
        "methodBox",
    ] {
        let expected = source.find(name).expect("binding occurs") as u32 + 1;
        assert!(
            starts.contains(&expected),
            "missing declaration span for {name} at {expected}: {starts:?}"
        );
    }
}

/// Every object-literal path takes a method as a dynamic-`this` value. A
/// literal with a computed key, an accessor or a spread (Effect's prototype
/// literals) must not bind its `this`-reading methods through
/// `js_object_set_method_by_name` / `js_object_set_property_key_method`,
/// which patch a reserved `this` capture with the literal.
#[test]
fn literal_methods_read_their_call_receiver_on_every_path() {
    let source = r#"
const sym = Symbol("s");
const base = { kind: "b" };
const computed = { [sym]() { return this; }, read() { return this.v; } };
const accessor = { get g() { return 1; }, read() { return this.v; } };
const spread = { ...base, read() { return this.v; } };
"#;
    let module = perry_parser::parse_typescript(source, "literal-this.ts").expect("source parses");
    let hir =
        super::lower_module(&module, "literal-this", "literal-this.ts").expect("source lowers");
    let text = format!("{:#?}", hir.init);
    for patch in [
        "js_object_set_method_by_name",
        "js_object_set_property_key_method",
        "js_object_set_symbol_method",
    ] {
        assert!(
            !text.contains(patch),
            "a literal method must not be patched with its literal ({patch}): {text}"
        );
    }
    assert!(
        text.matches("captures_this: false").count() >= 4,
        "the four `this`-reading methods must be dynamic-`this` closures: {text}"
    );
    assert!(
        !text.contains("captures_this: true"),
        "no literal method may capture `this`: {text}"
    );
}

#[test]
fn static_method_literals_skip_the_builder_iife_but_home_objects_fail_closed() {
    let source = r#"
const outer = 4;
const fast = {
  plain: 1,
  captured(x: number) { return outer + x; },
  dynamicThis(x: number) { return this.plain + x; },
};
const withSuper = { read() { return super.value; } };
const key = "computed";
const computed = { [key]() { return 1; } };
"#;
    let module = perry_parser::parse_typescript(source, "method-object.ts").expect("source parses");
    let hir =
        super::lower_module(&module, "method-object", "method-object.ts").expect("source lowers");

    let local_init = |name: &str| {
        hir.init
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::Let {
                    name: local_name,
                    init: Some(init),
                    ..
                } if local_name == name => Some(init),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing init for {name}"))
    };

    // A static-key, super-free method literal is a closed-shape RECORD: it
    // lowers to the anonymous-shape class allocation (fixed-slot reads, no
    // builder IIFE), with each method carried as a dynamic-`this` closure
    // argument — the function-expression spelling's semantics — so no
    // post-construction `this` patch exists to get wrong.
    let Expr::New {
        class_name, args, ..
    } = local_init("fast")
    else {
        panic!(
            "static method literal should be a closed-shape record allocation: {:#?}",
            hir.init
        );
    };
    assert!(
        class_name.starts_with("__AnonShape_"),
        "record class expected, got {class_name}"
    );
    let record = hir
        .classes
        .iter()
        .find(|class| &class.name == class_name)
        .unwrap_or_else(|| panic!("record class {class_name} must be synthesized"));
    assert_eq!(
        record
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>(),
        ["plain", "captured", "dynamicThis"],
        "field order must follow source order"
    );
    assert_eq!(args.len(), 3);
    assert!(matches!(
        &args[2],
        Expr::Closure {
            captures_this: false,
            enclosing_class: None,
            ..
        }
    ));

    for name in ["withSuper", "computed"] {
        assert!(
            matches!(
                local_init(name),
                Expr::Call { callee, .. }
                    if matches!(
                        callee.as_ref(),
                        Expr::Closure { params, .. }
                            if params.first().is_some_and(|param| param.name == "__perry_obj_iife")
                    )
            ),
            "{name} must retain the source-ordered home-object IIFE"
        );
    }
}

#[test]
fn exported_static_method_literals_keep_a_stable_shape_seed() {
    let source = r#"
export const named = {
  value: 1,
  read() { return this.value; },
};
export default {
  value: 2,
  read() { return this.value; },
};
"#;
    let module =
        perry_parser::parse_typescript(source, "exported-method-object.ts").expect("source parses");
    let hir = super::lower_module(
        &module,
        "exported-method-object",
        "exported-method-object.ts",
    )
    .expect("source lowers");

    for name in ["named", "default"] {
        let init = hir
            .init
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::Let {
                    name: local_name,
                    init: Some(init),
                    ..
                } if local_name == name => Some(init),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing init for {name}"));
        let Expr::Call { callee, args, .. } = init else {
            panic!("exported method object must retain its seeded IIFE: {init:#?}");
        };
        assert!(matches!(
            callee.as_ref(),
            Expr::Closure { params, .. }
                if params.first().is_some_and(|param| param.name == "__perry_obj_iife")
        ));
        assert!(matches!(
            args.as_slice(),
            [Expr::New { class_name, .. }] if class_name.starts_with("__AnonShape_")
        ));
    }
}

#[test]
fn test_lower_function_registration() {
    let mut ctx = make_ctx();
    let func_id = ctx.fresh_func();
    ctx.register_func("myFunc".to_string(), func_id);

    assert_eq!(ctx.lookup_func("myFunc"), Some(func_id));
    assert_eq!(ctx.lookup_func("nonExistent"), None);
    // Reverse lookup by id
    assert_eq!(ctx.lookup_func_name(func_id), Some("myFunc"));
}

#[test]
fn test_lower_class_registration() {
    let mut ctx = make_ctx();
    let class_id = ctx.fresh_class("A");
    ctx.register_class("MyClass".to_string(), class_id);

    assert_eq!(ctx.lookup_class("MyClass"), Some(class_id));
    assert_eq!(ctx.lookup_class("Missing"), None);
}

#[test]
fn test_lower_local_shadowing() {
    let mut ctx = make_ctx();
    let id1 = ctx.define_local("x".to_string(), Type::Number);
    let id2 = ctx.define_local("x".to_string(), Type::String);

    // lookup_local uses .rev() so the latest definition wins
    assert_eq!(ctx.lookup_local("x"), Some(id2));
    assert_ne!(id1, id2);

    // The shadowed type should be String (the latest)
    assert_eq!(ctx.lookup_local_type("x"), Some(&Type::String));

    // Both entries still exist in the vec
    assert_eq!(ctx.locals.len(), 2);
}

#[test]
fn test_lower_function_shadowing() {
    let mut ctx = make_ctx();
    let id1 = ctx.fresh_func();
    let id2 = ctx.fresh_func();
    ctx.register_func("f".to_string(), id1);
    ctx.register_func("f".to_string(), id2);

    // lookup_func uses .rev() so the latest definition wins
    assert_eq!(ctx.lookup_func("f"), Some(id2));
}

#[test]
fn test_lower_imported_function_registration() {
    let mut ctx = make_ctx();
    ctx.register_imported_func("myRead".to_string(), "readFileSync".to_string());

    assert_eq!(ctx.lookup_imported_func("myRead"), Some("readFileSync"));
    assert_eq!(ctx.lookup_imported_func("unknown"), None);
}

#[test]
fn test_lower_builtin_module_alias() {
    let mut ctx = make_ctx();
    ctx.register_builtin_module_alias("myFs".to_string(), "fs".to_string());

    assert_eq!(ctx.lookup_builtin_module_alias("myFs"), Some("fs"));
    assert_eq!(ctx.lookup_builtin_module_alias("nope"), None);
}

#[test]
fn test_lower_enum_registration_and_member_lookup() {
    let mut ctx = make_ctx();
    let enum_id = ctx.fresh_enum();
    ctx.define_enum(
        "Color".to_string(),
        enum_id,
        vec![
            ("Red".to_string(), EnumValue::Number(0.0)),
            ("Green".to_string(), EnumValue::Number(1.0)),
            ("Blue".to_string(), EnumValue::Number(2.0)),
        ],
    );

    let (looked_up_id, members) = ctx.lookup_enum("Color").unwrap();
    assert_eq!(looked_up_id, enum_id);
    assert_eq!(members.len(), 3);

    assert!(matches!(
        ctx.lookup_enum_member("Color", "Red"),
        Some(EnumValue::Number(0.0))
    ));
    assert!(ctx.lookup_enum_member("Color", "Yellow").is_none());
    assert!(ctx.lookup_enum("Missing").is_none());
}

#[test]
fn test_lower_class_statics() {
    let mut ctx = make_ctx();
    ctx.register_class_statics(
        "MyClass".to_string(),
        vec!["count".to_string()],
        vec!["create".to_string()],
    );

    assert!(ctx.has_static_field("MyClass", "count"));
    assert!(!ctx.has_static_field("MyClass", "missing"));
    assert!(ctx.has_static_method("MyClass", "create"));
    assert!(!ctx.has_static_method("MyClass", "missing"));
    assert!(!ctx.has_static_field("Other", "count"));
}

#[test]
fn test_lower_native_module_registration() {
    let mut ctx = make_ctx();
    // Namespace import: import * as fs from "fs"
    ctx.register_native_module("fs".to_string(), "fs".to_string(), None);
    // Named import: import { v4 as uuid } from "uuid"
    ctx.register_native_module(
        "uuid".to_string(),
        "uuid".to_string(),
        Some("v4".to_string()),
    );

    let (module, method) = ctx.lookup_native_module("fs").unwrap();
    assert_eq!(module, "fs");
    assert_eq!(method, None);

    let (module, method) = ctx.lookup_native_module("uuid").unwrap();
    assert_eq!(module, "uuid");
    assert_eq!(method, Some("v4"));

    assert!(ctx.lookup_native_module("missing").is_none());
}

#[test]
fn test_native_module_binding_value_named_import() {
    // #5242: a named builtin import (`import { relative } from 'path'`) used
    // as a value (e.g. an object-literal shorthand `{ relative }`) must resolve
    // to the snapshot-backed builtin export — `path.relative` — not be dropped
    // to undefined or conflated with the mutable default namespace property.
    let mut ctx = make_ctx();
    ctx.register_native_module(
        "relative".to_string(),
        "path".to_string(),
        Some("relative".to_string()),
    );
    let value = super::lower_expr::native_module_binding_value(&ctx, "relative", 0);
    assert!(matches!(
        value,
        crate::ir::Expr::Call { callee, args, .. }
            if matches!(
                callee.as_ref(),
                crate::ir::Expr::ExternFuncRef { name, .. }
                    if name == "js_native_module_named_esm_export_value"
            )
            && matches!(
                args.as_slice(),
                [crate::ir::Expr::String(module), crate::ir::Expr::String(property)]
                    if module == "path" && property == "relative"
            )
    ));
}

#[test]
fn new_named_native_function_routes_through_runtime_constructor_check() {
    let source = r#"
import { toNamespacedPath } from "node:path";
new toNamespacedPath();
"#;
    let module = perry_parser::parse_typescript(source, "native-new.ts").expect("source parses");
    let hir = super::lower_module(&module, "native-new", "native-new.ts").expect("source lowers");
    assert!(
        hir.init.iter().any(|stmt| matches!(
            stmt,
            Stmt::Expr(crate::ir::Expr::NewDynamic { callee, .. })
                if matches!(
                    callee.as_ref(),
                    crate::ir::Expr::PropertyGet { object, property, .. }
                        if property == "toNamespacedPath"
                            && matches!(
                                object.as_ref(),
                                crate::ir::Expr::NativeModuleRef(module) if module == "path"
                            )
                )
        )),
        "new over a named native function must construct its runtime export value: {:#?}",
        hir.init
    );
}

#[test]
fn test_native_module_binding_value_os_eol() {
    // `import { EOL } from 'os'` resolves to the OsEOL intrinsic value, whether
    // used directly or as a shorthand property.
    let mut ctx = make_ctx();
    ctx.register_native_module("EOL".to_string(), "os".to_string(), Some("EOL".to_string()));
    let value = super::lower_expr::native_module_binding_value(&ctx, "EOL", 0);
    assert!(matches!(value, crate::ir::Expr::OsEOL));
}

#[test]
fn test_native_module_binding_value_namespace() {
    // A namespace import of a non-CJS-style native module (method_name None)
    // resolves to a bare NativeModuleRef — the value used as a shorthand
    // property must match what the bare identifier reference produces.
    let mut ctx = make_ctx();
    ctx.register_native_module("crypto".to_string(), "crypto".to_string(), None);
    let value = super::lower_expr::native_module_binding_value(&ctx, "crypto", 0);
    assert!(matches!(value, crate::ir::Expr::NativeModuleRef(ref m) if m == "crypto"));
}

#[test]
fn native_perf_hooks_namespace_default_reaches_runtime_lookup() {
    let source = r#"
import * as hooks from "node:perf_hooks";
export function perfHooksDefault() {
  return hooks.default;
}
"#;
    let module =
        perry_parser::parse_typescript(source, "perf-hooks-default.ts").expect("source parses");
    let hir = super::lower_module(&module, "perf-hooks-default", "perf-hooks-default.ts")
        .expect("source lowers");
    let function = hir
        .functions
        .iter()
        .find(|function| function.name == "perfHooksDefault")
        .expect("exported function is lowered");

    assert!(matches!(
        function.body.as_slice(),
        [Stmt::Return(Some(crate::ir::Expr::PropertyGet {
            object,
            property,
            ..
        }), _)] if property == "default"
            && matches!(object.as_ref(), crate::ir::Expr::NativeModuleRef(module) if module == "perf_hooks")
    ));
}

#[test]
fn native_perf_hooks_default_import_reads_cjs_namespace() {
    let source = r#"
import hooks from "node:perf_hooks";
export function perfHooksDefaultImport() {
  return hooks;
}
"#;
    let module = perry_parser::parse_typescript(source, "perf-hooks-default-import.ts")
        .expect("source parses");
    let hir = super::lower_module(
        &module,
        "perf-hooks-default-import",
        "perf-hooks-default-import.ts",
    )
    .expect("source lowers");
    let function = hir
        .functions
        .iter()
        .find(|function| function.name == "perfHooksDefaultImport")
        .expect("exported function is lowered");

    assert!(matches!(
        function.body.as_slice(),
        [Stmt::Return(Some(crate::ir::Expr::PropertyGet {
            object,
            property,
            ..
        }), _)] if property == "default"
            && matches!(object.as_ref(), crate::ir::Expr::NativeModuleRef(module) if module == "perf_hooks")
    ));
}

#[test]
fn test_lower_type_param_scoping() {
    let mut ctx = make_ctx();
    assert!(!ctx.is_type_param("T"));

    ctx.enter_type_param_scope(&[TypeParam {
        name: "T".to_string(),
        constraint: None,
        default: None,
    }]);
    assert!(ctx.is_type_param("T"));
    assert!(!ctx.is_type_param("U"));

    // Nested scope
    ctx.enter_type_param_scope(&[TypeParam {
        name: "U".to_string(),
        constraint: None,
        default: None,
    }]);
    assert!(ctx.is_type_param("T")); // outer scope still visible
    assert!(ctx.is_type_param("U"));

    ctx.exit_type_param_scope();
    assert!(ctx.is_type_param("T"));
    assert!(!ctx.is_type_param("U")); // inner scope gone

    ctx.exit_type_param_scope();
    assert!(!ctx.is_type_param("T")); // all scopes gone
}

#[test]
fn test_lower_fresh_ids_increment() {
    let mut ctx = make_ctx();
    assert_eq!(ctx.fresh_local(), 0);
    assert_eq!(ctx.fresh_local(), 1);
    assert_eq!(ctx.fresh_local(), 2);

    assert_eq!(ctx.fresh_func(), 0);
    assert_eq!(ctx.fresh_func(), 1);

    // Classes start at 1 (default for new())
    assert_eq!(ctx.fresh_class("A"), 1);
    assert_eq!(ctx.fresh_class("A"), 2);
}

/// Run `f` on a thread with the same large (128 MB) stack the real compiler
/// uses for its collect/lower walk (`perry-main`, see `crates/perry/src/
/// main.rs`). The default cargo-test harness thread is only ~2 MB, which is
/// far too small to parse or lower the multi-thousand-node chains these
/// `#5259` tests build — without this, parsing/lowering them would overflow
/// the *test* stack before the depth guard ever fires.
fn run_with_large_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new()
        .stack_size(128 * 1024 * 1024)
        .spawn(f)
        .expect("spawn large-stack thread")
        .join()
        .expect("test body panicked");
}

/// #5259: deeply-nested expression chains must surface a diagnostic instead
/// of overflowing the native stack and SIGABRT-ing the whole process. Each
/// shape (binary `1+1+...`, member `o.a.a....`, logical `a||a||...`) recurses
/// once per node in `lower_expr`; past `MAX_EXPR_CHAIN_LOWER_DEPTH` lowering
/// bails with a "nested too deeply" error rather than recursing further.
fn assert_too_deep(source: String) {
    run_with_large_stack(move || {
        let module =
            perry_parser::parse_typescript(&source, "deep.ts").expect("source should parse fine");
        let err = super::lower_module(&module, "deep", "deep.ts")
            .expect_err("deeply-nested expression must be rejected, not lowered");
        let msg = format!("{err}");
        assert!(
            msg.contains("nested too deeply"),
            "expected a depth diagnostic, got: {msg}"
        );
    });
}

#[test]
fn test_lower_rejects_deep_binary_chain() {
    let n = (super::lower_expr::MAX_EXPR_CHAIN_LOWER_DEPTH as usize) + 2;
    let chain: Vec<&str> = vec!["1"; n];
    assert_too_deep(format!("var x = {};\n", chain.join("+")));
}

#[test]
fn test_lower_rejects_deep_member_chain() {
    let n = (super::lower_expr::MAX_EXPR_CHAIN_LOWER_DEPTH as usize) + 1;
    assert_too_deep(format!("var o = {{}};\nvar x = o{};\n", ".a".repeat(n)));
}

#[test]
fn test_lower_rejects_deep_logical_chain() {
    let n = (super::lower_expr::MAX_EXPR_CHAIN_LOWER_DEPTH as usize) + 2;
    let chain: Vec<&str> = vec!["a"; n];
    assert_too_deep(format!("var a = 0;\nvar x = {};\n", chain.join("||")));
}

/// #5271: the perf index over `native_instances` must reproduce the old
/// reverse-scan semantics exactly — innermost (last-registered) binding wins,
/// and `truncate_native_instances` re-exposes the outer binding when the inner
/// scope pops. Mirrors the `lookup_native_instance` last-match-wins rule.
#[test]
fn test_native_instance_index_shadowing_and_truncation() {
    let mut ctx = make_ctx();
    // Outer binding `e` -> net/Socket.
    ctx.register_native_instance("e".to_string(), "net".to_string(), "Socket".to_string());
    assert_eq!(ctx.lookup_native_instance("e"), Some(("net", "Socket")));

    // Enter an inner scope: shadow `e` with a different native type.
    let mark = ctx.native_instances.len();
    ctx.register_native_instance(
        "e".to_string(),
        "stream".to_string(),
        "Readable".to_string(),
    );
    // Inner (last) binding wins.
    assert_eq!(
        ctx.lookup_native_instance("e"),
        Some(("stream", "Readable"))
    );

    // Pop the inner scope: the outer binding must be restored.
    ctx.truncate_native_instances(mark);
    assert_eq!(ctx.lookup_native_instance("e"), Some(("net", "Socket")));

    // Pop the outer binding too: no entry remains.
    ctx.truncate_native_instances(0);
    assert!(ctx.lookup_native_instance("e").is_none());
}

/// A tag is the binding's, not the name's: a homonym reads none, whether it is
/// declared after the scope of the tagged one or inside it.
#[test]
fn test_native_instance_tag_belongs_to_its_binding() {
    let mut ctx = make_ctx();
    let block = ctx.push_block_scope();
    let tags = ctx.native_instances.len();
    ctx.register_native_instance("s".to_string(), "net".to_string(), "Socket".to_string());
    let socket = ctx.define_local("s".to_string(), Type::Any);
    ctx.bind_native_instance_tags(tags, "s", socket);
    assert_eq!(ctx.lookup_native_instance("s"), Some(("net", "Socket")));

    let head = ctx.push_block_scope();
    ctx.define_local("s".to_string(), Type::Any);
    assert_eq!(ctx.lookup_native_instance("s"), None);
    ctx.pop_block_scope(head);
    assert_eq!(ctx.lookup_native_instance("s"), Some(("net", "Socket")));

    ctx.pop_block_scope(block);
    ctx.define_local("s".to_string(), Type::Any);
    assert_eq!(ctx.lookup_native_instance("s"), None);
}

/// The tag a pre-scan leaves for a callback's parameter is no tag of an outer
/// binding of that name, which the other arguments of the call can read.
#[test]
fn test_prescan_tag_waits_for_its_parameter() {
    let mut ctx = make_ctx();
    ctx.define_local("res".to_string(), Type::Any);
    ctx.register_native_instance(
        "res".to_string(),
        "http".to_string(),
        "IncomingMessage".to_string(),
    );
    ctx.protect_native_param("res".to_string());
    assert_eq!(ctx.lookup_native_instance("res"), None);

    let scope = ctx.enter_scope();
    ctx.define_local("res".to_string(), Type::Any);
    ctx.shadow_native_instance_if_present("res");
    assert_eq!(
        ctx.lookup_native_instance("res"),
        Some(("http", "IncomingMessage"))
    );
    ctx.exit_scope(scope);
    assert_eq!(ctx.lookup_native_instance("res"), None);
}

/// #5271: module-level native instances (never truncated) keep last-match-wins
/// via the overwrite index, matching the old reverse scan of the fallback arm.
#[test]
fn test_module_native_instance_index_last_wins() {
    let mut ctx = make_ctx();
    ctx.push_module_native_instance((
        "db".to_string(),
        "mongodb".to_string(),
        "MongoClient".to_string(),
    ));
    assert_eq!(
        ctx.lookup_native_instance("db"),
        Some(("mongodb", "MongoClient"))
    );
    // A later registration of the same name shadows the earlier one.
    ctx.push_module_native_instance((
        "db".to_string(),
        "mysql2/promise".to_string(),
        "Pool".to_string(),
    ));
    assert_eq!(
        ctx.lookup_native_instance("db"),
        Some(("mysql2/promise", "Pool"))
    );
}

/// A chain comfortably under the ceiling still lowers cleanly — the guard
/// must not reject ordinary (if large) expressions.
#[test]
fn test_lower_accepts_chain_under_limit() {
    run_with_large_stack(|| {
        let n = (super::lower_expr::MAX_EXPR_CHAIN_LOWER_DEPTH as usize) / 2;
        let chain: Vec<&str> = vec!["1"; n];
        let source = format!("var x = {};\n", chain.join("+"));
        let module = perry_parser::parse_typescript(&source, "ok.ts").expect("parses");
        assert!(
            super::lower_module(&module, "ok", "ok.ts").is_ok(),
            "a chain under the depth ceiling must lower without error"
        );
    });
}

/// A `class A extends Base` whose parent Ident is an in-scope LEXICAL LOCAL
/// (a `let`/`const`/param), not a class, must be lowered with NO static
/// `extends_name` — the parent is resolved purely dynamically via
/// `extends_expr`. Retaining a static `extends_name` lets the codegen
/// parent-chain walks (packed-keys field layout, `js_register_class_parent`
/// edge, inherited-method / vtable install, type-facts) re-resolve the bare
/// name through the module-wide name→class map to an UNRELATED same-named class
/// — e.g. a function-local `class Base` that leaked into that map — corrupting
/// the subclass's field layout and inheritance. (Regression: a large minified
/// program's zod `let Y=_?.Parent??Object; class A extends Y{}` wrongly
/// inherited a captured iterator class `Y`'s private `#q`, throwing "Cannot
/// access private member from an object whose class did not declare it".)
#[test]
fn test_lexically_shadowed_heritage_drops_static_extends_name() {
    let source = r#"
        function make(spec) {
            let Base = (spec && spec.Parent) || Object;
            class A extends Base {}
            return A;
        }
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let a = hir
        .classes
        .iter()
        .find(|c| c.name == "A")
        .expect("class A is lowered");
    assert!(
        a.heritage_lexically_shadowed,
        "`Base` is a lexical local, so `class A extends Base` is lexically shadowed"
    );
    assert_eq!(
        a.extends_name, None,
        "a lexically-shadowed heritage must NOT retain a static extends_name — \
         it would re-resolve to an unrelated same-named class"
    );
    assert_eq!(
        a.extends, None,
        "no static parent class id for a dynamically-resolved parent"
    );
    assert!(
        a.extends_expr.is_some(),
        "the parent is resolved dynamically via extends_expr"
    );
}

/// A normal subclass whose parent is a CLASS DECLARATION (not a local) is
/// unaffected by the shadowed-heritage handling: class declarations are not in
/// `ctx.locals`, so the heritage is NOT lexically shadowed and static parent
/// resolution (field/method inheritance) is preserved.
#[test]
fn test_plain_class_to_class_heritage_keeps_static_extends_name() {
    let source = r#"
        class Base { x = 1; }
        class Sub extends Base { y = 2; }
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let sub = hir
        .classes
        .iter()
        .find(|c| c.name == "Sub")
        .expect("class Sub is lowered");
    assert!(
        !sub.heritage_lexically_shadowed,
        "a class-declaration parent is not a lexical local"
    );
    assert_eq!(
        sub.extends_name.as_deref(),
        Some("Base"),
        "static class-to-class heritage keeps its extends_name"
    );
}

/// #5694: `State` is a native `perry/ui` handle, so reading `.value` must
/// remain a zero-argument native getter call after local-native rewriting.
#[test]
fn test_perry_ui_state_value_uses_native_getter() {
    use crate::ir::{Expr, Stmt, clear_current_module_source};
    use crate::js_transform::fix_local_native_instances;

    let source = r#"
        import { State } from "perry/ui";

        function main() {
            const text = State("");
            return text.value;
        }
    "#;
    let module =
        perry_parser::parse_typescript(source, "state_value.ts").expect("source should parse");
    let mut hir =
        super::lower_module(&module, "test", "state_value.ts").expect("source should lower");
    clear_current_module_source();
    fix_local_native_instances(&mut hir);

    let main = hir
        .functions
        .iter()
        .find(|function| function.name == "main")
        .expect("main function");
    let value = main.body.iter().find_map(|stmt| match stmt {
        Stmt::Return(Some(expr), _) => Some(expr),
        _ => None,
    });

    assert!(
        matches!(
            value,
            Some(Expr::NativeMethodCall {
                module,
                class_name: None,
                object: Some(_),
                method,
                args, ..
            }) if module == "perry/ui" && method == "value" && args.is_empty()
        ),
        "State.value must lower through perry_ui_state_get, got: {value:#?}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
/// #8510: `.values()` on a bun:sqlite Statement is not Array.prototype.values.
/// The statement is discovered by the post-lowering native-instance pass, so
/// that pass must repair the eager any-receiver ArrayValues fold.
#[test]
fn test_bun_sqlite_statement_values_uses_native_dispatch() {
    use crate::ir::clear_current_module_source;
    use crate::js_transform::fix_local_native_instances;

    let source = r#"
        import { Database } from "bun:sqlite";
        const db = new Database(":memory:");
        const statement = db.query("SELECT 1");
        const rows = statement.values();
        console.log(rows[0][0]);
    "#;
    let module = perry_parser::parse_typescript(source, "bun_sqlite_values.ts")
        .expect("source should parse");
    let mut hir =
        super::lower_module(&module, "test", "bun_sqlite_values.ts").expect("source should lower");
    clear_current_module_source();
    fix_local_native_instances(&mut hir);

    let dump = format!("{hir:#?}");
    assert!(
        dump.contains("module: \"bun:sqlite\"")
            && dump.contains("class_name: Some(\n                        \"Statement\"")
            && dump.contains("method: \"values\""),
        "Statement.values() must lower through bun:sqlite native dispatch: {dump}"
    );
    assert!(
        !dump.contains("ArrayValues"),
        "Statement.values() must not retain the Array iterator fold: {dump}"
    );
}

/// `Database` and `Transpiler` are the native classes only when an import of
/// their own module gives the name.
#[test]
fn a_native_class_name_from_another_package_is_not_native() {
    use crate::ir::clear_current_module_source;
    use crate::js_transform::fix_local_native_instances;

    let native_calls = |import: &str| {
        let source = format!(
            r#"
            {import}
            const db = new Database(":memory:");
            db.exec("a");
            class Holder {{
                constructor() {{ this.db = new Database("b"); }}
                run() {{ this.db.exec("c"); }}
            }}
            function run() {{
                const tool = new Transpiler({{}});
                tool.transformSync("d");
            }}
        "#
        );
        let module =
            perry_parser::parse_typescript(&source, "names.js").expect("source should parse");
        let mut hir = super::lower_module(&module, "test", "names.js").expect("source lowers");
        clear_current_module_source();
        fix_local_native_instances(&mut hir);
        let dump = format!("{hir:#?}");
        ["method: \"exec\"", "method: \"transformSync\""]
            .map(|method| dump.contains("NativeMethodCall") && dump.contains(method))
    };
    assert_eq!(
        native_calls(r#"import { Database } from "bun:sqlite"; import { Transpiler } from "bun";"#),
        [true, true]
    );
    assert_eq!(
        native_calls(
            r#"import Database from "./own.js"; import { Transpiler as T } from "bun"; const tool = new T(); tool.transformSync("a");"#
        ),
        [false, true]
    );
    assert_eq!(
        native_calls(r#"import Database from "./own.js"; import { Transpiler } from "./own.js";"#),
        [false, false]
    );
}

/// #6642: the Widget `.addChild()` compatibility method must use the same
/// native FFI dispatch as the canonical `widgetAddChild(parent, child)` free
/// function, including for basic widget factories such as VStack and Text.
#[test]
fn test_perry_ui_widget_factory_handle_classification() {
    for factory in ["VStack", "HStack", "Button", "ForEach", "Text", "WebView"] {
        assert!(
            super::perry_ui_factory_returns_handle(factory),
            "{factory} should be classified as a Widget-returning factory"
        );
    }
    assert!(!super::perry_ui_factory_returns_handle("showToast"));
    assert!(!super::perry_ui_factory_returns_handle("widgetAddChild"));
}

mod class_evaluated_once;
mod class_expr_naming_and_shadowing;
mod require_intrinsic_shadowing;

/// #8470: the plain, non-reactive documented form
/// `widget.animateOpacity(target, dur)` must lower to the perry/ui animation
/// call. The reactive desugar bailed when no argument read `State.value`, so
/// the call fell onto the generic instance-method path and was rejected as an
/// unknown method — making a declared API usable only by accident, when an
/// argument happened to be reactive.
#[test]
fn test_non_reactive_widget_animate_lowers_to_the_ui_call() {
    let source = r#"
        import { App, Text, VStack } from "perry/ui"
        const fading = Text("Fading text")
        fading.animateOpacity(1.0, 0.3)
        App({ title: "t", width: 400, height: 300, body: VStack(16, [fading]) })
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let dump = format!("{hir:?}");
    assert!(
        dump.contains("widgetAnimateOpacity"),
        "a literal-argument animateOpacity must still reach the perry/ui \
         animation call: {dump}"
    );
}

/// The guard on that arm: this desugar keys on the METHOD NAME, so a user
/// class with its own `animateOpacity` must not be rewritten into a widget
/// call just because the name matches.
#[test]
fn test_user_class_animate_method_is_not_hijacked_as_a_widget_call() {
    let source = r#"
        class Fader {
            animateOpacity(target: number, dur: number): number { return target + dur; }
        }
        const f = new Fader();
        console.log(f.animateOpacity(1.0, 0.3));
    "#;
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    let dump = format!("{hir:?}");
    assert!(
        !dump.contains("widgetAnimateOpacity"),
        "a user class method that merely shares the name must stay an ordinary \
         method call: {dump}"
    );
}

/// #9602: Bun's runtime compiler surface stays on native calls; neither the
/// source string nor a plugin object is handed to Perry's JS-module fallback.
#[test]
fn bun_transpiler_and_build_lower_to_native_dispatch() {
    let source = r#"
        import { Transpiler, build } from "bun";
        const transpiler = new Transpiler({ loader: "ts" });
        const output = transpiler.transformSync("const n: number = 1");
        const imports = transpiler.scanImports("import x from 'pkg'");
        async function bundle() {
            return await build({ entrypoints: ["./entry.ts"], target: "bun", format: "esm" });
        }
        console.log(output, imports, bundle);
    "#;
    let module = perry_parser::parse_typescript(source, "bun-runtime.ts").expect("source parses");
    let hir = super::lower_module(&module, "bun-runtime", "bun-runtime.ts").expect("source lowers");
    let dump = format!("{hir:?}");
    assert!(
        dump.contains("module: \"bun\"")
            && dump.contains("class_name: Some(\"Transpiler\")")
            && dump.contains("method: \"transformSync\"")
            && dump.contains("method: \"scanImports\"")
            && dump.contains("method: \"build\""),
        "Bun runtime compiler APIs must use native dispatch: {dump}"
    );
}

/// #9680: native constructors retain their exported identity when a bundler
/// minifies the local import name used by a class declaration or expression.
#[test]
fn aliased_native_imports_canonicalize_class_heritage() {
    let source = r#"
        import { Readable as ut } from "node:stream";
        import { EventEmitter as jt } from "node:events";

        class ReaddirpStream extends ut {
            _read() {}
        }
        const Watcher = class extends jt {};
    "#;
    let module = perry_parser::parse_typescript(source, "watcher.js").expect("source parses");
    let hir = super::lower_module(&module, "watcher", "watcher.js").expect("source lowers");

    let stream = hir
        .classes
        .iter()
        .find(|class| class.name == "ReaddirpStream")
        .expect("stream class is lowered");
    assert_eq!(stream.extends_name.as_deref(), Some("Readable"));
    assert_eq!(
        stream.native_extends,
        Some(("node_stream".to_string(), "Readable".to_string()))
    );
    assert!(
        stream.extends_expr.is_none(),
        "aliased native heritage must not use replacement-object construction"
    );

    let watcher = hir
        .classes
        .iter()
        .find(|class| class.name == "Watcher")
        .expect("inferred-name class expression is lowered");
    assert_eq!(watcher.extends_name.as_deref(), Some("EventEmitter"));
    assert_eq!(
        watcher.native_extends,
        Some(("events".to_string(), "EventEmitter".to_string()))
    );
    assert!(watcher.extends_expr.is_none());
}

mod ambient_declare;
mod for_head_targets;
mod unresolved_new_global;

mod global_this_new_shadowed;
mod import_names_shadowed;
mod nested_class_name_outside_its_scope;

mod capture_stash;
mod class_member_var_captures;
mod constant_eval_texts;
mod function_ctor_runtime_routing;
mod mixin_parent_chain;
mod native_module_sync;
mod native_parent_binding;

mod class_expr_subclass_captures;
mod nullish_over_optional_chain;
mod optional_call_guard;
mod subclass_ctor_inherited_method;
mod ui_widget_add_child;

mod async_resource_parent_binding;
mod issue_10623_require_destructured_native_super;
mod issue_10745_passthrough_heritage;
mod issue_11139_member_heritage_builtin_name;

mod hoisted_sibling_in_later_closure;

#[path = "tests/anonymous_class_outer_binding.rs"]
mod anonymous_class_outer_binding;
mod class_expr_self_new_instanceof;
mod forward_class_captures;
mod function_constructor_shadow;
mod function_decl_store_binding;
mod issue_11157_class_decl_self_statics;
mod issue_11298_class_expr_evaluation_identity;
mod late_capture_cells;
mod super_call_value;

mod self_global;

#[test]
fn known_generator_for_of_closes_in_both_scopes() {
    let source = r#"
        function* seq() { try { yield 1; } finally { console.log("closed"); } }
        for (const value of seq()) { break; }
        function run() { for (const value of seq()) { throw value; } }
    "#;
    let parsed = perry_parser::parse_typescript(source, "iterator_close.ts").unwrap();
    let hir = super::lower_module(&parsed, "iterator_close", "iterator_close.ts").unwrap();
    assert!(format!("{:?}", hir.init).contains("iteratorCloseIfNotDone"));
    let run = hir.functions.iter().find(|f| f.name == "run").unwrap();
    assert!(format!("{:?}", run.body).contains("iteratorCloseIfNotDone"));
}

#[test]
fn generic_for_of_binding_value_is_read_before_close_handler() {
    let source = r#"
        function iterable(): any { return null; }
        for (const {x = missing()} of iterable()) { break; }
        function run() { for (const [x = missing()] of iterable()) { break; } }
    "#;
    let parsed = perry_parser::parse_typescript(source, "binding_close.ts").unwrap();
    let hir = super::lower_module(&parsed, "binding_close", "binding_close.ts").unwrap();
    assert!(format!("{:?}", hir.init).contains("__forof_value_"));
    let run = hir.functions.iter().find(|f| f.name == "run").unwrap();
    assert!(format!("{:?}", run.body).contains("__forof_value_"));
}

#[test]
fn generator_array_binding_uses_iterator_without_draining() {
    let source = "function* seq() { yield 1; yield 2; } const [x] = seq();";
    let parsed = perry_parser::parse_typescript(source, "generator_binding.ts").unwrap();
    let hir = super::lower_module(&parsed, "generator_binding", "generator_binding.ts").unwrap();
    let init = format!("{:?}", hir.init);
    assert!(
        !init.contains("IteratorToArray"),
        "binding must stop at its last element"
    );
    assert!(init.contains("iteratorCloseIfNotDone"));
}

#[test]
fn known_generator_identifier_binding_has_no_duplicate_value_root() {
    let source = r#"
        function* seq() { yield 1; yield 2; }
        for (const value of seq()) { console.log(value); }
        function run() { for (const value of seq()) { console.log(value); } }
    "#;
    let parsed = perry_parser::parse_typescript(source, "iterator_root.ts").unwrap();
    let hir = super::lower_module(&parsed, "iterator_root", "iterator_root.ts").unwrap();
    assert!(!format!("{:?}", hir.init).contains("__gen_value_"));
    let run = hir.functions.iter().find(|f| f.name == "run").unwrap();
    assert!(!format!("{:?}", run.body).contains("__gen_value_"));
    assert!(format!("{:?}", hir.init).contains("iteratorCloseIfNotDone"));
    assert!(format!("{:?}", run.body).contains("iteratorCloseIfNotDone"));
}

/// A call counts as a generator call by the function it names, not by the
/// spelling of the name.
#[test]
fn a_call_is_no_generator_call_because_of_its_name() {
    let lower = |source: &str| {
        let parsed = perry_parser::parse_typescript(source, "generator_name.ts").unwrap();
        let hir = super::lower_module(&parsed, "generator_name", "generator_name.ts").unwrap();
        let run = hir.functions.iter().find(|f| f.name == "run").unwrap();
        format!("{:?}", run.body)
    };
    let uses = "const a = [...d()]; const b = Array.from(d());";
    let generator = lower(&format!(
        "function* d() {{ yield 1; }} function run() {{ {uses} }}"
    ));
    assert_eq!(
        generator.matches("IteratorToArray").count(),
        2,
        "{generator}"
    );
    let other = "function make() { function* d() { yield 1; } return d; }";
    for binding in ["function run(d) {", "function run() { const d = () => [1];"] {
        let run = lower(&format!("{other} {binding} {uses} }}"));
        assert!(!run.contains("IteratorToArray"), "{run}");
    }
}

/// A local that only ever holds sync generators is drained like a declaration;
/// any other write of it asks for an iterator.
#[test]
fn a_local_that_only_holds_generators_needs_no_iterator() {
    let drains = |body: &str| {
        let source =
            format!("function run(p) {{ {body} const a = [...g()]; const b = Array.from(g()); }}");
        let parsed = perry_parser::parse_typescript(&source, "generator_local.ts").unwrap();
        let hir = super::lower_module(&parsed, "generator_local", "generator_local.ts").unwrap();
        let run = hir.functions.iter().find(|f| f.name == "run").unwrap();
        format!("{:?}", run.body).matches("IteratorToArray").count()
    };
    for body in [
        "function* g() { yield 1; }",
        "function* g() { yield p; }",
        "const g = function* () { yield 1; };",
        "var g = function* () { yield 1; };",
        "let g = function* () { yield 1; }; g = function* () { yield 2; };",
    ] {
        assert_eq!(drains(body), 2, "{body}");
    }
    for body in [
        "function* g() { yield 1; } g = p;",
        "function* g() { yield 1; } const later = () => { g = p; };",
        "function* g() { yield 1; } [g] = p;",
        "function* g() { yield 1; } g.prototype[Symbol.iterator] = p;",
        "let g = function* () { yield 1; }; for (g of p) break;",
        "async function* g() { yield 1; }",
        "var g = p; var g = function* () { yield 1; };",
        "const g = function* () { yield 1; }; const h = g; h.prototype[Symbol.iterator] = p;",
        "const g = function* () { yield 1; }; p(g);",
        "var g = function* () { yield 1; }; for (var g = p; ;) break;",
        "var g = function* () { yield 1; }; l: for (var g = p; ;) break l;",
    ] {
        assert_eq!(drains(body), 0, "{body}");
    }
    let source = "function run(g, a = [...g()]) { function* g() { yield 1; } return a; }";
    let parsed = perry_parser::parse_typescript(source, "generator_param.ts").unwrap();
    let hir = super::lower_module(&parsed, "generator_param", "generator_param.ts").unwrap();
    assert!(!format!("{:?}", hir.functions).contains("IteratorToArray"));
}

/// A nested generator and a module function of its name are two functions,
/// also when the module function is lowered later.
#[test]
fn a_nested_generator_keeps_its_body_beside_a_later_function_of_its_name() {
    let source = "function outer() { function* e() { yield 1; } return e; } function e() {}";
    let parsed = perry_parser::parse_typescript(source, "nested_first.ts").unwrap();
    let hir = super::lower_module(&parsed, "nested_first", "nested_first.ts").unwrap();
    let named_e: Vec<_> = hir.functions.iter().filter(|f| f.name == "e").collect();
    assert_eq!(named_e.len(), 2);
    let nested = named_e.iter().find(|f| f.is_generator).unwrap();
    let outer = hir.functions.iter().find(|f| f.name == "outer").unwrap();
    assert!(format!("{:?}", outer.body).contains(&format!("FuncRef({})", nested.id)));
}

#[test]
fn outlined_iterator_close_uses_the_existing_synchronous_protocol_channel() {
    let source = "function* values() { yield 1; } for (const x of values()) { break; }";
    let parsed = perry_parser::parse_typescript(source, "outlined_close.ts").unwrap();
    let module = super::lower_module(&parsed, "outlined_close", "outlined_close.ts").unwrap();
    let hir = format!("{:?}", module.init);
    assert!(hir.contains("iteratorCloseOnThrow"), "{hir}");
    assert!(hir.contains("iteratorCloseIfNotDone"), "{hir}");
    assert!(
        !hir.contains("ExternFuncRef { name: \"js_iterator_close"),
        "{hir}"
    );
}

mod export_class_declarator;

#[test]
fn a_merged_enum_declaration_stores_its_members_on_the_first_object() {
    let source = "enum M { P = 0, Q = 1 }\nenum M { R = 2 }\nconsole.log(M);\n";
    let module = perry_parser::parse_typescript(source, "merge.ts").expect("source parses");
    let hir = super::lower_module(&module, "merge", "merge.ts").expect("source lowers");
    let bound = hir
        .init
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let { name, id, .. } if name == "M" => Some(*id),
            _ => None,
        })
        .expect("the first declaration binds M");
    let lets = hir
        .init
        .iter()
        .filter(|stmt| matches!(stmt, Stmt::Let { name, .. } if name == "M"))
        .count();
    assert_eq!(
        lets, 1,
        "the second declaration must not rebind M: {:?}",
        hir.init
    );
    let stores = hir
        .init
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Expr(Expr::Sequence(stores)) => Some(stores),
            _ => None,
        })
        .expect("the second declaration stores onto M");
    let keys: Vec<&str> = stores
        .iter()
        .map(|store| match store {
            Expr::IndexSet { object, index, .. } => {
                assert!(matches!(object.as_ref(), Expr::LocalGet(id) if *id == bound));
                match index.as_ref() {
                    Expr::String(key) => key.as_str(),
                    other => panic!("constant key expected: {other:?}"),
                }
            }
            other => panic!("a store expected: {other:?}"),
        })
        .collect();
    assert_eq!(keys, ["R", "2"]);
}

#[test]
fn a_fresh_esbuild_enum_iife_lowers_to_an_image() {
    let source = r#"var K = ((K2) => { K2[K2["A"] = 0] = "A"; K2["S"] = "s"; return K2; })(K || {});
console.log(K);
"#;
    let module = perry_parser::parse_typescript(source, "image.ts").expect("source parses");
    let hir = super::lower_module(&module, "image", "image.ts").expect("source lowers");
    let dump = format!("{:?}", hir.init);
    assert!(dump.contains("EnumImage"), "{dump}");
    assert!(
        !dump.contains("Closure"),
        "no IIFE closure may remain: {dump}"
    );
}

#[test]
fn a_literal_left_operand_short_circuits_without_lowering_the_right() {
    let source = "var a = 1;\nconst x = 0 && (globalThis.dead = { a, b: () => a });\nconst y = \"s\" || g();\nconst z = 1 ?? g();\nconst w = null ?? 2;\n";
    let module = perry_parser::parse_typescript(source, "fold.ts").expect("source parses");
    let hir = super::lower_module(&module, "fold", "fold.ts").expect("source lowers");
    let init = |name: &str| {
        hir.init
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::Let { name: n, init, .. } if n == name => init.clone(),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name} is bound"))
    };
    assert!(matches!(init("x"), Expr::Integer(0)), "{:?}", init("x"));
    assert!(
        matches!(init("y"), Expr::String(ref s) if s == "s"),
        "{:?}",
        init("y")
    );
    assert!(matches!(init("z"), Expr::Integer(1)), "{:?}", init("z"));
    // `null ?? 2` takes the right operand: not folded.
    assert!(matches!(init("w"), Expr::Logical { .. }), "{:?}", init("w"));
    assert!(!format!("{:?}", hir.init).contains("Closure"));
}

#[test]
fn named_wasi_constructor_uses_registered_native_export() {
    for binding in ["WASI", "WASI as Guest"] {
        let local = if binding == "WASI" { "WASI" } else { "Guest" };
        let source = format!(
            "import {{ {binding} }} from 'node:wasi'; new {local}({{version:'preview1'}});"
        );
        let module = perry_parser::parse_typescript(&source, "wasi-new.ts").unwrap();
        let hir = super::lower_module(&module, "wasi-new", "wasi-new.ts").unwrap();
        assert!(hir.init.iter().any(|stmt| matches!(stmt,
            Stmt::Expr(Expr::NewDynamic { callee, .. }) if matches!(callee.as_ref(),
                Expr::PropertyGet { object, property, .. } if property == "WASI" && matches!(object.as_ref(), Expr::NativeModuleRef(module) if module == "wasi")
            ))), "WASI must construct the registered export, not an empty class placeholder: {:?}", hir.init);
    }
}

mod type_only_import_receivers;
mod worker_constructor_imports;

/// The wrapper of a computed-key object literal captures the enclosing
/// bindings its keys and values use, never the parameters of a function
/// value inside the literal: those are that function's own bindings.
#[test]
fn object_iife_captures_only_enclosing_bindings() {
    let source = r#"
export function make(k: number) {
  let n = 0;
  const t = {
    [k]: function visit(node: any, cbNode: any, _cbNodes?: any) { return cbNode(node); },
    [k + 1]: function bump() { n++; return n; },
  };
  return t;
}
"#;
    let module = perry_parser::parse_typescript(source, "iife-captures.ts").expect("source parses");
    let hir =
        super::lower_module(&module, "iife-captures", "iife-captures.ts").expect("source lowers");
    let make = hir
        .functions
        .iter()
        .find(|f| f.name == "make")
        .expect("make");
    let k = make.params[0].id;
    let mut n = None;
    let mut wrapper = None;
    for stmt in &make.body {
        if let Stmt::Let {
            id,
            name,
            init: Some(init),
            ..
        } = stmt
        {
            if name == "n" {
                n = Some(*id);
            }
            if name == "t" {
                wrapper = Some(init);
            }
        }
    }
    let n = n.expect("n");
    let Some(Expr::Call { callee, .. }) = wrapper else {
        panic!("t must be the computed-key IIFE: {wrapper:#?}");
    };
    let Expr::Closure {
        params,
        captures,
        body,
        ..
    } = callee.as_ref()
    else {
        panic!("IIFE callee: {callee:#?}");
    };
    assert_eq!(params[0].name, "__perry_obj_iife");
    let mut own = Vec::new();
    for stmt in body {
        if let Stmt::Let {
            init: Some(Expr::Closure { params, .. }),
            ..
        } = stmt
        {
            own.extend(params.iter().map(|p| p.id));
        }
    }
    assert_eq!(own.len(), 3, "visit's parameters: {body:#?}");
    let mut want = vec![k, n];
    want.sort();
    assert_eq!(
        captures, &want,
        "wrapper captures k and n only (visit's parameters are {own:?})"
    );
}

mod imported_class_new_spread;
mod spread_new_callees;
mod super_homes;
