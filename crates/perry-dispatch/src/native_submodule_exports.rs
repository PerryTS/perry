//! The declaration names of the submodule exports the runtime lists.
macro_rules! declaration_names {
    ($(($spec:ident, $module:literal, $key:literal, $bucket:ident,
        [$(($getter:ident, $name:literal, $($info:tt)*)),* $(,)?])),* $(,)?) => {
        /// Public and internal export declarations with their linker symbols.
        pub const SUBMODULE_EXPORTS: &[(&str, &str, &[(&str, &str)])] = &[
            $(($module, $key, &[$(($name, stringify!($getter))),*])),*
        ];
    };
}
native_submodule_exports!(declaration_names);

pub fn export_value_symbol(module: &str, property: &str) -> Option<&'static str> {
    let module = module.strip_prefix("node:").unwrap_or(module);
    let (_, _, exports) = SUBMODULE_EXPORTS
        .iter()
        .find(|(name, _, _)| *name == module)?;
    exports
        .iter()
        .find(|(name, _)| *name == property)
        .map(|(_, symbol)| *symbol)
}
