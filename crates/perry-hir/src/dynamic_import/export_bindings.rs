//! The declaration surface needed to resolve namespace exports.

use crate::ir::{Export, Import, Module};

/// Export resolution needs graph edges and binding existence, not function
/// bodies. Drivers can normalize the edges in a borrowed view of a module.
pub trait ExportBindings {
    fn exports(&self) -> &[Export];
    fn imports(&self) -> &[Import];
    fn defines_local_binding(&self, name: &str) -> bool;
    /// Whether the local `name` is only a type
    /// (`Module::is_type_only_export_binding`).
    fn is_type_only_binding(&self, name: &str) -> bool;
    /// Whether the module exports `name` as an erased type
    /// (`Module::erased_type_exports`).
    fn exports_erased_type(&self, name: &str) -> bool;
}

impl ExportBindings for Module {
    fn exports(&self) -> &[Export] {
        &self.exports
    }

    fn imports(&self) -> &[Import] {
        &self.imports
    }

    fn defines_local_binding(&self, name: &str) -> bool {
        super::binding_origin::defines_local_binding(self, name)
    }

    fn is_type_only_binding(&self, name: &str) -> bool {
        self.is_type_only_export_binding(name)
    }

    fn exports_erased_type(&self, name: &str) -> bool {
        self.erased_type_exports().any(|exported| exported == name)
    }
}
