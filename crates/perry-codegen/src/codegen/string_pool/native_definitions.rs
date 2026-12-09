//! Author definitions of linked callable entries as immutable tails of their
//! own `JsFunctionInfo` constants (perry-abi `FunctionDefinitionRecord`).
//! Nothing is registered at startup: a function object reaches its
//! definition through the info it already holds.
use crate::fn_info::DefinitionTail;
use crate::module::LlModule;
use std::collections::BTreeMap;

/// A private byte-array constant per distinct text: one module string per
/// module (normally), one per distinct display name.
fn text_global(
    llmod: &mut LlModule,
    globals: &mut BTreeMap<String, String>,
    stem: &str,
    text: &str,
) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if let Some(global) = globals.get(text) {
        return Some(global.clone());
    }
    let global = format!("{stem}_{}", globals.len());
    let bytes = text
        .bytes()
        .map(|byte| format!("i8 {byte}"))
        .collect::<Vec<_>>()
        .join(", ");
    llmod.add_raw_global(format!(
        "@{global} = private unnamed_addr constant [{} x i8] [{bytes}]",
        text.len()
    ));
    globals.insert(text.to_string(), global.clone());
    Some(global)
}

pub(crate) fn attach(
    llmod: &mut LlModule,
    prefix: &str,
    definitions: &[(String, perry_hir::NativeFunctionSource, String)],
) {
    let mut modules = BTreeMap::new();
    let mut names = BTreeMap::new();
    for (code, source, name) in definitions {
        let module_global = text_global(
            llmod,
            &mut modules,
            &format!("perry_definition_module_{prefix}"),
            &source.module,
        )
        .expect("a native definition names its compiler module");
        let name_global = text_global(
            llmod,
            &mut names,
            &format!("perry_definition_name_{prefix}"),
            name,
        );
        let location = source.location;
        let tail = DefinitionTail {
            module_global,
            module_len: u32::try_from(source.module.len()).expect("module fits u32"),
            name_global,
            name_len: u32::try_from(name.len()).expect("name fits u32"),
            line: location.line,
            column: location.column,
            character_position: location.character_position,
        };
        llmod.note_fn_info(code, |info| info.definition = Some(tail));
    }
}
