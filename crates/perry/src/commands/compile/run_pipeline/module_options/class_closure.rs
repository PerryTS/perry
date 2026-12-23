//! The transitive closure of the classes a module imports: field and return
//! types, and parents.

use super::*;

/// The key of `class` where a module reaches it only as the parent of a class
/// it imports. Under its own name it would be the class the module means by a
/// built-in of that name (`import { Readable } from "node:stream"`, #17836), so
/// such a name gets a key no source can spell. `None`: the name serves.
fn unnamed_parent_key(
    hir_module: &perry_hir::Module,
    class: &perry_hir::Class,
    ref_name: &str,
    source_prefix: &str,
) -> Option<String> {
    // A class this module declares owns its name, and codegen keeps an
    // import of that name out of the table.
    let declared = hir_module.classes.iter().any(|own| own.name == ref_name);
    (perry_hir::analysis::may_name_builtin_class(ref_name) && !declared).then(|| {
        perry_codegen::namespace_member_class_key(
            &format!("unnamed parent {source_prefix}"),
            &class.name,
        )
    })
}

pub(super) fn close(
    env: &ModuleOptionsEnv<'_>,
    hir_module: &perry_hir::Module,
    imported_classes: &mut Vec<perry_codegen::ImportedClass>,
) {
    let ModuleOptionsEnv {
        all_module_export_origin_names,
        all_module_exports,
        class_canonical_path,
        class_proven_this_methods,
        class_proven_this_tower_methods,
        ctx,
        exported_classes,
        native_module_paths_by_prefix,
        ..
    } = *env;
    // Do not augment type-only interface consumers with every exported
    // class in the program (the old issue #240 fallback). Dynamic method
    // calls and method-as-value reads now resolve through the runtime's
    // class-vtable registry; copying all class metadata here multiplied
    // unrelated consumer IR and object size by the whole program.

    // Transitive class closure: pull in classes referenced by fields,
    // declared call results, and parents of already-imported classes.
    // Without the field side of this, a
    // chain like `vm.viewport.scroll.scrollTop` (where vm is
    // `EditorViewModel`, `viewport: ViewportManager`, `scroll:
    // ScrollController`) breaks at the first hop because only
    // `EditorViewModel` lives in `imported_classes` for this
    // module — `receiver_class_name` can't walk through
    // `viewport.scroll` because `ViewportManager` isn't in
    // `class_table` and its field types are unknown. Closing
    // over field types lets `PropertyGet` recursion resolve
    // the receiver class at every step of the chain.
    let mut visited_imports: std::collections::HashSet<String> =
        imported_classes.iter().map(|ic| ic.name.clone()).collect();
    // Issue #26 / #321: a class's `extends` parent must be resolved in
    // the CHILD's own source module — same-named classes in different
    // modules (effect's `Type` in SchemaAST.ts vs ParseResult.ts) are
    // distinct. The by-NAME `visited_imports` dedup above would import
    // only the first `Type` seen and skip the SchemaAST one, so
    // SchemaAST's `OptionalType extends Type` chain loses its real
    // parent's fields. Track parent additions by (path, name) identity
    // so the correct-module parent is pulled in even when its bare
    // name was already visited. Codegen's prefix-disambiguated parent
    // resolver then picks the right one.
    let mut visited_parent_paths: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    // Worklist of INDICES into `imported_classes` (not names): a name
    // can map to several entries (same-named cross-module classes,
    // refs #26), so we must process the exact entry we added, not the
    // first by-name match.
    let mut closure_worklist: Vec<usize> = (0..imported_classes.len()).collect();
    while let Some(idx) = closure_worklist.pop() {
        if idx >= imported_classes.len() {
            continue;
        }
        let field_types_clone = imported_classes[idx].field_types.clone();
        let method_return_types_clone: Vec<perry_hir::types::Type> = imported_classes[idx]
            .method_return_types
            .iter()
            .chain(imported_classes[idx].static_method_return_types.iter())
            .chain(imported_classes[idx].getter_return_types.iter())
            .cloned()
            .collect();
        let parent_name_clone = imported_classes[idx].parent_name.clone();
        let child_source_prefix = imported_classes[idx].source_prefix.clone();
        let child_src_path = native_module_paths_by_prefix.get(&child_source_prefix);
        // A member heritage (`class X extends ns.Base`) names a property,
        // so its trailing name may be any module's class; a bare name
        // resolves in the child's own scope. A bare global (`extends
        // Error`) lowers to a read of the global object, like
        // `globalThis.Error`, and both mean the global.
        let child_heritage_is_member = child_src_path
            .and_then(|path| ctx.native_modules.get(path))
            .and_then(|module| {
                module
                    .classes
                    .iter()
                    .find(|class| class.name == imported_classes[idx].name)
            })
            .is_some_and(|class| match class.extends_expr.as_deref() {
                Some(
                    perry_hir::Expr::PropertyGet { object, .. }
                    | perry_hir::Expr::IndexGet { object, .. }
                    | perry_hir::Expr::RegionOut { object, .. },
                ) => !matches!(object.as_ref(), perry_hir::Expr::GlobalGet(_)),
                _ => false,
            });
        // Issue #485: include the class's parent in the transitive
        // closure too. Without this, `import { Sub } from 'pkg'` where
        // `Sub extends Base` (and Base lives in another file inside
        // the same package) leaves Base unimported on this side, so
        // codegen builds Sub's per-class shape with zero parent-field
        // contribution. Sub instances allocate too few inline slots
        // and the parent's cross-module ctor's `this.field = …`
        // writes overflow the object header — `f.field` reads
        // undefined on the importing side.
        //
        // `is_parent_ref` marks the entry that came from `extends`
        // (vs a field or return-type reference): parent refs get
        // path-aware resolution + (path,name) dedup so the
        // correct-module parent is imported even past the bare-name
        // dedup. Other refs keep the legacy by-name behavior because
        // codegen's class dispatch table is still name-keyed.
        let mut named_refs = std::collections::BTreeSet::new();
        for ty in field_types_clone
            .iter()
            .chain(method_return_types_clone.iter())
        {
            collect_named_class_refs(ty, &mut named_refs);
        }
        let refs: Vec<(String, bool)> = named_refs
            .into_iter()
            .map(|name| (name, false))
            .chain(parent_name_clone.into_iter().map(|name| (name, true)))
            .collect();
        for (ref_name, is_parent_ref) in refs {
            // #10356, second registration path. The implicit
            // import-walk loop below is not the only way a class the
            // importer never named gets registered under its bare name:
            // this transitive closure pulls in whatever an imported
            // class's FIELD and RETURN types mention. OpenCode's
            // `OpencodeClient` carries `get request(): Request`, so
            // `import { OpencodeClient }` registered `Request` here and
            // `new Request(url, init)` in the importer built the SDK's
            // `class Request extends HeyApiClient` instead of the global.
            //
            // A parent ref is exempt: `class Sub extends Request` really
            // does need its parent's layout registered (#485 — too few
            // inline slots otherwise), and parent refs already resolve
            // path-aware in the child's own module (#26/#321). It is
            // registered under a key of its own (`unnamed_parent_key`).
            if !is_parent_ref && perry_hir::analysis::may_name_builtin_class(&ref_name) {
                continue;
            }
            // Resolve the type name in the declaring class's own
            // module before falling back to the legacy global lookup.
            // This includes erased `import type { Result as Local }`
            // bindings, but only consumes their class metadata: it
            // does not create a value binding or module-init edge.
            let scoped_found = child_src_path.and_then(|child_path| {
                let module = ctx.native_modules.get(child_path)?;
                if let Some(class) = module.classes.iter().find(|class| class.name == ref_name) {
                    let canonical_path = class_canonical_path
                        .get(&(class as *const perry_hir::Class as usize))
                        .cloned()
                        .unwrap_or_else(|| child_path.to_string_lossy().into_owned());
                    return Some((canonical_path, class));
                }
                module.imports.iter().find_map(|import| {
                    if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
                        return None;
                    }
                    let resolved_path = import.resolved_path.as_ref()?;
                    import.specifiers.iter().find_map(|specifier| {
                        let (exported_name, local_name) = match specifier {
                            perry_hir::ImportSpecifier::Named { imported, local } => {
                                (imported.as_str(), local.as_str())
                            }
                            perry_hir::ImportSpecifier::Default { local } => {
                                ("default", local.as_str())
                            }
                            perry_hir::ImportSpecifier::Namespace { .. } => return None,
                        };
                        if local_name != ref_name {
                            return None;
                        }
                        let origin_path = all_module_exports
                            .get(resolved_path)
                            .and_then(|exports| exports.get(exported_name))
                            .cloned()
                            .unwrap_or_else(|| resolved_path.clone());
                        let origin_name = all_module_export_origin_names
                            .get(resolved_path)
                            .and_then(|names| names.get(exported_name))
                            .cloned()
                            .unwrap_or_else(|| exported_name.to_string());
                        let class = exported_classes
                            .get(&(origin_path.clone(), origin_name.clone()))
                            .or_else(|| {
                                exported_classes
                                    .get(&(origin_path.clone(), exported_name.to_string()))
                            })
                            .or_else(|| {
                                exported_classes
                                    .get(&(resolved_path.clone(), exported_name.to_string()))
                            })?;
                        let canonical_path = class_canonical_path
                            .get(&(*class as *const perry_hir::Class as usize))
                            .cloned()
                            .unwrap_or(origin_path);
                        Some((canonical_path, *class))
                    })
                })
            });
            // Issue #489: pick the canonical defining path for the
            // parent class (where `class N { ... }` actually lives)
            // rather than the first BTreeMap match by name (which
            // can be a re-export barrel). Without this, drizzle's
            // `MySqlPreparedQuery extends QueryPromise` chain pulls
            // QueryPromise in under `drizzle-orm/index.js` (because
            // `index.js` does `export * from "./query-promise.js"`
            // and sorts before `query-promise.js`), and the dispatch
            // table emits `perry_method_<index_js>__QueryPromise__then`
            // — undefined symbol at link time.
            //
            // Issue #26: for a parent ref, prefer the same-named class
            // in the CHILD's own source module before any global match.
            // A bare parent named like a global that the child's module
            // neither declares nor imports IS that global
            // (`class MissingCredentialError extends Error`). Binding it
            // by name to another module's exported `class Error` made
            // `super(message)` run that class's constructor.
            let global_parent = is_parent_ref
                && !child_heritage_is_member
                && perry_hir::analysis::is_global_intrinsic_value_name(&ref_name);
            let found = scoped_found.or_else(|| {
                if global_parent {
                    return None;
                }
                exported_classes
                    .iter()
                    .find(|((path, cname), class)| {
                        cname == &ref_name
                            && class_canonical_path
                                .get(&(**class as *const perry_hir::Class as usize))
                                .map(|canonical| canonical == path)
                                .unwrap_or(true)
                    })
                    .or_else(|| {
                        exported_classes
                            .iter()
                            .find(|((_, cname), _)| cname == &ref_name)
                    })
                    .map(|((path, _), class)| {
                        // `exported_classes` deliberately carries alias
                        // entries stamped under barrel paths. Selecting
                        // one is valid for scope resolution, but symbols
                        // still live in the defining module.
                        let canonical_path = class_canonical_path
                            .get(&(*class as *const perry_hir::Class as usize))
                            .cloned()
                            .unwrap_or_else(|| path.clone());
                        (canonical_path, *class)
                    })
            });
            let mut parent_key = None;
            // Dedup: parent refs key on (resolved_path, name) so a
            // distinct same-named parent in another module is still
            // imported; all other refs key on name only (legacy).
            if is_parent_ref {
                if let Some((src_path, class)) = &found {
                    let source_prefix = compute_module_prefix(
                        src_path,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    );
                    let effective_name = if ref_name != class.name {
                        ref_name.as_str()
                    } else {
                        class.name.as_str()
                    };
                    // The initial import walk may already contain this
                    // exact canonical class. A barrel-local child
                    // extending a re-exported parent must not append a
                    // second copy under the barrel path: the later
                    // duplicate would overwrite the correct ctor in
                    // codegen's name-keyed map (OpenTUI's index.node.js
                    // / chunk-node BoxRenderable shape).
                    // A plain child finds no parent under a namespace's key,
                    // and would take the built-in of that name.
                    let plain_child = imported_classes[idx].namespace.is_none()
                        && perry_hir::analysis::may_name_builtin_class(effective_name);
                    if imported_classes.iter().any(|imported| {
                        !(plain_child && imported.namespace.is_some())
                            && imported.source_prefix == source_prefix
                            && imported.name == class.name
                            && imported.local_alias.as_deref().unwrap_or(&imported.name)
                                == effective_name
                    }) {
                        visited_parent_paths.insert((src_path.clone(), ref_name.clone()));
                        continue;
                    }
                    parent_key = unnamed_parent_key(hir_module, class, &ref_name, &source_prefix);
                    if parent_key.is_some() && imported_classes[idx].namespace.is_none() {
                        // The child finds its parent under the same key; a
                        // namespace member looks in its namespace.
                        imported_classes[idx].parent_name = parent_key.clone();
                    }
                    if !visited_parent_paths.insert((src_path.clone(), ref_name.clone())) {
                        continue;
                    }
                    // Already have an entry under this name from a
                    // DIFFERENT module: still add this (path,name)
                    // variant so codegen can disambiguate, but skip
                    // re-pushing to the worklist by name below.
                } else {
                    continue;
                }
            } else if visited_imports.contains(&ref_name) {
                continue;
            }
            if let Some((src_path, class)) = found {
                let class_prefix = compute_module_prefix(
                    &src_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                );
                // Issue #485: when the child's `parent_name` doesn't
                // match the source class's `class.name` (because the
                // parent was imported via a rename — `import { Base
                // as HBase } from './base.js'` or
                // `export { Base as HBase }` on the source side),
                // expose the stub under the alias the child knows.
                // Without this, codegen's `imported_class_stubs`
                // would register the parent under "Base" while the
                // child's `extends_name` is "HBase", and the
                // packed-keys / slot-index walker fails to traverse
                // the chain.
                let alias =
                    parent_key.or_else(|| (ref_name != class.name).then(|| ref_name.clone()));
                imported_classes.push(imported_class_from_hir(
                    class,
                    class_prefix,
                    alias,
                    proven_this_methods_for_import(class, &class_proven_this_methods),
                    proven_this_methods_for_import(class, &class_proven_this_tower_methods),
                ));
                visited_imports.insert(ref_name.clone());
                // Process the entry we just pushed (by index, so a
                // same-named distinct-module class isn't skipped). Refs #26.
                closure_worklist.push(imported_classes.len() - 1);
            }
        }
    }
}
