//! Manifest calls. Arguments have already been evaluated in source order.
use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::{Export, Import, ImportSpecifier};
use std::collections::BTreeMap;

use crate::{NativeResult, NativeSignature};

/// (package, export), or ("", symbol) for the unaliased link symbol.
pub type NativeExterns = BTreeMap<(String, String), NativeSignature>;

impl Gen<'_> {
    pub(crate) fn native_import(
        &self,
        imp: &Import,
        target: u32,
        name: &str,
    ) -> Option<&NativeSignature> {
        let catalog = &self.m.native_externs;
        if catalog.is_empty() || !self.declares_extern(target, name) {
            return None;
        }
        let sig = catalog
            .get(&(imp.source.clone(), name.to_owned()))
            .or_else(|| catalog.get(&(String::new(), name.to_owned())))?;
        // A real export (including one reached through a barrel) takes
        // precedence over a derived alias in import_routes/native.rs.
        if sig.symbol != name
            && (imp.module_kind != perry_hir::ModuleKind::NativeCompiled
                || self.exports_of(target as usize).iter().any(|e| match e {
                    Export::Named { exported, .. } | Export::ReExport { exported, .. } => {
                        exported == name
                    }
                    Export::NamespaceReExport { name: n, .. } => n == name,
                    Export::ExportAll { .. } => true,
                }))
        {
            return None;
        }
        Some(sig)
    }

    pub(crate) fn native_signature(&self, mi: u32, name: &str) -> Option<NativeSignature> {
        if self.m.native_externs.is_empty() || self.mods[mi as usize].scope.contains_key(name) {
            return None;
        }
        if !self.is_import(mi, name) {
            return self
                .m
                .native_externs
                .get(&(String::new(), name.to_owned()))
                .cloned();
        }
        for imp in self.imports_of(mi as usize) {
            if imp.type_only {
                continue;
            }
            for spec in &imp.specifiers {
                if let ImportSpecifier::Named { imported, local } = spec {
                    if local == name {
                        let t = *self.path_index.get(imp.resolved_path.as_ref()?)?;
                        return self.native_import(imp, t, imported).cloned();
                    }
                }
            }
        }
        None
    }

    pub(crate) fn native_foreign(
        &mut self,
        symbol: &str,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        let callee = self.m.top_val(&format!("runtime extern value {symbol}"));
        let (call, ret) = self.new_call(ThisArg::Undef, args, spread);
        self.m.foreign_calls.insert(call);
        self.m.foreign_fn_value = true;
        self.m.cons(callee, Cons::Call { call });
        ret
    }

    pub(crate) fn native_call(
        &mut self,
        fx: &Fx,
        args: Vec<NodeId>,
        offset: Option<u32>,
        sig: NativeSignature,
    ) -> NodeId {
        self.zs_observe(&args);
        let result = sig.result;
        self.m.native_extern_fired.push((fx.module, offset, sig));
        match result {
            NativeResult::Number => self.prim_node(prim::NUM),
            NativeResult::String => self.prim_node(prim::STR),
            NativeResult::Boolean => self.prim_node(prim::BOOL),
            NativeResult::Undefined => self.prim_node(prim::UNDEF),
        }
    }
}
