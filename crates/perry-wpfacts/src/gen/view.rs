use super::*;
impl<'a> Gen<'a> {
    pub(crate) fn functions_of(&self, mi: usize) -> &'a [Function] {
        &self.modules[mi].1.functions
    }

    pub(crate) fn classes_of(&self, mi: usize) -> &'a [Class] {
        &self.modules[mi].1.classes
    }

    pub(crate) fn globals_of(&self, mi: usize) -> &'a [Global] {
        &self.modules[mi].1.globals
    }

    pub(crate) fn init_of(&self, mi: usize) -> &'a [Stmt] {
        &self.modules[mi].1.init
    }

    pub(crate) fn imports_of(&self, mi: usize) -> &'a [Import] {
        &self.modules[mi].1.imports
    }

    pub(crate) fn exports_of(&self, mi: usize) -> &'a [Export] {
        &self.modules[mi].1.exports
    }

    pub(crate) fn exported_functions_of(&self, mi: usize) -> &'a [(String, u32)] {
        &self.modules[mi].1.exported_functions
    }

    pub(crate) fn exported_objects_of(&self, mi: usize) -> &'a [String] {
        &self.modules[mi].1.exported_objects
    }
}
