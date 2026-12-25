//! The modules of a program by path.

use std::collections::btree_map::{self, BTreeMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ir::Module;

/// The modules of a program by path, each shared until it is edited: a clone
/// of the map keeps every module as it is, whatever a later pass does to this
/// one ([`Arc::make_mut`]).
#[derive(Clone, Debug, Default)]
pub struct ModuleMap(BTreeMap<PathBuf, Arc<Module>>);

pub type Iter<'a> = std::iter::Map<
    btree_map::Iter<'a, PathBuf, Arc<Module>>,
    fn((&'a PathBuf, &'a Arc<Module>)) -> (&'a PathBuf, &'a Module),
>;

impl ModuleMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains_key(&self, path: &Path) -> bool {
        self.0.contains_key(path)
    }

    pub fn get(&self, path: &Path) -> Option<&Module> {
        self.0.get(path).map(|module| &**module)
    }

    pub fn get_key_value(&self, path: &Path) -> Option<(&PathBuf, &Module)> {
        let (path, module) = self.0.get_key_value(path)?;
        Some((path, module))
    }

    pub fn get_mut(&mut self, path: &Path) -> Option<&mut Module> {
        self.0.get_mut(path).map(Arc::make_mut)
    }

    pub fn insert(&mut self, path: PathBuf, module: Module) {
        self.0.insert(path, Arc::new(module));
    }

    /// Take the module at `path`, copied when it is shared.
    pub fn remove(&mut self, path: &Path) -> Option<Module> {
        self.0.remove(path).map(Arc::unwrap_or_clone)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&PathBuf, &Module) -> bool) {
        self.0.retain(|path, module| keep(path, module));
    }

    pub fn keys(&self) -> btree_map::Keys<'_, PathBuf, Arc<Module>> {
        self.0.keys()
    }

    pub fn values(
        &self,
    ) -> impl DoubleEndedIterator<Item = &Module> + ExactSizeIterator + Clone + '_ {
        self.0.values().map(|module| &**module)
    }

    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut Module> + '_ {
        self.0.values_mut().map(Arc::make_mut)
    }

    pub fn into_values(self) -> impl Iterator<Item = Module> {
        self.0.into_values().map(Arc::unwrap_or_clone)
    }

    pub fn iter(&self) -> Iter<'_> {
        self.0.iter().map(|(path, module)| (path, &**module))
    }

    pub fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = (&PathBuf, &mut Module)> + '_ {
        let modules = self.0.iter_mut();
        modules.map(|(path, module)| (path, Arc::make_mut(module)))
    }

    /// The modules as they are shared, for passes that run in parallel.
    pub fn shared(&self) -> &BTreeMap<PathBuf, Arc<Module>> {
        &self.0
    }

    pub fn shared_mut(&mut self) -> &mut BTreeMap<PathBuf, Arc<Module>> {
        &mut self.0
    }
}

impl Extend<(PathBuf, Module)> for ModuleMap {
    fn extend<T: IntoIterator<Item = (PathBuf, Module)>>(&mut self, modules: T) {
        for (path, module) in modules {
            self.insert(path, module);
        }
    }
}

impl FromIterator<(PathBuf, Module)> for ModuleMap {
    fn from_iter<T: IntoIterator<Item = (PathBuf, Module)>>(modules: T) -> Self {
        let mut map = Self::new();
        map.extend(modules);
        map
    }
}

impl<const N: usize> From<[(PathBuf, Module); N]> for ModuleMap {
    fn from(modules: [(PathBuf, Module); N]) -> Self {
        modules.into_iter().collect()
    }
}

impl<'a> IntoIterator for &'a ModuleMap {
    type Item = (&'a PathBuf, &'a Module);
    type IntoIter = Iter<'a>;

    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

impl std::ops::Index<&Path> for ModuleMap {
    type Output = Module;

    fn index(&self, path: &Path) -> &Module {
        &self.0[path]
    }
}

impl std::ops::Index<&PathBuf> for ModuleMap {
    type Output = Module;

    fn index(&self, path: &PathBuf) -> &Module {
        &self.0[path]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_leaves_a_clone_of_the_map_as_it_was() {
        let path = PathBuf::from("/a.ts");
        let mut map = ModuleMap::from([(path.clone(), Module::new("a".to_string()))]);
        let kept = map.clone();
        map.get_mut(&path).unwrap().name = "b".to_string();
        for module in map.values_mut() {
            module.name.push('c');
        }
        assert_eq!(map[&path].name, "bc");
        assert_eq!(kept[&path].name, "a");
        assert_eq!(map.remove(&path).unwrap().name, "bc");
        assert_eq!(kept.len(), 1);
    }
}
