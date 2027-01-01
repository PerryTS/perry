//! `SH` impls for the top-level `Module` and its imports/exports.
//! Split out of `stable_hash.rs` (no behavior change).

use super::StableHasher;
use super::primitives::{SH, tag};
use crate::ir::*;

// --- Module ----------------------------------------------------------------

impl SH for NativeModuleFacts {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        self.original_syntax_flags.hash(h);
        self.flags.hash(h);
        self.requests.hash(h);
        self.exports.hash(h);
        self.dynamic.hash(h);
    }
}

impl SH for Module {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        let Module {
            native_class_image,
            native_module_facts,
            native_mode,
            browser_code_type,
            native_script_completion_local,
            native_function_sources,
            native_function_kinds,
            name,
            class_family_syntax,
            imports,
            exports,
            classes,
            interfaces,
            type_aliases,
            enums,
            globals,
            functions,
            script_global_functions,
            references_global_this,
            annexb_global_undefined_names,
            init_is_strict,
            init,
            classic_for_lexical_bindings,
            module_lexical_ids,
            exported_native_instances,
            exported_func_return_native_instances,
            exported_objects,
            exported_functions,
            widgets,
            // Manifest metadata only: tools change no emitted code.
            tools: _,
            uses_fetch,
            uses_webassembly,
            extern_funcs,
            init_was_unrolled,
            has_top_level_await,
            byte_offset,
            async_init_function,
            init_kind,
            async_step_closures,
            closure_display_names,
            class_display_names,
            closure_source_text,
            non_constructor_funcs,
            class_source_text,
            async_generator_funcs,
            // Observational source metadata does not affect emitted code and
            // therefore must not invalidate the object cache.
            local_source_spans: _,
            // Spent by the passes before the hash is taken.
            mixed_class_locals: _,
            gen_param_prologue_len,
            requested_modules,
            locally_redeclared_imports,
            // Erased exports bind nothing and emit no code; only the driver's
            // import check reads them, so they must not invalidate the cache.
            type_exports: _,
            type_augmentations: _,
            imported_globals,
        } = self;
        h.position(*byte_offset);
        native_class_image.hash(h);
        native_module_facts.hash(h);
        let mut typed_variables: Option<Vec<_>> =
            native_mode.as_ref().map(|names| names.iter().collect());
        if let Some(names) = &mut typed_variables {
            names.sort_unstable();
        }
        typed_variables.is_some().hash(h);
        for (at, name) in typed_variables.into_iter().flatten() {
            at.hash(h);
            name.hash(h);
        }
        browser_code_type.map(|kind| kind as u32).hash(h);
        native_script_completion_local.hash(h);
        let mut native_sources: Vec<_> = native_function_sources.iter().collect();
        native_sources.sort_unstable_by_key(|(id, _)| **id);
        let mut native_kinds: Vec<_> = native_function_kinds.iter().collect();
        native_kinds.sort_unstable_by_key(|(id, _)| **id);
        native_kinds.len().hash(h);
        for (id, kind) in native_kinds {
            id.hash(h);
            kind.hash(h);
        }
        native_sources.len().hash(h);
        for (id, source) in native_sources {
            id.hash(h);
            source.hash(h);
        }
        name.hash(h);
        match class_family_syntax {
            None => tag(h, 0),
            Some(syntax) => {
                tag(h, 1);
                (syntax.parents.len() as u64).hash(h);
                for (class, (source, export)) in &syntax.parents {
                    class.hash(h);
                    source.hash(h);
                    export.hash(h);
                }
                (syntax.exports.len() as u64).hash(h);
                for (export, class) in &syntax.exports {
                    export.hash(h);
                    class.hash(h);
                }
                syntax.writes.hash(h);
                (syntax.run_once_classes.len() as u64).hash(h);
                for class in &syntax.run_once_classes {
                    class.hash(h);
                }
                syntax.module_capability_uses.hash(h);
                syntax.descriptor_capability_uses.hash(h);
                syntax.names_module_cache.hash(h);
            }
        }
        imports.hash(h);
        exports.hash(h);
        (requested_modules.len() as u64).hash(h);
        for request in requested_modules {
            request.specifier.hash(h);
            request.deferred.hash(h);
        }
        locally_redeclared_imports.hash(h);
        for g in imported_globals {
            tag(h, 0x4947);
            g.id.hash(h);
            g.module.hash(h);
            g.origin.hash(h);
            g.ty.hash(h);
        }
        classes.hash(h);
        interfaces.hash(h);
        type_aliases.hash(h);
        enums.hash(h);
        globals.hash(h);
        functions.hash(h);
        // #5579: both drive the globalThis function-reflection codegen, so
        // they participate in the stable hash (else a cached object could omit
        // the reflection or emit it under the wrong gate).
        script_global_functions.hash(h);
        references_global_this.hash(h);
        annexb_global_undefined_names.hash(h);
        // #9423: module strictness reaches CODEGEN (`FnCtx::is_strict_fn` for
        // module init and for every outlined entry chunk), so two compiles of
        // byte-identical statements emit different code depending on it. It has
        // to be part of the object-cache key or a cached sloppy object would be
        // reused for a strict module.
        init_is_strict.hash(h);
        init.hash(h);
        let mut classic_for_ids: Vec<u32> = classic_for_lexical_bindings.iter().copied().collect();
        classic_for_ids.sort_unstable();
        classic_for_ids.hash(h);
        let mut module_lexical: Vec<u32> = module_lexical_ids.iter().copied().collect();
        module_lexical.sort_unstable();
        module_lexical.hash(h);
        exported_native_instances.hash(h);
        exported_func_return_native_instances.hash(h);
        exported_objects.hash(h);
        exported_functions.hash(h);
        widgets.hash(h);
        uses_fetch.hash(h);
        uses_webassembly.hash(h);
        extern_funcs.hash(h);
        init_was_unrolled.hash(h);
        has_top_level_await.hash(h);
        async_init_function.hash(h);
        init_kind.hash(h);
        // HashSet has nondeterministic iteration order; sort for stable hashing.
        let mut ids: Vec<u32> = async_step_closures.iter().copied().collect();
        ids.sort_unstable();
        ids.hash(h);
        // #3664: async-generator func_ids participate in codegen (drive the
        // async-generator registry calls), so they're part of the stable hash.
        let mut async_gen_ids: Vec<u32> = async_generator_funcs.iter().copied().collect();
        async_gen_ids.sort_unstable();
        async_gen_ids.hash(h);
        let mut method_ids: Vec<u32> = non_constructor_funcs.iter().copied().collect();
        method_ids.sort_unstable();
        method_ids.hash(h);
        // HashMap has nondeterministic iteration order; sort by key.
        let mut display_pairs: Vec<(u32, &String)> =
            closure_display_names.iter().map(|(k, v)| (*k, v)).collect();
        display_pairs.sort_unstable_by_key(|(k, _)| *k);
        for (id, name) in display_pairs {
            id.hash(h);
            name.hash(h);
        }
        // #5592: class `.name` overrides drive js_register_class_name codegen,
        // so they participate in the stable hash.
        let mut class_name_pairs: Vec<(u32, &String)> =
            class_display_names.iter().map(|(k, v)| (*k, v)).collect();
        class_name_pairs.sort_unstable_by_key(|(k, _)| *k);
        for (id, name) in class_name_pairs {
            id.hash(h);
            name.hash(h);
        }
        // #4101: function source text participates in codegen (drives the
        // js_register_function_source_static calls), so include it in the hash.
        let mut source_pairs: Vec<(u32, &FunctionSourceMetadata)> =
            closure_source_text.iter().map(|(k, v)| (*k, v)).collect();
        source_pairs.sort_unstable_by_key(|(k, _)| *k);
        for (id, metadata) in source_pairs {
            id.hash(h);
            metadata.text.hash(h);
            metadata.is_non_strict_ordinary.hash(h);
        }
        // #9413: class source text drives the js_register_class_source{,_static} calls,
        // so it participates in the stable hash for the same reason.
        let mut class_source_pairs: Vec<(u32, &crate::ir::SourceText)> =
            class_source_text.iter().map(|(k, v)| (*k, v)).collect();
        class_source_pairs.sort_unstable_by_key(|(k, _)| *k);
        for (id, src) in class_source_pairs {
            id.hash(h);
            src.hash(h);
        }
        // Generator param-prologue lengths drive the transform's prologue lift,
        // which changes codegen output — include in the stable hash.
        let mut prologue_pairs: Vec<(u32, usize)> = gen_param_prologue_len
            .iter()
            .map(|(k, v)| (*k, *v))
            .collect();
        prologue_pairs.sort_unstable_by_key(|(k, _)| *k);
        for (id, len) in prologue_pairs {
            id.hash(h);
            (len as u64).hash(h);
        }
    }
}

