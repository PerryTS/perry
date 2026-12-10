//! The kind bits of every body a module defines, noted before any body
//! compiles.
//!
//! A function object's own slots follow its captures, and their count is a
//! function of its kind (`fn_info::own_slots_for_flags`): a closure's birth
//! site sizes the cell from the bits noted for its body, and the body's
//! `JsFunctionInfo` carries the count the runtime reads
//! (`closure::alloc::closure_own_slot_count`). Both must read the same bits,
//! so the kind is noted here, from the HIR, before the first birth is
//! emitted.

use std::collections::HashMap;

use perry_hir::fn_proto::FnProtoKind;

use crate::module::LlModule;

/// Note the kind of every body `hir` defines in its `JsFunctionInfo` facts:
/// arrow, async, generator and async generator (`perry_hir::fn_proto::FnProtoKind`,
/// the shared predicate that also names the function object's intrinsic
/// prototype), and non-constructor (methods: no `[[Construct]]`, no own
/// `prototype`). Named declarations use the `__perry_wrap_<name>` singleton
/// symbol; closures the inline `perry_closure_<modprefix>__<id>` symbol.
pub(super) fn note_body_kinds(
    llmod: &LlModule,
    hir: &perry_hir::Module,
    module_prefix: &str,
    func_names: &HashMap<u32, String>,
    closures: &[(perry_hir::types::FuncId, perry_hir::Expr)],
) {
    for f in &hir.functions {
        let Some(name) = func_names.get(&f.id) else {
            continue;
        };
        let kind = FnProtoKind::of_function(hir, f);
        let non_constructor = hir.non_constructor_funcs.contains(&f.id);
        llmod.note_fn_info(&format!("__perry_wrap_{name}"), |info| {
            info.set_proto_kind(kind);
            if non_constructor {
                info.set_non_constructor();
            }
        });
    }
    for (func_id, expr) in closures {
        let (kind, arrow) = match expr {
            perry_hir::Expr::Closure {
                body,
                is_async,
                is_generator,
                is_arrow,
                ..
            } => (
                FnProtoKind::of_closure(hir, *func_id, *is_async, *is_generator, body),
                *is_arrow,
            ),
            _ => (FnProtoKind::Function, false),
        };
        let non_constructor = hir.non_constructor_funcs.contains(func_id);
        llmod.note_fn_info(
            &crate::symbol_names::closure(module_prefix, func_id),
            |info| {
                if arrow {
                    info.set_arrow();
                }
                info.set_proto_kind(kind);
                if non_constructor {
                    info.set_non_constructor();
                }
            },
        );
    }
}
