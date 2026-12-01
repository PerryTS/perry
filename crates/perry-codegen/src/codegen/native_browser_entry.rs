//! Typed browser evaluation entry; integer JsThis, no process/thread receiver bridge.
use crate::{function::LlFunction, types::DOUBLE};
use perry_hir::{BrowserCodeType, Module};
pub(super) const RECEIVER: &str = "%receiver_bits";
pub(super) fn undefined_bits() -> String {
    crate::nanbox::i64_literal(crate::nanbox::TAG_UNDEFINED)
}
pub(super) fn undefined() -> String {
    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
}
pub(super) fn name(prefix: &str, is_entry: bool) -> String {
    if is_entry {
        "perry_module_eval_v2".into()
    } else {
        format!("{prefix}__eval_v2")
    }
}
pub(super) fn receiver_slot(function: &mut LlFunction, hir: &Module, index: u32) -> Vec<String> {
    let Some(goal) = hir.browser_code_type else {
        return Vec::new();
    };
    let slot = function.alloca_entry(DOUBLE);
    let value = if goal == BrowserCodeType::Module {
        undefined()
    } else {
        function.entry_bitcast_i64_to_double(RECEIVER)
    };
    function.entry_allocas_push_store(DOUBLE, &value, &slot);
    if super::helpers::precise_root_analysis_enabled() {
        function.bind_entry_shadow_slot(index, &slot);
    }
    vec![slot]
}