impl SH for ModuleInitKind {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        match self {
            ModuleInitKind::Eager => tag(h, 0),
            ModuleInitKind::Deferred => tag(h, 1),
            ModuleInitKind::OnDemand => tag(h, 2),
        }
    }
}

// --- Imports / Exports / ModuleKind ---------------------------------------

impl SH for ModuleKind {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        match self {
            ModuleKind::NativeCompiled => tag(h, 0),
            ModuleKind::NativeRust => tag(h, 1),
            ModuleKind::Interpreted => tag(h, 2),
        }
    }
}

impl SH for Import {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        let Import {
            source,
            specifiers,
            is_native,
            module_kind,
            resolved_path,
            type_only,
            runtime_erased,
            is_dynamic,
            is_deferred,
            is_dynamic_target,
            is_deferred_require,
            is_adopted_require,
        } = self;
        source.hash(h);
        specifiers.hash(h);
        is_native.hash(h);
        module_kind.hash(h);
        resolved_path.hash(h);
        type_only.hash(h);
        // Preserve every pre-existing ordinary-import fingerprint exactly.
        // Only the newly distinguished all-type specifier form needs a new
        // cache identity.
        if *runtime_erased {
            tag(h, 0x5254);
        }
        is_dynamic.hash(h);
        if *is_deferred {
            tag(h, 0x4446);
        }
        is_dynamic_target.hash(h);
        is_deferred_require.hash(h);
        is_adopted_require.hash(h);
    }
}

