//! Re-export propagation of the module export maps: `export *`, re-export and
//! named chains, to a fixpoint.

use super::super::*;
use super::edges::{Edge, ModuleEdges};

/// A name a module comes to export.
struct NewExport<'e> {
    module: &'e str,
    name: String,
    /// The module that declares it.
    origin: String,
    /// Its name there (Issue #678): when a re-export renames across a hop
    /// (`export { default as render } from './render.js'`), the consumer must
    /// use `default` as the symbol suffix, not `render`.
    origin_name: String,
    /// The `export *` source it came through (#11275).
    star_source: Option<&'e str>,
}

pub(super) fn propagate(
    modules: &[ModuleEdges],
    all_module_export_origin_names: &mut BTreeMap<String, BTreeMap<String, String>>,
    all_module_exports: &mut BTreeMap<String, BTreeMap<String, String>>,
) {
    // Propagate exports through ExportAll and ReExport chains.
    //
    // #11275: which `export *` source supplied each star-provided entry.
    // An entry copied through `export *` must keep TRACKING its source: the
    // source's own entry can still be refined by a later iteration (its
    // `export { x }` of an imported `x` first records the source module
    // itself as the origin, and only the next pass walks it to the module
    // that declares `x`). Copying once and never revisiting left the barrel
    // pointing at the intermediate module, where `x` is not declared, so
    // the var/function classification missed and importers of the barrel
    // got the intermediate module's zero-arg getter wrapped as a function.
    // Names a module exports explicitly are never recorded here: those
    // shadow `export *` and must not be overwritten.
    // By module, then name.
    let mut star_export_sources: HashMap<&str, HashMap<String, &str>> = HashMap::new();
    // Names each module exports by its own `export { .. }` / `export { .. }
    // from` / `export * as ns`. Those shadow every `export *`; the explicit
    // re-export forms only reach `all_module_exports` inside the loop below,
    // so a star must not claim them in the meantime (and then fight the
    // explicit entry forever).
    let explicit_exports: Vec<HashSet<&str>> = modules
        .iter()
        .map(|module| {
            let name = |edge| match edge {
                // A type-only `export { T }` is erased; it shadows nothing.
                &Edge::Named {
                    type_only: true, ..
                }
                | &Edge::Star { .. } => None,
                Edge::Named { exported, .. } | Edge::From { exported, .. } => {
                    Some(exported.as_str())
                }
                Edge::Namespace { name } => Some(name.as_str()),
            };
            module.exports.iter().filter_map(name).collect()
        })
        .collect();
    let unstarred: HashMap<&str, &str> = modules
        .iter()
        .filter_map(|module| Some((module.path.as_str(), module.unstarred.as_deref()?)))
        .collect();
    loop {
        let mut new_exports: Vec<NewExport> = Vec::new();
        for (module, explicit) in modules.iter().zip(&explicit_exports) {
            let current_exports = all_module_exports.get(&module.path);
            for edge in &module.exports {
                if let Edge::Star {
                    target: Some(source),
                } = edge
                {
                    let Some(source_exports) = all_module_exports.get(source) else {
                        continue;
                    };
                    let current_origin_names = all_module_export_origin_names.get(&module.path);
                    let source_origin_names = all_module_export_origin_names.get(source);
                    let star_sources = star_export_sources.get(module.path.as_str());
                    for (name, origin) in source_exports {
                        // ESM semantics: `export * from "src"` re-exports every
                        // named export EXCEPT `default`. Leaking it made
                        // barrels claim a default binding they never define,
                        // which breaks the #4872 has-default probe that decides
                        // whether a default import can bind to
                        // `perry_fn_<src>__default`.
                        if name == "default"
                            || unstarred.get(source.as_str()) == Some(&name.as_str())
                        {
                            continue;
                        }
                        let current = current_exports.and_then(|e| e.get(name));
                        let claimed_by = star_sources.and_then(|s| s.get(name));
                        // A name this module already exports explicitly (or
                        // that another `export *` claimed first) is not this
                        // star's to supply.
                        let owned_here = !explicit.contains(name.as_str())
                            && match claimed_by {
                                Some(claimed) => claimed == source,
                                None => current.is_none(),
                            };
                        if !owned_here {
                            continue;
                        }
                        // `export * from "src"` doesn't rename: origin_name ==
                        // export_name. But if `src` itself remapped this name
                        // (e.g. `export { default as foo } from './x.js'`),
                        // propagate the deeper origin name across this
                        // transitive hop.
                        let deep_origin_name = source_origin_names
                            .and_then(|m| m.get(name))
                            .unwrap_or(name);
                        let current_origin_name = current_origin_names
                            .and_then(|m| m.get(name))
                            .unwrap_or(name);
                        // #11275: re-copy whenever the source's entry has
                        // moved on since we copied it.
                        if current != Some(origin) || current_origin_name != deep_origin_name {
                            new_exports.push(NewExport {
                                module: &module.path,
                                name: name.clone(),
                                origin: origin.clone(),
                                origin_name: deep_origin_name.clone(),
                                star_source: Some(source),
                            });
                        }
                    }
                }
                let (Edge::From { exported, .. } | Edge::Named { exported, .. }) = edge else {
                    continue;
                };
                for (source, imported) in edge.sources() {
                    let origin = all_module_exports
                        .get(source)
                        .and_then(|exports| exports.get(imported));
                    let Some(origin) = origin else {
                        continue;
                    };
                    if current_exports.and_then(|e| e.get(exported)) == Some(origin) {
                        continue;
                    }
                    // Walk one more hop: if `src` itself remapped `imported` to
                    // a deeper origin name (`src` did its own `export { default
                    // as imported } from "..."`), record THAT deeper name so
                    // the consumer's symbol-suffix resolution skips both hops.
                    let origin_name = all_module_export_origin_names
                        .get(source)
                        .and_then(|m| m.get(imported))
                        .unwrap_or(imported);
                    new_exports.push(NewExport {
                        module: &module.path,
                        name: exported.clone(),
                        origin: origin.clone(),
                        origin_name: origin_name.clone(),
                        star_source: None,
                    });
                }
            }
        }
        if new_exports.is_empty() {
            break;
        }
        for new in new_exports {
            let NewExport {
                module,
                name,
                origin,
                origin_name,
                star_source,
            } = new;
            if let Some(star_source) = star_source {
                // First `export *` to supply a name keeps it; a later star
                // offering the same name is the ambiguous case ESM drops,
                // and letting it overwrite would never reach a fixpoint.
                let claimed = star_export_sources
                    .entry(module)
                    .or_default()
                    .entry(name.clone())
                    .or_insert(star_source);
                if *claimed != star_source {
                    continue;
                }
            }
            all_module_exports
                .entry(module.to_owned())
                .or_default()
                .insert(name.clone(), origin);
            // Only record the origin-name entry when it actually differs
            // from the export name (the common identity case is implicit:
            // the codegen helper falls back to the imported name when no
            // entry is present). This keeps the map sparse and easy to
            // reason about. A refined entry (#11275) can also move back to
            // the identity case, so drop a stale rename then.
            if origin_name != name {
                all_module_export_origin_names
                    .entry(module.to_owned())
                    .or_default()
                    .insert(name, origin_name);
            } else if let Some(names) = all_module_export_origin_names.get_mut(module) {
                names.remove(&name);
            }
        }
    }
}
