//! Which names a module exports at run time: the one test the compiler and the
//! program facts bind an `import x from` by.

use super::{Export, ImportSpecifier, Module};
use std::collections::HashMap;
use std::hash::Hash;

/// What an exported name is once TypeScript has erased the types.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Meaning {
    Value,
    Type,
}

/// A lookup over the program: `module` gives a program module, `source` the
/// module a specifier in it names, and `seen` the answer for every name asked.
struct Lookup<'s, 'm, K> {
    module: &'s dyn Fn(&K) -> Option<&'m Module>,
    source: &'s dyn Fn(&K, &str) -> Option<K>,
    seen: HashMap<(K, String), Option<Meaning>>,
}

impl<K: Clone + Eq + Hash> Lookup<'_, '_, K> {
    fn meaning(&mut self, at: &K, name: &str) -> Option<Meaning> {
        let key = (at.clone(), name.to_string());
        if let Some(known) = self.seen.get(&key) {
            return *known;
        }
        // A name that leads back to itself is exported by none of its modules.
        self.seen.insert(key.clone(), None);
        let found = self.find(at, name);
        self.seen.insert(key, found);
        found
    }

    fn find(&mut self, at: &K, name: &str) -> Option<Meaning> {
        let m = (self.module)(at)?;
        let mut found = None;
        for e in &m.exports {
            let next = match e {
                Export::Named { local, exported } if exported == name => {
                    if m.is_type_only_export_binding(local) || self.imports_type(at, m, local) {
                        found = Some(Meaning::Type);
                        continue;
                    }
                    return Some(Meaning::Value);
                }
                Export::NamespaceReExport { name: n, .. } if n == name => {
                    return Some(Meaning::Value);
                }
                Export::ReExport {
                    source,
                    imported,
                    exported,
                } if exported == name => (source, imported.as_str()),
                Export::ExportAll { source } if name != "default" => (source, name),
                _ => continue,
            };
            match (self.source)(at, next.0).and_then(|t| self.meaning(&t, next.1)) {
                Some(Meaning::Value) => return Some(Meaning::Value),
                Some(Meaning::Type) => found = Some(Meaning::Type),
                None => {}
            }
        }
        let erased = || m.erased_type_exports().any(|exported| exported == name);
        found.or_else(|| erased().then_some(Meaning::Type))
    }

    /// Whether the import that binds `local` of `m` names a type. The import
    /// has the syntax of a value: only the module it leads to knows.
    fn imports_type(&mut self, at: &K, m: &Module, local: &str) -> bool {
        let Some((source, imported)) = m.imports.iter().find_map(|import| {
            let name = import
                .specifiers
                .iter()
                .find_map(|specifier| match specifier {
                    ImportSpecifier::Named { imported, local: l } if l == local => {
                        Some(imported.as_str())
                    }
                    ImportSpecifier::Default { local: l } if l == local => Some("default"),
                    _ => None,
                })?;
            Some((import.source.as_str(), name))
        }) else {
            return false;
        };
        (self.source)(at, source).is_some_and(|t| self.meaning(&t, imported) == Some(Meaning::Type))
    }
}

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
    meaning_of(at, name, module, source) == Some(Meaning::Value)
}

/// Whether what module `at` exports as `name` is a type and no value, in
/// whatever module of the program it is declared.
pub fn module_exports_only_type<'m, K: Clone + Eq + Hash>(
    at: &K,
    name: &str,
    module: &dyn Fn(&K) -> Option<&'m Module>,
    source: &dyn Fn(&K, &str) -> Option<K>,
) -> bool {
    meaning_of(at, name, module, source) == Some(Meaning::Type)
}

fn meaning_of<'m, K: Clone + Eq + Hash>(
    at: &K,
    name: &str,
    module: &dyn Fn(&K) -> Option<&'m Module>,
    source: &dyn Fn(&K, &str) -> Option<K>,
) -> Option<Meaning> {
    let seen = HashMap::new();
    Lookup {
        module,
        source,
        seen,
    }
    .meaning(at, name)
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
