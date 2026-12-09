//! Module-level assembler lines. A line can define symbols, so a module prints
//! its lines exactly once: in the whole-module text and in codegen unit 0.
use super::LlModule;

impl LlModule {
    /// Add one module-level assembler line (`module asm "<line>"`). The line
    /// is printed verbatim inside an IR string: it holds no `"` or `\`.
    pub(crate) fn add_module_asm(&mut self, line: String) {
        assert!(
            !line.contains(['"', '\\']),
            "module asm line needs escaping: {line}"
        );
        self.module_asm.push(line);
    }

    pub(super) fn push_module_asm(&self, ir: &mut String) {
        for line in &self.module_asm {
            ir.push_str(&format!("module asm \"{line}\"\n"));
        }
        if !self.module_asm.is_empty() {
            ir.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LlModule;
    use crate::types::VOID;

    /// A module-asm line defines symbols: the whole-module text prints it
    /// once, and of the codegen units only unit 0 does.
    #[test]
    fn module_asm_prints_once_per_module() {
        let mut module = LlModule::new("arm64-apple-macosx15.0.0");
        module.add_module_asm("_perry_probe_null = 0".to_string());
        for name in ["first", "second"] {
            module
                .define_function(name, VOID, vec![])
                .create_block("entry")
                .ret_void();
        }
        let line = "module asm \"_perry_probe_null = 0\"";
        assert_eq!(module.to_ir().matches(line).count(), 1);
        let units = module.render_codegen_units(2);
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].matches(line).count(), 1);
        assert_eq!(units[1].matches(line).count(), 0);
    }
}
