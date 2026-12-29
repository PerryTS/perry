//! Functions that never run are not optimized.
//!
//! The whole-program facts name the bodies that no path reaches. They stay in
//! the program, because a fact that missed a call must cost speed and never
//! correctness. But LLVM's time goes to instructions, whether they run or not,
//! and a program that uses a library calls a small part of it.
//!
//! After the statepoint rewrite: before it, `optnone` would hide the roots
//! from the collector (#8583).

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::module::Module;

/// On the define line of a body that never runs (`LlFunction::never_runs`).
const ATTRIBUTE: &str = "perry-never-runs";

/// Gives every such definition of `module` `optnone`. Returns how many.
pub(super) fn apply(module: &Module<'_>) -> usize {
    let at = AttributeLoc::Function;
    let kind = Attribute::get_named_enum_kind_id;
    let context = module.get_context();
    let mut changed = 0;
    for function in module.get_functions() {
        if function.get_string_attribute(at, ATTRIBUTE).is_none() {
            continue;
        }
        // LLVM accepts `optnone` only with `noinline` and without these.
        for other in ["optsize", "minsize", "alwaysinline", "inlinehint"] {
            function.remove_enum_attribute(at, kind(other));
        }
        for name in ["noinline", "optnone"] {
            function.add_attribute(at, context.create_enum_attribute(kind(name), 0));
        }
        changed += 1;
    }
    changed
}
