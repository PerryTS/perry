//! What a module offers for inlining: method and function candidates, and the
//! lookup of the cross-module ones.

use super::ImportOrigin;
use perry_hir::types::{FuncId, LocalId};
use perry_hir::Function;
use std::collections::HashMap;
use std::sync::Arc;

/// Information about a method that can be inlined
#[derive(Clone, Debug)]
pub struct MethodCandidate {
    pub func: Function,
    /// The index of the `this` parameter (if present)
    pub this_param_id: Option<LocalId>,
    /// True only when a direct prototype-method inline preserves normal
    /// property lookup for this method name. Instance fields, computed fields,
    /// and accessors can all shadow `obj.method` before the prototype method.
    pub method_lookup_safe: bool,
    /// Imports referenced by this method, installed only when a call site
    /// actually inlines it (#11244).
    pub required_extern_imports: Vec<(String, ImportOrigin)>,
}

/// One named import used by a cross-module function candidate.
///
/// Keeping both names matters for aliased imports: the candidate body refers
/// to `local`, while a destination module must import `imported` from the
/// resolved source module (possibly under a fresh collision-free alias).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequiredExternImport {
    pub local: String,
    pub imported: String,
    pub origin: ImportOrigin,
}
/// A small exported function plus the bounded same-module helper graph it
/// needs. The graph is localized into an importing module under fresh IDs,
/// which gives the ordinary inliner a valid fallback call if a particular
/// call site cannot be expanded.
#[derive(Clone, Debug)]
pub struct FunctionCandidate {
    pub source_module: String,
    /// The source module's tables, one copy for all its candidates.
    pub native_function_kinds: Arc<HashMap<FuncId, u32>>,
    pub native_function_sources: Arc<HashMap<FuncId, perry_hir::NativeFunctionSource>>,
    pub source_texts: Arc<HashMap<FuncId, perry_hir::FunctionSourceMetadata>>,
    pub root_id: FuncId,
    pub functions: Vec<Function>,
    pub required_extern_imports: Vec<RequiredExternImport>,
}

/// The cross-module function candidates an importing module sees, by
/// (resolved module path, exported name).
pub trait FunctionCandidates {
    fn candidate(&self, key: &(String, String)) -> Option<&FunctionCandidate>;
    fn is_empty(&self) -> bool;
}

impl FunctionCandidates for HashMap<(String, String), FunctionCandidate> {
    fn candidate(&self, key: &(String, String)) -> Option<&FunctionCandidate> {
        self.get(key)
    }

    fn is_empty(&self) -> bool {
        HashMap::is_empty(self)
    }
}
