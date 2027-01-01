//! A callable worker owns its builders. Only owned fields leave its thread.
use super::*;
use crate::function::OwnedFunction;

#[derive(Clone)]
pub(crate) struct CallableModuleInput {
    target: String,
    prefix: String,
    fp: FpFlags,
    worker: bool,
    local_exec: bool,
    preserve_none: HashSet<String>,
    pub(crate) infos: crate::fn_info::FnInfoState,
    effects: Arc<crate::gc_call_effects::GcEffects>,
}
pub(crate) struct CallableModuleOutput {
    functions: Vec<OwnedFunction>,
    declarations: Vec<(String, String)>,
    globals: Vec<String>,
    birth_tables: Vec<String>,
    constants: Vec<String>,
    /// The content of each `add_string_constant` line, by its name here.
    literals: HashMap<String, String>,
    birth_table_count: u32,
    metadata_count: u32,
    alias_scopes: Vec<u32>,
    coalesced: HashMap<String, String>,
    records: Vec<NativeRepRecord>,
    infos: crate::fn_info::FnInfoState,
}
impl CallableModuleInput {
    pub(crate) fn module(&self) -> LlModule {
        let mut module = LlModule::new_with_fp_flags(&self.target, self.fp);
        module.callable_worker = true;
        module.program_has_worker = self.worker;
        module.local_exec_tls = self.local_exec;
        module.set_symbol_prefix(&self.prefix);
        module.set_preserve_none_fns(self.preserve_none.iter().cloned());
        module.set_gc_effects(Arc::clone(&self.effects));
        *module.fn_infos.borrow_mut() = self.infos.clone();
        module
    }
}
impl LlModule {
    pub(crate) fn callable_input(&self) -> CallableModuleInput {
        CallableModuleInput {
            target: self.target_triple.clone(),
            prefix: self.symbol_prefix.clone(),
            fp: self.fp_flags,
            worker: self.program_has_worker,
            local_exec: self.local_exec_tls,
            preserve_none: self.preserve_none_fns.borrow().clone(),
            infos: self.fn_infos.borrow().clone(),
            effects: self.gc_effects(),
        }
    }
    pub(crate) fn into_callable_output(self) -> CallableModuleOutput {
        assert!(
            self.metadata_lines.is_empty(),
            "callable emitted module metadata"
        );
        let functions = self
            .functions
            .into_iter()
            .map(LlFunction::into_owned)
            .collect();
        CallableModuleOutput {
            functions,
            declarations: self.declarations,
            globals: self.globals,
            birth_tables: self.birth_tables,
            constants: self.string_constants,
            literals: self
                .literal_names
                .into_iter()
                .map(|(value, name)| (name, value))
                .collect(),
            birth_table_count: self.birth_table_counter,
            metadata_count: self.next_metadata_id - 1,
            alias_scopes: self.buffer_alias_scopes,
            coalesced: self.coalesced_definitions,
            records: self.native_rep_records,
            infos: Rc::try_unwrap(self.fn_infos)
                .unwrap_or_else(|_| panic!("worker info authority escaped"))
                .into_inner(),
        }
    }
    /// Returns the renames, for what the worker recorded outside its module.
    pub(crate) fn merge_callable(
        &mut self,
        output: CallableModuleOutput,
        input: &CallableModuleInput,
        mut symbols: HashMap<String, String>,
    ) -> crate::codegen::callable_reloc::Relocations {
        use crate::codegen::callable_reloc::Relocations;
        let mut reloc = Relocations::new(self.birth_table_counter, self.next_metadata_id - 1);
        // A literal another group already brought keeps its one definition.
        let mut repeated = HashSet::new();
        for line in &output.constants {
            let Some(name) = global_symbol_name(line).map(|name| name.trim_start_matches('@'))
            else {
                continue;
            };
            if let Some(value) = output.literals.get(name) {
                let hash = crate::strings::fnv1a(value.as_bytes());
                let (merged, new) = self.literal_name(value, hash);
                if !new {
                    repeated.insert(name.to_string());
                }
                symbols.insert(name.to_string(), merged);
            }
        }
        for name in &output.birth_tables {
            reloc.add_birth_table(name, &mut symbols);
        }
        reloc.symbols = symbols;
        for f in output.functions {
            let mut f = f.into_builder();
            f.relocate_callable(&reloc);
            f.resolve_callable_preinline(|name| self.function_estimated_ir_bytes(name));
            self.add_outlined_helper(f);
        }
        for (name, mut line) in output.declarations {
            if !self.is_declared(&name) {
                self.declared_names.insert(name.clone());
                reloc.text(&mut line);
                self.declarations.push((name, line));
            }
        }
        let mut coalesced = output.coalesced;
        for mut line in output.globals {
            let name =
                global_symbol_name(&line).map(|name| name.trim_start_matches('@').to_string());
            if let Some((name, mut definition)) =
                name.and_then(|name| coalesced.remove(&name).map(|line| (name, line)))
            {
                reloc.text(&mut definition);
                let mut name = name;
                reloc.symbol(&mut name);
                self.add_coalesced_global(&name, definition);
            } else {
                reloc.text(&mut line);
                if is_external_global(&line) {
                    self.add_external_declaration(line);
                } else {
                    self.globals.push(line);
                }
            }
        }
        for mut line in output.constants {
            if global_symbol_name(&line)
                .is_some_and(|name| repeated.contains(name.trim_start_matches('@')))
            {
                continue;
            }
            reloc.text(&mut line);
            self.string_constants.push(line);
        }
        self.birth_table_counter += output.birth_table_count;
        let metadata_base = self.next_metadata_id - 1;
        self.buffer_alias_scopes
            .extend(output.alias_scopes.into_iter().map(|id| id + metadata_base));
        self.next_metadata_id += output.metadata_count;
        let mut records = output.records;
        for record in &mut records {
            reloc.text(&mut record.llvm_value);
        }
        // The worker's bodies are complete: the owning module's retention
        // policy decides whether their records are kept.
        self.publish_native_rep_records(records);
        self.fn_infos
            .borrow_mut()
            .merge_callable(&input.infos, output.infos);
        reloc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A site global is named by its function, so groups cannot clash and the
    /// merge leaves it alone. A birth table still carries a number.
    #[test]
    fn callable_merge_numbers_birth_tables_only() {
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        let input = module.callable_input();
        for function in ["f", "g"] {
            let mut local = input.module();
            local.add_site_global(format!("@perry_ic_{function}__0 = private global ptr null"));
            local.add_site_global("@perry_births_h_0 = private constant [1 x i32] [i32 7]".into());
            local.add_site_global(
                "@perry_births_h_0_captures = private constant [1 x i32] [i32 1]".into(),
            );
            local.birth_table_counter = 1;
            let f = local.define_function(function, crate::types::VOID, vec![]);
            f.create_block("entry").emit_raw(format!(
                "; @perry_ic_{function}__0, @perry_births_h_0, @perry_births_h_0_captures"
            ));
            module.merge_callable(local.into_callable_output(), &input, HashMap::new());
        }
        module.check_sites().unwrap();
        let ir = module.to_ir();
        assert!(ir.contains("; @perry_ic_f__0, @perry_births_h_0, @perry_births_h_0_captures"));
        assert!(ir.contains("; @perry_ic_g__0, @perry_births_h_1, @perry_births_h_1_captures"));
    }

    #[test]
    fn two_sites_with_one_name_fail_the_build() {
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        module.add_site_global("@perry_ic_f__0 = private global ptr null".into());
        module.add_site_global("@perry_ic_f__1 = private global ptr null".into());
        module.check_sites().unwrap();
        // The same name as a site that lost its ordinal would give.
        module.add_site_global("@perry_ic_f__0 = private global ptr null".into());
        let error = module.check_sites().unwrap_err().to_string();
        assert!(error.contains("@perry_ic_f__0 twice"), "{error}");
    }

    #[test]
    fn two_sites_with_one_operand_fail_the_build() {
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        for function in ["f", "g"] {
            let f = module.define_function(function, crate::types::VOID, vec![]);
            assert_eq!((f.next_site(), f.next_site()), (0, 1));
        }
        module.check_sites().unwrap();
        // Two bodies of one symbol claim the same ordinals.
        let twin = module.define_function("f", crate::types::VOID, vec![]);
        twin.next_site();
        let error = module.check_sites().unwrap_err().to_string();
        assert!(error.contains("one of them in f"), "{error}");
    }

    #[test]
    fn two_closure_bodies_with_one_name_fail_the_build() {
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        let [f, g] = ["perry_closure_m__..f", "perry_closure_m__..g"];
        module.define_function(f, crate::types::VOID, vec![]);
        module.define_function(g, crate::types::VOID, vec![]);
        module.check_sites().unwrap();
        module.define_function(f, crate::types::VOID, vec![]);
        let error = module.check_sites().unwrap_err().to_string();
        assert!(
            error.contains(&format!("the function {f} twice")),
            "{error}"
        );
    }

    /// Literals are named by content, so groups that share one share its name
    /// already. The merge keeps one definition, and every function still names
    /// the literal it named, also when the merge has to rename it.
    #[test]
    fn callable_merge_keeps_one_literal_per_content() {
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        // Holds the digits of "shared", so the merge has to rename it.
        let hash = crate::strings::fnv1a(b"shared");
        let (taken, _) = module.literal_name("other", hash);
        let input = module.callable_input();
        let mut own_names = Vec::new();
        for own in ["one", "two"] {
            let mut local = input.module();
            let (shared, _) = local.add_string_constant("shared");
            assert_eq!(shared, taken, "the group cannot know the clash");
            let (own_name, _) = local.add_string_constant(own);
            let f = local.define_function(format!("f_{own}"), crate::types::VOID, vec![]);
            f.create_block("entry")
                .emit_raw(format!("; {own} uses @{shared}, @{own_name},"));
            own_names.push(own_name);
            module.merge_callable(local.into_callable_output(), &input, HashMap::new());
        }
        let (merged, new) = module.literal_name("shared", hash);
        assert!(!new);
        assert_ne!(merged, taken);
        let ir = module.to_ir();
        assert_eq!(ir.matches("c\"shared\\00\"").count(), 1, "{ir}");
        assert_eq!(ir.matches(&format!("@{merged} = ")).count(), 1, "{ir}");
        for (own, name) in ["one", "two"].into_iter().zip(own_names) {
            assert_eq!(ir.matches(&format!("@{name} = ")).count(), 1, "{ir}");
            assert!(
                ir.contains(&format!("; {own} uses @{merged}, @{name},")),
                "{ir}"
            );
        }
    }

    #[test]
    fn callable_merge_preserves_alias_ids_and_coalesced_definitions() {
        for target in ["x86_64-unknown-linux-gnu", "arm64-apple-macosx"] {
            let mut module = LlModule::new(target);
            let mut scopes = module.buffer_alias_scope_allocator();
            assert_eq!(scopes.allocate(), 1);
            module.commit_buffer_alias_scopes(scopes);
            let input = module.callable_input();
            for _ in 0..2 {
                let mut local = input.module();
                let mut scopes = local.buffer_alias_scope_allocator();
                let id = scopes.allocate();
                local.commit_buffer_alias_scopes(scopes);
                let f = local.define_function(
                    format!("f{}", module.function_count()),
                    crate::types::VOID,
                    vec![],
                );
                f.create_block("entry").emit_raw(format!(
                    "; scope !alias.scope !{}, !noalias !{}",
                    id + 1,
                    id + 2
                ));
                local.add_coalesced_global("shared", "@shared = weak_odr global i32 7".into());
                module.merge_callable(local.into_callable_output(), &input, HashMap::new());
            }
            assert_eq!(module.buffer_alias_scopes(), &[1, 4, 7]);
            assert_eq!(module.next_metadata_id, 10);
            let ir = module.to_ir();
            assert!(ir.contains("!alias.scope !5, !noalias !6"));
            assert!(ir.contains("!alias.scope !8, !noalias !9"));
            assert_eq!(ir.matches("@shared = weak_odr").count(), 1);
            assert_eq!(
                ir.matches("$shared = comdat any").count(),
                usize::from(!target.contains("apple"))
            );
        }
    }
}
