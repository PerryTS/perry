//! Which names a module exports at run time: the one test the compiler and the
//! program facts bind an `import x from` by.

use super::{Export, Module};
use std::collections::HashSet;
use std::hash::Hash;

/// Whether module `at` exports `name` (ECMA-262 16.2.1.6.3 ResolveExport):
/// by its own `export { .. }` or `export * as name`, by a re-export of a name
/// its source exports, or through an `export *`, which never forwards
/// `default`. A type-only export binds nothing.
///
/// `module` gives a program module, `source` the module a re-export of `at`
/// names; `None` is a module outside the program, which exports nothing the
/// compiler can bind.
pub fn module_exports_name<'m, K: Clone + Eq + Hash>(
    at: &K,
    name: &str,
    module: &dyn Fn(&K) -> Option<&'m Module>,
    source: &dyn Fn(&K, &str) -> Option<K>,
) -> bool {
    let mut seen: HashSet<(K, String)> = HashSet::new();
    let mut todo = vec![(at.clone(), name.to_string())];
    while let Some((at, name)) = todo.pop() {
        if !seen.insert((at.clone(), name.clone())) {
            continue;
        }
        let Some(m) = module(&at) else { continue };
        for e in &m.exports {
            let next = match e {
                Export::Named { local, exported } => {
                    if *exported == name && !m.is_type_only_export_binding(local) {
                        return true;
                    }
                    continue;
                }
                Export::NamespaceReExport { name: n, .. } => {
                    if *n == name {
                        return true;
                    }
                    continue;
                }
                Export::ReExport {
                    source,
                    imported,
                    exported,
                } if *exported == name => (source, imported),
                Export::ExportAll { source } if name != "default" => (source, &name),
                Export::ReExport { .. } | Export::ExportAll { .. } => continue,
            };
            if let Some(t) = source(&at, next.0) {
                todo.push((t, next.1.clone()));
            }
        }
    }
    false
}

/// Whether `import x from` module `at` binds `x` to the module's namespace
/// object: the module has no `default` export. That is what `require` of an
/// ES module returns (Node.js, "Loading ECMAScript modules using
/// `require()`"), and the CommonJS wrap turns `require('./m')` into such an
/// import.
pub fn default_import_binds_namespace<'m, K: Clone + Eq + Hash>(
    at: &K,
    module: &dyn Fn(&K) -> Option<&'m Module>,
    source: &dyn Fn(&K, &str) -> Option<K>,
) -> bool {
    !module_exports_name(at, "default", module, source)
}
