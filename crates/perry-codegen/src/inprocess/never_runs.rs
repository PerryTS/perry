//! Functions that never run, or run once and hold no loop, are not optimized,
//! only cleaned up.
//!
//! The whole-program facts name the bodies that no path reaches. They stay in
//! the program, because a fact that missed a call must cost speed and never
//! correctness. But LLVM's time goes to instructions, whether they run or not,
//! and a program calls a small part of the libraries it uses.
//!
//! The cleanup makes the code as small as the whole pipeline does, so that
//! neither the backend nor the program pays for its absence.

use anyhow::{Result, anyhow};
use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::module::Module;
use inkwell::targets::TargetMachine;
use inkwell::values::{AsValueRef, FunctionValue};
use llvm_sys::error::{LLVMDisposeErrorMessage, LLVMGetErrorMessage};
use llvm_sys::transforms::pass_builder::{
    LLVMCreatePassBuilderOptions, LLVMDisposePassBuilderOptions, LLVMRunPassesOnFunction,
};

/// On the define line of a body that never runs, or runs once without a loop
/// (`LlFunction::never_runs`, `LlFunction::runs_once`).
const ATTRIBUTES: [&str; 2] = ["perry-never-runs", "perry-runs-once"];
const CLEANUP: &std::ffi::CStr = c"sroa,early-cse<memssa>,simplifycfg,dce";

/// Cleans up every such body of `module` and holds the optimizer off it, until
/// [`release`]. After the statepoint rewrite: before it, `optnone` would hide
/// the roots from the collector (#8583).
pub(super) fn hold(module: &Module<'_>, machine: &TargetMachine) -> Result<()> {
    for function in marked(module) {
        clean_up(function, machine)?;
        // LLVM accepts `optnone` only with `noinline` and without these.
        for other in ["optsize", "minsize", "alwaysinline", "inlinehint"] {
            function.remove_enum_attribute(AttributeLoc::Function, kind(other));
        }
        add(module, function, "noinline");
        add(module, function, "optnone");
    }
    Ok(())
}

/// The backend selects the code of the held bodies as it does any other, for
/// size also at `-O2` and `-O3`: their speed does not count.
pub(super) fn release(module: &Module<'_>) {
    for function in marked(module) {
        function.remove_enum_attribute(AttributeLoc::Function, kind("optnone"));
        add(module, function, "optsize");
    }
}

fn marked<'ctx>(module: &Module<'ctx>) -> impl Iterator<Item = FunctionValue<'ctx>> {
    module.get_functions().filter(|function| {
        function.get_first_basic_block().is_some()
            && ATTRIBUTES.iter().any(|name| {
                function
                    .get_string_attribute(AttributeLoc::Function, name)
                    .is_some()
            })
    })
}

fn kind(name: &str) -> u32 {
    Attribute::get_named_enum_kind_id(name)
}

fn add<'ctx>(module: &Module<'ctx>, function: FunctionValue<'ctx>, name: &str) {
    let attribute = module.get_context().create_enum_attribute(kind(name), 0);
    function.add_attribute(AttributeLoc::Function, attribute);
}

fn clean_up(function: FunctionValue<'_>, machine: &TargetMachine) -> Result<()> {
    // SAFETY: the function and the machine are live, the options are disposed
    // of after their only use, and so is the message of an error.
    unsafe {
        let options = LLVMCreatePassBuilderOptions();
        let error = LLVMRunPassesOnFunction(
            function.as_value_ref(),
            CLEANUP.as_ptr(),
            machine.as_mut_ptr(),
            options,
        );
        LLVMDisposePassBuilderOptions(options);
        if error.is_null() {
            return Ok(());
        }
        let message = LLVMGetErrorMessage(error);
        let text = std::ffi::CStr::from_ptr(message)
            .to_string_lossy()
            .into_owned();
        LLVMDisposeErrorMessage(message);
        Err(anyhow!("pass pipeline `{CLEANUP:?}` failed:\n{text}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inprocess::parse_ir_text;
    use inkwell::context::Context;
    use inkwell::passes::PassBuilderOptions;
    use inkwell::targets::{
        CodeModel, InitializationConfig, RelocMode, Target, TargetMachine as Machine,
    };
    use inkwell::values::AnyValue;

    /// Functions with the same body: a slot, and a call that can go inline.
    fn ir() -> String {
        let body = "entry:\n  %slot = alloca i32\n  store i32 %x, ptr %slot\n  \
                    %v = load i32, ptr %slot\n  %r = call i32 @twice(i32 %v)\n  ret i32 %r\n}\n";
        format!(
            "define internal i32 @twice(i32 %x) {{\nentry:\n  %r = add i32 %x, %x\n  ret i32 %r\n}}\n\
             define i32 @runs(i32 %x) inlinehint optsize {{\n{body}\
             define i32 @never(i32 %x) inlinehint optsize \"perry-never-runs\" {{\n{body}\
             define i32 @once(i32 %x) inlinehint optsize \"perry-runs-once\" {{\n{body}"
        )
    }

    #[test]
    fn a_body_that_runs_at_most_once_is_cleaned_up_and_not_optimized() {
        Target::initialize_native(&InitializationConfig::default()).unwrap();
        let triple = Machine::get_default_triple();
        let machine = Target::from_triple(&triple)
            .unwrap()
            .create_target_machine(
                &triple,
                "",
                "",
                inkwell::OptimizationLevel::Default,
                RelocMode::Default,
                CodeModel::Default,
            )
            .unwrap();
        let context = Context::create();
        let module = parse_ir_text(&context, &ir(), "never_runs_test").unwrap();
        hold(&module, &machine).unwrap();
        module.verify().unwrap();
        module
            .run_passes("default<O2>", &machine, PassBuilderOptions::create())
            .unwrap();
        release(&module);
        module.verify().unwrap();

        let text = |name: &str| {
            let function = module.get_function(name).unwrap();
            function.print_to_string().to_string()
        };
        assert!(!text("runs").contains("call"), "{}", text("runs"));
        for name in ["never", "once"] {
            let held = text(name);
            assert!(held.contains("@twice("), "optimized: {held}");
            assert!(!held.contains("alloca"), "not cleaned up: {held}");
            let has = |attribute: &str| {
                module
                    .get_function(name)
                    .unwrap()
                    .get_enum_attribute(AttributeLoc::Function, kind(attribute))
                    .is_some()
            };
            assert!(has("optsize") && !has("optnone"));
        }
    }
}