impl SH for ImportSpecifier {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        match self {
            ImportSpecifier::Named { imported, local } => {
                tag(h, 0);
                imported.hash(h);
                local.hash(h);
            }
            ImportSpecifier::Default { local } => {
                tag(h, 1);
                local.hash(h);
            }
            ImportSpecifier::Namespace { local } => {
                tag(h, 2);
                local.hash(h);
            }
        }
    }
}

impl SH for Export {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        match self {
            Export::Named { local, exported } => {
                tag(h, 0);
                local.hash(h);
                exported.hash(h);
            }
            Export::ReExport {
                source,
                imported,
                exported,
            } => {
                tag(h, 1);
                source.hash(h);
                imported.hash(h);
                exported.hash(h);
            }
            Export::ExportAll { source } => {
                tag(h, 2);
                source.hash(h);
            }
            Export::NamespaceReExport { source, name } => {
                tag(h, 3);
                source.hash(h);
                name.hash(h);
            }
        }
    }
}

impl SH for FunctionSourceLocation {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        self.start.hash(h);
        self.end.hash(h);
        self.line.hash(h);
        self.column.hash(h);
        self.character_position.hash(h);
    }
}
impl SH for NativeFunctionSource {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        self.module.hash(h);
        self.location.hash(h);
        self.kind.hash(h);
        self.derivations.hash(h);
    }
}
impl SH for NativeFunctionDerivation {
    fn hash<H: StableHasher>(&self, h: &mut H) {
        let kind: u8 = match self.transform {
            NativeFunctionTransform::Async => 0,
            NativeFunctionTransform::Generator => 1,
            NativeFunctionTransform::SplitRegion => 2,
            NativeFunctionTransform::Monomorph => 3,
            NativeFunctionTransform::CrossModule => 4,
        };
        kind.hash(h);
        self.parent_module.hash(h);
        self.parent.hash(h);
        self.child_module.hash(h);
        self.child.hash(h);
    }
}

#[cfg(test)]
mod family_syntax_tests {
    use super::*;

    #[test]
    fn class_family_syntax_affects_module_hash() {
        let mut module = Module::new("family-origin");
        let original = crate::stable_hash::hash_module(&module);
        module.class_family_syntax = Some(ClassFamilySyntax::default());
        let empty = crate::stable_hash::hash_module(&module);
        assert_ne!(empty, original);
        module
            .class_family_syntax
            .as_mut()
            .unwrap()
            .parents
            .insert("Child".into(), ("./parent".into(), "Base".into()));
        let parent = crate::stable_hash::hash_module(&module);
        assert_ne!(parent, empty);
        module
            .class_family_syntax
            .as_mut()
            .unwrap()
            .exports
            .insert("Base".into(), "Local".into());
        let exported = crate::stable_hash::hash_module(&module);
        assert_ne!(exported, parent);
        module
            .class_family_syntax
            .as_mut()
            .unwrap()
            .writes
            .push((None, "Base".into()));
        assert_ne!(crate::stable_hash::hash_module(&module), exported);
        let before = crate::stable_hash::hash_module(&module);
        module
            .class_family_syntax
            .as_mut()
            .unwrap()
            .run_once_classes
            .insert("Child".into());
        let once = crate::stable_hash::hash_module(&module);
        assert_ne!(before, once);
        module
            .class_family_syntax
            .as_mut()
            .unwrap()
            .module_capability_uses += 1;
        let used = crate::stable_hash::hash_module(&module);
        assert_ne!(once, used);
        module
            .class_family_syntax
            .as_mut()
            .unwrap()
            .names_module_cache = true;
        assert_ne!(used, crate::stable_hash::hash_module(&module));
        assert_eq!(
            crate::stable_hash::hash_module(&module),
            crate::stable_hash::hash_module(&module.clone())
        );
    }
}
