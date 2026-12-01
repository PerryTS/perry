//! One address per lexical module, shared by immutable native descriptors.
use crate::module::LlModule;
pub(crate) fn symbol(prefix: &str) -> String {
    format!("perry_native_module_token_{prefix}")
}
pub(super) fn emit(llmod: &mut LlModule, prefix: &str) {
    // External and address-significant: no unnamed_addr or mergeable linkage.
    llmod.add_raw_global(format!("@{} = constant i8 0", symbol(prefix)));
}
