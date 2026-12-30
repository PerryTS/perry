//! Immutable original-module facts bound to actual linked callable entries.
use crate::module::LlModule;
use anyhow::{Result, bail};
use perry_hir::{ClassComputedMemberKind, Module};
use std::collections::{BTreeSet, HashMap};

pub(crate) const PRIVATE_MODULE: &str = "__perry_compiled_module_private_v1";

pub(super) fn callable_symbols(
    llmod: &LlModule,
    hir: &Module,
    prefix: &crate::module_names::ModuleNames,
    funcs: &HashMap<u32, String>,
    closure_ids: impl IntoIterator<Item = u32>,
) -> Vec<String> {
    callable_entries(llmod, hir, prefix, funcs, closure_ids)
        .into_iter()
        .map(|(_, symbol)| symbol)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(super) fn callable_entries(
    llmod: &LlModule,
    hir: &Module,
    prefix: &crate::module_names::ModuleNames,
    funcs: &HashMap<u32, String>,
    closure_ids: impl IntoIterator<Item = u32>,
) -> Vec<(u32, String)> {
    use super::helpers::{scoped_method_name, scoped_static_method_name};
    let mut symbols = BTreeSet::new();
    let mut add = |id: u32, symbol: String| {
        if llmod.has_function(&symbol) {
            symbols.insert((id, symbol));
        }
    };
    for function in &hir.functions {
        if let Some(name) = funcs.get(&function.id) {
            add(function.id, format!("__perry_wrap_{name}"));
        }
    }
    for id in closure_ids {
        add(id, prefix.closure(id));
    }
    for class in &hir.classes {
        if class.id == 0 {
            continue;
        }
        if let Some(constructor) = &class.constructor {
            add(
                constructor.id,
                format!("{prefix}__{}_constructor", class.name),
            );
        }
        for method in &class.methods {
            let body = scoped_method_name(prefix, &class.name, &method.name);
            add(method.id, format!("{body}__eclo"));
            add(method.id, body);
        }
        for (kind, accessors) in [("__get_", &class.getters), ("__set_", &class.setters)] {
            for (property, function) in accessors {
                add(
                    function.id,
                    if class.static_accessor_fn_ids.contains(&function.id) {
                        scoped_static_method_name(
                            prefix,
                            class.id,
                            &class.name,
                            &format!("{kind}{property}"),
                        )
                    } else {
                        scoped_method_name(prefix, &class.name, &format!("{kind}{}", function.name))
                    },
                );
            }
        }
        for function in &class.static_methods {
            let symbol = scoped_static_method_name(prefix, class.id, &class.name, &function.name);
            if !function.name.starts_with("__perry_static_init_") {
                add(function.id, format!("{symbol}__clo"));
            }
            add(function.id, symbol);
        }
        for member in &class.computed_members {
            let symbol = if member.is_static {
                scoped_static_method_name(prefix, class.id, &class.name, &member.function.name)
            } else {
                scoped_method_name(prefix, &class.name, &member.function.name)
            };
            if matches!(member.kind, ClassComputedMemberKind::Method) {
                let suffix = if member.is_static { "__clo" } else { "__eclo" };
                add(member.function.id, format!("{symbol}{suffix}"));
            }
            add(member.function.id, symbol);
        }
    }
    symbols.into_iter().collect()
}

pub(super) fn definition_display_name(hir: &Module, id: u32) -> String {
    if let Some(name) = hir.closure_display_names.get(&id) {
        return name.clone();
    }
    if let Some(function) = hir.functions.iter().find(|function| function.id == id) {
        return function.name.clone();
    }
    for class in &hir.classes {
        if class
            .constructor
            .as_ref()
            .is_some_and(|function| function.id == id)
        {
            return hir
                .class_display_names
                .get(&class.id)
                .cloned()
                .unwrap_or_else(|| class.name.clone());
        }
        for function in class
            .methods
            .iter()
            .chain(class.static_methods.iter())
            .chain(class.computed_members.iter().map(|member| &member.function))
        {
            if function.id == id {
                return function.name.clone();
            }
        }
        for (prefix, accessors) in [("get ", &class.getters), ("set ", &class.setters)] {
            for (property, function) in accessors {
                if function.id == id {
                    return format!("{prefix}{property}");
                }
            }
        }
    }
    String::new()
}

pub(super) fn emit(
    llmod: &mut LlModule,
    hir: &Module,
    prefix: &str,
    is_entry: bool,
    output: &str,
    symbols: &[String],
) -> Result<()> {
    let Some(facts) = hir.native_module_facts else {
        return Ok(());
    };
    if facts.flags & !3 != 0 || (facts.flags & 2 != 0 && facts.flags & 1 == 0) {
        bail!("Invalid native parsed module flags");
    }
    // Executable main is not a callable void package initializer.
    if is_entry && !matches!(output, "staticlib" | "dylib") {
        return Ok(());
    }
    let initializer = if hir.browser_code_type.is_some() {
        super::native_browser_entry::name(prefix, is_entry)
    } else if is_entry {
        "perry_module_init".to_owned()
    } else {
        format!("{prefix}__init")
    };
    if !llmod.has_function(&initializer) {
        bail!("Missing native package initializer {initializer}");
    }
    if hir.browser_code_type.is_some() {
        let function = llmod
            .function_named(&initializer)
            .expect("checked initializer");
        if function.return_type != crate::types::DOUBLE
            || function.params.len() != 1
            || function.params[0].0 != crate::types::I64
        {
            bail!("Browser V2 initializer must be double(uint64_t)");
        }
    }
    let mut codes: Vec<_> = symbols.iter().collect();
    codes.sort();
    codes.dedup();
    if let Some(symbol) = codes.iter().find(|symbol| !llmod.has_function(symbol)) {
        bail!("Native module code inventory contains an unemitted symbol: {symbol}");
    }
    let token = super::native_module_token::symbol(prefix);
    let table = format!("perry_native_module_codes_{prefix}");
    llmod.add_raw_global(format!(
        "@{table} = constant [{} x ptr] [{}]",
        codes.len(),
        codes
            .iter()
            .map(|s| format!("ptr @{s}"))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    let (flags, requests, exports, dynamic) =
        (facts.flags, facts.requests, facts.exports, facts.dynamic);
    if let Some(goal) = hir.browser_code_type {
        if goal == perry_hir::BrowserCodeType::Script && facts.original_syntax_flags != 0 {
            bail!("Browser Script conflicts with original module syntax");
        }
        let flags = (flags & 2) | u32::from(goal == perry_hir::BrowserCodeType::Module);
        let goal = goal as u32;
        let descriptor = format!("perry_native_module_facts_v2_{prefix}");
        llmod.add_raw_global(format!("@{descriptor} = constant {{ i32, i32, ptr, ptr, ptr, i64, i32, i32, i32, i32, i32, i32 }} {{ i32 2, i32 {flags}, ptr @{token}, ptr @{initializer}, ptr @{table}, i64 {}, i32 {requests}, i32 {exports}, i32 {dynamic}, i32 0, i32 {goal}, i32 0 }}", codes.len()));
    } else {
        let descriptor = format!("perry_native_module_facts_{prefix}");
        llmod.add_raw_global(format!("@{descriptor} = constant {{ i32, i32, ptr, ptr, ptr, i64, i32, i32, i32, i32 }} {{ i32 1, i32 {flags}, ptr @{token}, ptr @{initializer}, ptr @{table}, i64 {}, i32 {requests}, i32 {exports}, i32 {dynamic}, i32 0 }}", codes.len()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::NativeModuleFacts;
    fn module() -> Module {
        let mut module = Module::new("facts");
        module.native_module_facts = Some(NativeModuleFacts {
            flags: 1,
            ..Default::default()
        });
        module
    }
    fn define(ll: &mut LlModule, name: &str) {
        ll.define_function(name, crate::types::VOID, vec![])
            .create_block("entry")
            .ret_void();
    }
    #[test]
    fn native_facts_descriptor_relocates_actual_library_initializer_and_sorted_code() {
        let mut ll = LlModule::new("x86_64-pc-windows-msvc");
        for name in ["perry_module_init", "entry_z", "entry_a"] {
            define(&mut ll, name);
        }
        super::super::native_module_token::emit(&mut ll, "facts");
        emit(
            &mut ll,
            &module(),
            "facts",
            true,
            "staticlib",
            &["entry_z".into(), "entry_a".into(), "entry_z".into()],
        )
        .unwrap();
        let ir = ll.to_ir();
        assert!(ir.contains("[ptr @entry_a, ptr @entry_z]"));
        assert!(ir.contains("ptr @perry_native_module_token_facts, ptr @perry_module_init, ptr @perry_native_module_codes_facts, i64 2, i32 0, i32 0, i32 0, i32 0"));
        assert!(!ir.contains("unnamed_addr"));
        let mut exe = LlModule::new("x86_64-pc-windows-msvc");
        super::super::native_module_token::emit(&mut exe, "exe");
        emit(&mut exe, &module(), "exe", true, "executable", &[]).unwrap();
        assert!(!exe.to_ir().contains("perry_native_module_facts_exe"));
        assert!(exe.to_ir().contains("perry_native_module_token_exe"));
    }
    #[test]
    fn native_facts_refuse_missing_initializers_unemitted_code_and_invalid_flags() {
        let mut ll = LlModule::new("x86_64-pc-windows-msvc");
        assert!(
            emit(&mut ll, &module(), "bad", true, "staticlib", &[])
                .unwrap_err()
                .to_string()
                .contains("initializer")
        );
        define(&mut ll, "perry_module_init");
        assert!(
            emit(
                &mut ll,
                &module(),
                "bad",
                true,
                "staticlib",
                &["missing".into()]
            )
            .unwrap_err()
            .to_string()
            .contains("unemitted")
        );
        let mut invalid = module();
        invalid.native_module_facts.as_mut().unwrap().flags = 2;
        assert!(emit(&mut ll, &invalid, "bad", true, "staticlib", &[]).is_err());
    }
    #[test]
    fn native_facts_and_class_image_share_one_token_through_real_partitioning() {
        let ast = perry_parser::parse_typescript("class A {}", "facts.ts").unwrap();
        let mut hir = perry_hir::lower_module_full(
            &ast,
            "facts",
            "facts.ts",
            41,
            perry_hir::LowerOptions::default(),
        )
        .unwrap()
        .0;
        hir.native_class_image = Some((41, 90, 42));
        hir.native_module_facts = module().native_module_facts;
        let mut ll = LlModule::new("x86_64-pc-windows-msvc");
        for name in ["perry_module_init", "first", "second"] {
            define(&mut ll, name);
        }
        super::super::native_module_token::emit(&mut ll, "shared");
        super::super::native_class_image::emit(&mut ll, &hir, "shared").unwrap();
        emit(
            &mut ll,
            &hir,
            "shared",
            true,
            "staticlib",
            &["first".into(), "second".into()],
        )
        .unwrap();
        let units = ll.render_codegen_units(2);
        assert_eq!(units.len(), 2);
        for name in ["token", "class_image", "class_ids", "facts", "codes"] {
            let start = format!("@perry_native_module_{name}_shared =");
            let definitions = units
                .iter()
                .flat_map(|unit| unit.lines())
                .filter(|line| line.starts_with(&start) && !line.contains(" = external "))
                .count();
            assert_eq!(definitions, 1, "{name} definition was duplicated or lost");
        }
    }
    #[test]
    fn native_facts_callable_inventory_rejects_stale_function_ids() {
        let ast = perry_parser::parse_typescript(
            "function named(){} class C { method(){} static staticMethod(){} }",
            "facts.ts",
        )
        .unwrap();
        let hir = perry_hir::lower_module_full(
            &ast,
            "facts",
            "facts.ts",
            41,
            perry_hir::LowerOptions::default(),
        )
        .unwrap()
        .0;
        let mut ll = LlModule::new("x86_64-pc-windows-msvc");
        let fid = hir
            .functions
            .iter()
            .find(|function| function.name == "named")
            .unwrap()
            .id;
        let funcs = HashMap::from([(fid, "named_body".into()), (999, "stale".into())]);
        let class = hir.classes.iter().find(|class| class.name == "C").unwrap();
        let method = super::super::helpers::scoped_method_name("facts", "C", "method");
        let static_body = super::super::helpers::scoped_static_method_name(
            "facts",
            class.id,
            "C",
            "staticMethod",
        );
        let static_entry = format!("{static_body}__clo");
        let mut expected = vec![
            "__perry_wrap_named_body".to_owned(),
            "perry_closure_facts__.x77".to_owned(),
            method,
            static_body,
            static_entry,
        ];
        for name in &expected {
            define(&mut ll, name);
        }
        expected.sort();
        assert_eq!(
            callable_symbols(
                &ll,
                &hir,
                &crate::module_names::ModuleNames::of_prefix("facts".into()),
                &funcs,
                [77, 88]
            ),
            expected
        );
    }
}
