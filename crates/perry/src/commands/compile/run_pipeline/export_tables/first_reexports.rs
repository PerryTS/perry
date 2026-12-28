//! Re-export propagation of the tables whose first entry for a name stands:
//! exported classes and function return types.

use super::super::*;
use super::edges::{Edge, ModuleEdges};
use super::of_module;

/// Propagate the entries of `table` through ExportAll/ReExport/Named chains.
pub(super) fn propagate<V: Clone>(
    modules: &[ModuleEdges],
    table: &mut BTreeMap<(String, String), V>,
) {
    loop {
        let mut new_entries: Vec<((String, String), V)> = Vec::new();
        for module in modules {
            let mut offer = |name: &String, value: &V| {
                let key = (module.path.clone(), name.clone());
                if !table.contains_key(&key) {
                    new_entries.push((key, value.clone()));
                }
            };
            for edge in &module.exports {
                match edge {
                    Edge::Star {
                        target: Some(source),
                    } => {
                        for (name, value) in of_module(table, source) {
                            offer(name, value);
                        }
                    }
                    Edge::From { exported, .. } | Edge::Named { exported, .. } => {
                        for (source, imported) in edge.sources() {
                            if let Some(value) = table.get(&(source.clone(), imported.clone())) {
                                offer(exported, value);
                            }
                        }
                    }
                    Edge::Star { target: None } | Edge::Namespace { .. } => {}
                }
            }
        }
        if new_entries.is_empty() {
            break;
        }
        for (key, value) in new_entries {
            table.insert(key, value);
        }
    }
}
