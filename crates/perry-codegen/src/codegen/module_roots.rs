//! The module's own globals as GC roots.
//!
//! A module `var`, a static class field and a class environment slot are
//! written by the module's functions. In an import cycle a dependency calls
//! those functions before this module's body starts, so the registration is
//! part of the module's preparation, not of its body: a value stored into an
//! unregistered global is freed or moved by the next collection.

use std::collections::{BTreeSet, HashMap};

use super::InitChunker;
use crate::expr::class_env::{class_env_registrations, ClassEnvRegistration};
use crate::types::{I32, I64, PTR};

pub(in crate::codegen) struct ModuleRoots {
    globals: Vec<String>,
    class_envs: Vec<ClassEnvRegistration>,
}

impl ModuleRoots {
    pub(in crate::codegen) fn new(
        module_prefix: &str,
        module_globals: &HashMap<u32, String>,
        static_field_globals: &HashMap<(String, String), String>,
        classes: &HashMap<String, &perry_hir::Class>,
        class_ids: &HashMap<String, u32>,
    ) -> Self {
        // Sorted by id for a deterministic emit order. A global of another
        // module (`Module::imported_globals`) is rooted there.
        let own = format!("perry_global_{module_prefix}__");
        let mut entries: Vec<(&u32, &String)> = module_globals
            .iter()
            .filter(|(_, name)| name.starts_with(&own))
            .collect();
        entries.sort_unstable_by_key(|(id, _)| **id);
        let mut globals: Vec<String> = entries.into_iter().map(|(_, n)| n.clone()).collect();
        // Static class-field globals (`@perry_static_<mod>__<Class>__<field>`)
        // hold NaN-boxed any-values just like module globals: when the
        // write-site class-id lookup misses, the global is the ONLY reference.
        // The map can hold one global under several keys (class name + import
        // alias). Cross-module duplicates (defining module + importers) are
        // harmless: GLOBAL_ROOTS tolerates duplicate entries.
        let statics: BTreeSet<&String> = static_field_globals.values().collect();
        globals.extend(statics.into_iter().cloned());
        Self {
            globals,
            class_envs: class_env_registrations(classes, class_ids, static_field_globals),
        }
    }

    /// Number-valued globals are registered too: the root decoder checks the
    /// word before it trusts it.
    pub(super) fn emit(&self, chunker: &mut InitChunker<'_>) {
        for global in &self.globals {
            chunker.roll_if_full();
            let blk = chunker.current_block();
            let addr = blk.ptrtoint(&format!("@{global}"), I64);
            blk.call_void("js_gc_register_global_root", &[(I64, &addr)]);
        }
        // Guarded class environments: hand the runtime their state and slots.
        for env in &self.class_envs {
            chunker.roll_if_full();
            let blk = chunker.current_block();
            let cid = env.cid.to_string();
            blk.call_void(
                "js_class_env_register_state",
                &[(I32, &cid), (PTR, &format!("@{}", env.state))],
            );
            for (index, slot) in &env.slots {
                blk.call_void(
                    "js_class_env_register_slot",
                    &[
                        (I32, &cid),
                        (I32, &index.to_string()),
                        (PTR, &format!("@{slot}")),
                    ],
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "module_roots_tests.rs"]
mod tests;
