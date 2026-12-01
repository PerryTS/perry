//! Exact code-address author definitions copied by the runtime registry.
use super::InitChunker;
use crate::types::{I32, PTR};
pub(super) fn emit(
    chunker: &mut InitChunker<'_>,
    prefix: &str,
    definitions: &[(String, perry_hir::NativeFunctionSource, String)],
) {
    for (index, (code, source, name)) in definitions.iter().enumerate() {
        let module_global = format!("perry_definition_module_{prefix}_{index}");
        let name_global = format!("perry_definition_name_{prefix}_{index}");
        for (global, text) in [(&module_global, &source.module), (&name_global, name)] {
            let bytes = text
                .bytes()
                .map(|byte| format!("i8 {byte}"))
                .collect::<Vec<_>>()
                .join(", ");
            chunker.module().add_raw_global(format!(
                "@{global} = private constant [{} x i8] [{bytes}]",
                text.len()
            ));
        }
        chunker.roll_if_full();
        let location = source.location;
        chunker.current_block().call(
            I32,
            "js_register_function_definition_v1",
            &[
                (PTR, &format!("@{code}")),
                (PTR, &format!("@{module_global}")),
                (I32, &source.module.len().to_string()),
                (PTR, &format!("@{name_global}")),
                (I32, &name.len().to_string()),
                (I32, &location.line.to_string()),
                (I32, &location.column.to_string()),
                (I32, &location.character_position.to_string()),
            ],
        );
    }
}
