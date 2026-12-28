//! The registers a lowered callable's parameters arrive in.
//!
//! A register is named by the parameter's POSITION in the parameter list. A
//! `LocalId` counts the locals of the whole module, so a name made from it
//! would change the text of every function behind an added local.

use crate::types::{DOUBLE, LlvmType};

/// The register of the parameter at `position`.
pub(crate) fn param_register(position: usize) -> String {
    format!("%arg{position}")
}

/// The parameters of an entry that takes `count` boxed JS values.
pub(crate) fn boxed_params(count: usize) -> impl Iterator<Item = (LlvmType, String)> {
    (0..count).map(|position| (DOUBLE, param_register(position)))
}

/// The register a raw `i32` index parameter arrives in (`index_entry`).
pub(crate) fn raw_index_register(position: usize) -> String {
    format!("%argi{position}")
}

/// The register of the raw array header an entry passes beside the boxed
/// parameter at `position`.
pub(crate) fn array_handle_register(position: usize) -> String {
    format!("%fast_array_handle{position}")
}

/// The position of the parameter `id`, which is one of `params`.
pub(crate) fn param_position(params: &[perry_hir::Param], id: u32) -> usize {
    params
        .iter()
        .position(|p| p.id == id)
        .unwrap_or_else(|| panic!("local {id} is not a parameter of this callable"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_register_follows_the_position_only() {
        let param = |id| perry_hir::Param {
            id,
            name: "p".into(),
            ty: perry_hir::types::Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
            byte_offset: 0,
        };
        let here = [param(3), param(4)];
        let shifted = [param(103), param(104)];
        for (list, ids) in [(&here, [3, 4]), (&shifted, [103, 104])] {
            let names = ids.map(|id| param_register(param_position(list, id)));
            assert_eq!(names, ["%arg0", "%arg1"]);
        }
    }
}
