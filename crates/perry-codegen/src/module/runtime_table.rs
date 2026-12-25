//! The runtime's declarations, shared by the modules of a compilation.
//!
//! Every module may call any of ~4,600 runtime functions, and prints a
//! `declare` for the few its text names. The table is a function of the
//! target, a few process switches and the linked archive's call-effect table,
//! so it is built once and each module refers to it.
use super::LlModule;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// `(name, "declare ..." line)` in declaration order, with an index by name.
#[derive(Default, PartialEq)]
pub(crate) struct RuntimeDeclarations {
    pub(super) lines: Vec<(String, String)>,
    index: HashMap<String, u32>,
    /// The external data the runtime defines for every module, one line each.
    globals: Vec<String>,
}

impl RuntimeDeclarations {
    pub(super) fn position(&self, name: &str) -> Option<usize> {
        self.index.get(name).map(|&i| i as usize)
    }

    pub(super) fn line(&self, name: &str) -> Option<&str> {
        self.position(name).map(|i| self.lines[i].1.as_str())
    }
}

/// Everything `declare` may read besides the module's effect table.
type Conditions = (String, bool, Vec<bool>);

impl LlModule {
    /// Give this module, which declares nothing yet, what `declare` declares.
    /// `conditions` names every process switch `declare` reads.
    pub(crate) fn install_runtime_declarations(
        &mut self,
        conditions: Vec<bool>,
        declare: fn(&mut LlModule),
    ) {
        assert!(
            self.declarations.is_empty(),
            "the runtime table comes first"
        );
        type Entry = (
            Conditions,
            Arc<crate::gc_call_effects::GcEffects>,
            Arc<RuntimeDeclarations>,
        );
        static LATEST: Mutex<Option<Entry>> = Mutex::new(None);
        let effects = self.gc_effects();
        let (triple, local_exec) = (self.target_triple.clone(), self.local_exec_tls);
        let build = || {
            let mut scratch = LlModule::new(triple.clone());
            scratch.local_exec_tls = local_exec;
            scratch.set_gc_effects(effects.clone());
            declare(&mut scratch);
            let lines = scratch.declarations;
            let index = lines
                .iter()
                .enumerate()
                .map(|(i, (name, _))| (name.clone(), i as u32))
                .collect();
            RuntimeDeclarations {
                lines,
                index,
                globals: scratch.globals,
            }
        };
        let conditions = (triple.clone(), local_exec, conditions);
        let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        let known = latest
            .as_ref()
            .filter(|(c, e, _)| *c == conditions && Arc::ptr_eq(e, &effects))
            .map(|(_, _, table)| table.clone());
        let table = match known {
            Some(table) => {
                debug_assert!(
                    *table == build(),
                    "the runtime declarations read a switch their conditions do not name"
                );
                table
            }
            None => {
                let table = Arc::new(build());
                *latest = Some((conditions, effects.clone(), table.clone()));
                table
            }
        };
        self.globals.extend(table.globals.iter().cloned());
        self.runtime_declarations = table;
    }
}
