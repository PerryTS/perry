//! A first round of inlining for native files, in which no function is private.
//!
//! LLVM inlines from the callees up, and a private function with one caller
//! goes into that caller whatever its size: nothing of it is left behind. For
//! a function that is called in a loop and has a rare slow path this is the
//! wrong order. It first takes in the large function of the slow path, is then
//! too large itself, and stays a call in the loop.
//!
//! So LLVM first decides with the functions visible from outside. It then
//! looks only at what a call costs, by its own limit, and the function goes
//! into the loop with a call of the slow path. After that the functions are
//! private again, and the usual passes decide about the calls that are left.

use anyhow::{Result, anyhow};
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::TargetMachine;
use inkwell::values::AsValueRef;
use llvm_sys::core::*;
use llvm_sys::{LLVMLinkage, LLVMVisibility};

/// The code is cleaned up before, so that its cost is the real one, and after.
/// The inliner has LLVM's usual limit of 225 here.
const PASSES: &str = "function(sroa,early-cse<memssa>,simplifycfg,\
instcombine<no-verify-fixpoint>),cgscc(inline),function(sroa,early-cse<memssa>,\
simplifycfg,instcombine<no-verify-fixpoint>)";

/// Runs the round on `module` if it has the native files.
pub(super) fn run(module: &Module<'_>, machine: &TargetMachine) -> Result<()> {
    if module.get_global_metadata_size(crate::native_mode::MARKER) == 0 {
        return Ok(());
    }
    let private: Vec<_> = module
        .get_functions()
        .map(|function| function.as_value_ref())
        .filter(|f| unsafe { LLVMGetLinkage(*f) } == LLVMLinkage::LLVMInternalLinkage)
        .collect();
    // SAFETY: the functions are of this module. The round removes none of
    // them, because all can be called from outside while it runs.
    unsafe {
        for f in &private {
            LLVMSetLinkage(*f, LLVMLinkage::LLVMExternalLinkage);
            LLVMSetVisibility(*f, LLVMVisibility::LLVMHiddenVisibility);
        }
    }
    let result = module.run_passes(PASSES, machine, PassBuilderOptions::create());
    // SAFETY: as above.
    unsafe {
        for f in &private {
            // Sets the usual visibility as well.
            LLVMSetLinkage(*f, LLVMLinkage::LLVMInternalLinkage);
        }
    }
    result.map_err(|e| anyhow!("pass pipeline `{PASSES}` failed:\n{}", e.to_string()))
}

#[cfg(test)]
#[path = "early_inline_tests.rs"]
mod tests;
