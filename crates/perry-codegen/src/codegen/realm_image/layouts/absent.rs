//! A runtime layout outside R on Apple targets. The runtime reads every
//! layout through a weak reference to `perry_runtime_layout_<NAME>`
//! (perry-runtime `object/runtime_layouts.rs`). On ELF a hidden undefined weak
//! resolves to null when the image is linked. Mach-O has no such reference:
//! ld64 leaves it undefined and dyld looks it up by name in the flat
//! namespace at load, where any image of the process that exports the name
//! (another Perry runtime, say) would bind it.
//!
//! So the program image itself resolves each layout R does not reach: a
//! private absolute symbol whose value is 0. The runtime's reference binds to
//! it when the image is linked and reads null, as on ELF; the image carries
//! no import and no export of it, and no layout data.
use super::LlModule;

/// Define `perry_runtime_layout_<NAME>` as null for every runtime layout of
/// the catalog that `reached` does not name (`%Layout:<NAME>%`). Apple
/// targets only; elsewhere the undefined weak reference already reads null.
pub(crate) fn define_unreached_runtime_layouts(
    module: &mut LlModule,
    reached: impl Fn(&str) -> bool,
) {
    if !module.target_triple.contains("apple") {
        return;
    }
    for name in perry_abi::NATIVE_LAYOUT_DESCRIPTORS {
        if perry_abi::NATIVE_LAYOUT_RESERVED.contains(name) || reached(&format!("%Layout:{name}%"))
        {
            continue;
        }
        module.add_module_asm(format!(".private_extern _perry_runtime_layout_{name}"));
        module.add_module_asm(format!("_perry_runtime_layout_{name} = 0"));
    }
}
