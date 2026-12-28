//! Re-export propagation of exported function signature facts: parameter
//! counts, rest parameters and what the function does with `arguments` and
//! `this`.

use super::super::*;
use super::edges::{Edge, ModuleEdges};
use super::{Tables, of_module};

/// What a key comes to hold: the parameter count, whether there is a rest
/// parameter, the key it was copied from, and whether an explicit binding
/// named it.
type Signature = (usize, bool, (String, String), bool);

pub(super) fn propagate_signatures(modules: &[ModuleEdges], tables: &mut Tables) {
    let Tables {
        exported_func_param_counts,
        exported_func_has_rest,
        exported_func_synthetic_arguments,
        exported_func_rest_and_arguments,
        exported_func_receivers,
        ..
    } = tables;
    // Also propagate exported_func_param_counts AND exported_func_has_rest
    // through ExportAll/ReExport/Named chains.
    //
    // Drizzle-sqlite blocker: pre-fix the rest-only table only carried entries
    // for the SOURCE module of the function declaration (e.g.
    // `drizzle-orm/better-sqlite3/driver.js::drizzle`), so when a downstream
    // module re-exported it via `export * from "./driver.js"` (the canonical
    // npm-package barrel pattern in `drizzle-orm/better-sqlite3/index.js`),
    // the re-exported entry was never written. Consumers importing `drizzle`
    // from `"drizzle-orm/better-sqlite3"` (resolving to index.js) looked up
    // `(index.js, "drizzle")` in `exported_func_has_rest`, missed → no rest
    // bundling at the call site → `function drizzle(...params)` ran with
    // `params` as raw f64 args instead of a bundled array → `params[0]`
    // indexed into a non-array and read undefined. Symptom: `drizzle(sqlite)`
    // saw `params[0] === undefined`, took the `params[0] === void 0` branch
    // and constructed a fresh `new Client()` (heap wrapper, NOT the
    // small-handle Database the user passed), and every downstream
    // `this.client.prepare(...)` failed with `prepare is not a function`.
    // Refs #645 deeper followup, #488.
    //
    // An explicit `ReExport`/`Named` binding shadows a same-named `export *`,
    // whatever the iteration or entry order, and every flag of a key comes
    // from the one source it resolves to.
    let mut star_keys: BTreeSet<(String, String)> = BTreeSet::new();
    loop {
        let mut new_func_entries: BTreeMap<(String, String), Signature> = BTreeMap::new();
        for module in modules {
            let has_rest = |source_key: &(String, String)| {
                let has_rest = exported_func_has_rest.get(source_key);
                has_rest.copied().unwrap_or(false)
            };
            for edge in &module.exports {
                match edge {
                    Edge::Star {
                        target: Some(source),
                    } => {
                        for (func_name, &param_count) in
                            of_module(exported_func_param_counts, source)
                        {
                            let key = (module.path.clone(), func_name.clone());
                            if !exported_func_param_counts.contains_key(&key) {
                                let source_key = (source.clone(), func_name.clone());
                                let has_rest = has_rest(&source_key);
                                new_func_entries.entry(key).or_insert((
                                    param_count,
                                    has_rest,
                                    source_key,
                                    false,
                                ));
                            }
                        }
                    }
                    Edge::From { exported, .. } | Edge::Named { exported, .. } => {
                        for (source, imported) in edge.sources() {
                            let source_key = (source.clone(), imported.clone());
                            let Some(&param_count) = exported_func_param_counts.get(&source_key)
                            else {
                                continue;
                            };
                            let key = (module.path.clone(), exported.clone());
                            if !exported_func_param_counts.contains_key(&key)
                                || star_keys.contains(&key)
                            {
                                let has_rest = has_rest(&source_key);
                                new_func_entries
                                    .insert(key, (param_count, has_rest, source_key, true));
                            }
                        }
                    }
                    Edge::Star { target: None } | Edge::Namespace { .. } => {}
                }
            }
        }
        if new_func_entries.is_empty() {
            break;
        }
        for (key, (param_count, has_rest, src, explicit)) in new_func_entries {
            exported_func_param_counts.insert(key.clone(), param_count);
            if has_rest {
                exported_func_has_rest.insert(key.clone(), true);
            } else {
                exported_func_has_rest.remove(&key);
            }
            match exported_func_receivers.get(&src).copied() {
                Some(receiver) => exported_func_receivers.insert(key.clone(), receiver),
                None => exported_func_receivers.remove(&key),
            };
            for flags in [
                &mut *exported_func_synthetic_arguments,
                &mut *exported_func_rest_and_arguments,
            ] {
                if flags.contains(&src) {
                    flags.insert(key.clone());
                } else {
                    flags.remove(&key);
                }
            }
            if explicit {
                star_keys.remove(&key);
            } else {
                star_keys.insert(key);
            }
        }
    }
}
