//! The start check of a module that reads imported `const`s as literals
//! (rule R-IMPORT-CONST, the driver's `import_consts`).
//!
//! A folded read cannot meet the binding's dead zone, so no code of the
//! importer may run before the exporter finished. The driver folds nothing
//! where it sees that this can happen: an import cycle, a load that runs at
//! once. It cannot see a loader that the program reaches through a computed
//! key or an escaped global object. Such a load starts the importer while the
//! exporter is being evaluated, and that start throws what a read of the
//! binding would throw.
//!
//! The check reads the state every module already has: the init guard's byte
//! (1 while the module or a dependency runs, 2 when it finished), or the
//! status word of the async record in a program with top-level await.

use super::*;

/// `AsyncModule.status` in the runtime's `async_module.rs`: its byte offset
/// and the value of a module whose evaluation finished.
const STATUS_OFFSET: &str = "32";
const EVALUATED: &str = "3";

/// Defines the check and returns its name; `None` for a module that folded
/// no read.
///
/// Without top-level await it runs before the init guard is set: nothing of
/// the module ran, and the failure is not its evaluation's, so a later start
/// succeeds. An exporter that has not started is no error there, because the
/// module's own edges evaluate it first. With top-level await it runs at the
/// head of the body, after the dependencies.
pub(super) fn define(
    llmod: &mut LlModule,
    prefix: &str,
    cross_module: &CrossModuleCtx,
) -> Option<String> {
    use crate::types::PTR;
    let owners = &cross_module.app_metadata.imported_const_owners;
    if owners.is_empty() {
        return None;
    }
    let has_tla = cross_module.program_has_tla;
    let names: Vec<(String, usize)> = owners
        .iter()
        .map(|(owner, binding)| {
            if has_tla {
                llmod.declare_function(&format!("{owner}__async_record"), I64, &[]);
            } else {
                llmod.add_external_module_state_global(&format!("__perry_init_done_{owner}"), I64);
            }
            llmod.add_string_constant(binding)
        })
        .collect();
    let name = format!("{prefix}__import_const_owners");
    let check = llmod.define_function(&name, VOID, vec![]);
    check.startup = true;
    check.create_block("entry");
    let mut current = 0;
    for ((owner, _), (text, length)) in owners.iter().zip(&names) {
        let throw_label = check.create_block("dead_zone").label.clone();
        let next_label = check.create_block("finished").label.clone();
        let block = check.block_mut(current).unwrap();
        let unfinished = if has_tla {
            let record = block.call(I64, &format!("{owner}__async_record"), &[]);
            let address = block.add(I64, &record, STATUS_OFFSET);
            let status = block.inttoptr(I64, &address);
            let status = block.load(I64, &status);
            block.icmp_ne(I64, &status, EVALUATED)
        } else {
            let state = block.load(I8, &format!("@__perry_init_done_{owner}"));
            block.icmp_eq(I8, &state, "1")
        };
        block.cond_br(&unfinished, &throw_label, &next_label);
        let block = check.block_mut(current + 1).unwrap();
        let text = block.call(
            I64,
            "js_string_from_bytes",
            &[(PTR, &format!("@{text}")), (I32, &length.to_string())],
        );
        let binding = block.call(DOUBLE, "js_nanbox_string", &[(I64, &text)]);
        block.call(
            DOUBLE,
            perry_hir::tdz_check::TDZ_THROW,
            &[(DOUBLE, &binding)],
        );
        block.unreachable();
        current += 2;
    }
    check.block_mut(current).unwrap().ret_void();
    Some(name)
}
