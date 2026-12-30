//! What the facts of a body start from.

use super::*;
use crate::collectors::ModuleDispatchFacts;

/// What is known before the facts of a body are collected.
pub(crate) struct TypeFactInputs<'a> {
    pub(crate) flat_const_ids: &'a HashSet<u32>,
    pub(crate) clamp_fn_ids: &'a HashSet<u32>,
    pub(crate) arg_dependent_clamp_fn_ids: &'a HashSet<u32>,
    pub(crate) boxed_vars: &'a HashSet<u32>,
    pub(crate) module_globals: &'a HashMap<u32, String>,
    pub(crate) binding_types: &'a HashMap<u32, perry_hir::types::Type>,
    pub(crate) classes: &'a HashMap<String, &'a perry_hir::Class>,
    pub(crate) compile_time_constants: &'a HashMap<u32, f64>,
    pub(crate) module_dispatch: &'a ModuleDispatchFacts,
    pub(crate) spec_ta_lens: &'a HashMap<u32, i64>,
    pub(crate) spec_ta_params: &'a HashSet<u32>,
    pub(crate) spec_i32_params: &'a HashSet<u32>,
    pub(crate) spec_numeric_params: &'a HashSet<u32>,
    pub(crate) spec_number_array_params: &'a HashSet<u32>,
    pub(crate) module_global_proven_types: &'a HashMap<u32, perry_hir::types::Type>,
    pub(crate) proven_int32: &'a HashSet<u32>,
}

/// `TypeFactInputs` of a body without specialized parameters.
pub(crate) struct RegionFactInputs<'a> {
    pub(crate) flat_const_ids: &'a HashSet<u32>,
    pub(crate) clamp_fn_ids: &'a HashSet<u32>,
    pub(crate) arg_dependent_clamp_fn_ids: &'a HashSet<u32>,
    pub(crate) boxed_vars: &'a HashSet<u32>,
    pub(crate) module_globals: &'a HashMap<u32, String>,
    pub(crate) binding_types: &'a HashMap<u32, perry_hir::types::Type>,
    pub(crate) classes: &'a HashMap<String, &'a perry_hir::Class>,
    pub(crate) compile_time_constants: &'a HashMap<u32, f64>,
    pub(crate) module_dispatch: &'a ModuleDispatchFacts,
    pub(crate) module_global_proven_types: &'a HashMap<u32, perry_hir::types::Type>,
    pub(crate) proven_int32: &'a HashSet<u32>,
}

pub(crate) fn collect_native_region_fact_graph(
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    RegionFactInputs {
        flat_const_ids,
        clamp_fn_ids,
        arg_dependent_clamp_fn_ids,
        boxed_vars,
        module_globals,
        binding_types,
        classes,
        compile_time_constants,
        module_dispatch,
        module_global_proven_types,
        proven_int32,
    }: RegionFactInputs<'_>,
) -> NativeRegionFactGraph {
    collect_native_region_fact_graph_with_spec_params(
        stmts,
        params,
        TypeFactInputs {
            flat_const_ids,
            clamp_fn_ids,
            arg_dependent_clamp_fn_ids,
            boxed_vars,
            module_globals,
            binding_types,
            classes,
            compile_time_constants,
            module_dispatch,
            spec_ta_lens: &HashMap::new(),
            spec_ta_params: &HashSet::new(),
            spec_i32_params: &HashSet::new(),
            spec_numeric_params: &HashSet::new(),
            spec_number_array_params: &HashSet::new(),
            module_global_proven_types,
            proven_int32,
        },
    )
}
