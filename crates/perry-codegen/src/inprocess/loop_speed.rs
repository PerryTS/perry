//! Functions that hold a loop are optimized for speed, the rest for size.
//!
//! The application level is `-Os`: every generated definition carries
//! `optsize` (`linker::application_size_function_attrs`). In LLVM the passes
//! take the size decision per function from that attribute: the inliner's
//! threshold per caller, unrolling, loop rotation, vectorization, instruction
//! selection and block placement. The size LEVEL of the pipeline adds only a
//! module-wide inline threshold on top, and LLVM 23 removed it. So one module
//! runs the `O2` pipeline and the attribute separates the two kinds of
//! function ([`super::optimize_emit::optimization_pipeline`]).
//!
//! The structure decides: a function whose control-flow graph has a cycle once
//! Perry's own inlining is done loses `optsize`. Code outside a loop runs at
//! most once per call of its function, so its speed is the speed of the loop
//! that calls it, and that loop's function is where LLVM decides to inline it.
//!
//! An explicit `-Oz` (`minsize`) is a request for size everywhere and stays.
//! WebAssembly stays at the size level too: its binaries are downloaded.

use inkwell::module::Module;
use inkwell::values::{AsValueRef, FunctionValue};
use llvm_sys::LLVMAttributeFunctionIndex;
use llvm_sys::core::*;
use std::collections::HashMap;

/// Whether `opt` at `effective_target` is the level this rule refines.
pub(super) fn applies(opt: char, effective_target: &str) -> bool {
    opt == 's' && !effective_target.starts_with("wasm32")
}

/// Drop `optsize` from every definition of `module` that holds a loop.
/// Returns how many lost it.
pub(super) fn apply(module: &Module<'_>) -> usize {
    let kind = |name: &std::ffi::CStr| unsafe {
        LLVMGetEnumAttributeKindForName(name.as_ptr(), name.to_bytes().len())
    };
    let (optsize, minsize) = (kind(c"optsize"), kind(c"minsize"));
    let index = LLVMAttributeFunctionIndex;
    let mut changed = 0;
    for function in module.get_functions() {
        let f = function.as_value_ref();
        unsafe {
            if LLVMGetEnumAttributeAtIndex(f, index, optsize).is_null()
                || !LLVMGetEnumAttributeAtIndex(f, index, minsize).is_null()
                || !has_loop(function)
            {
                continue;
            }
            LLVMRemoveEnumAttributeAtIndex(f, index, optsize);
        }
        changed += 1;
    }
    changed
}

/// Whether a cycle is reachable from the entry block. Depth first, without
/// recursion: generated bodies reach tens of thousands of blocks.
pub(super) fn has_loop(function: FunctionValue<'_>) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        OnPath,
        Done,
    }
    let Some(entry) = function.get_first_basic_block() else {
        return false;
    };
    let entry = entry.as_mut_ptr();
    let mut state = HashMap::from([(entry, State::OnPath)]);
    // (block, next successor to visit)
    let mut path = vec![(entry, 0)];
    while let Some((block, next)) = path.last_mut() {
        let successor = unsafe {
            let end = LLVMGetBasicBlockTerminator(*block);
            (!end.is_null() && *next < LLVMGetNumSuccessors(end))
                .then(|| LLVMGetSuccessor(end, *next))
        };
        let Some(successor) = successor else {
            state.insert(*block, State::Done);
            path.pop();
            continue;
        };
        *next += 1;
        match state.get(&successor) {
            Some(State::OnPath) => return true,
            Some(State::Done) => {}
            None => {
                state.insert(successor, State::OnPath);
                path.push((successor, 0));
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inprocess::parse_ir_text;
    use inkwell::context::Context;

    const IR: &str = r#"
declare i32 @personality(...)
declare void @work()
define void @straight(i1 %c) optsize {
entry:
  br i1 %c, label %a, label %b
a:
  br label %join
b:
  br label %join
join:
  ret void
}
define void @looping(i1 %again) optsize {
entry:
  br label %loop
loop:
  br i1 %again, label %loop, label %exit
exit:
  ret void
}
define void @through_unwind(i1 %again) optsize personality ptr @personality {
entry:
  br label %head
head:
  invoke void @work() to label %exit unwind label %pad
pad:
  %p = landingpad { ptr, i32 } catch ptr null
  br label %head
exit:
  ret void
}
define void @loop_never_reached(i1 %again) optsize {
entry:
  ret void
loop:
  br i1 %again, label %loop, label %exit
exit:
  ret void
}
define void @smallest(i1 %again) minsize optsize {
entry:
  br label %loop
loop:
  br i1 %again, label %loop, label %exit
exit:
  ret void
}
"#;

    fn sized_for_speed(ir: &str) -> (usize, Vec<String>) {
        let context = Context::create();
        let module = parse_ir_text(&context, ir, "loop_speed_test").unwrap();
        let changed = apply(&module);
        module.verify().unwrap();
        let optsize = unsafe { LLVMGetEnumAttributeKindForName(c"optsize".as_ptr(), 7) };
        let names = module
            .get_functions()
            .filter(|f| f.count_basic_blocks() > 0)
            .filter(|f| unsafe {
                LLVMGetEnumAttributeAtIndex(f.as_value_ref(), LLVMAttributeFunctionIndex, optsize)
                    .is_null()
            })
            .map(|f| f.get_name().to_string_lossy().into_owned())
            .collect();
        (changed, names)
    }

    #[test]
    fn only_a_reachable_cycle_takes_the_size_attribute_off() {
        let (changed, names) = sized_for_speed(IR);
        assert_eq!(changed, 2);
        assert_eq!(names, ["looping", "through_unwind"]);
    }

    #[test]
    fn a_deep_body_needs_no_stack() {
        let mut ir = String::from("define void @deep() optsize {\nentry:\n  br label %b0\n");
        for i in 0..200_000 {
            ir.push_str(&format!("b{i}:\n  br label %b{}\n", i + 1));
        }
        ir.push_str("b200000:\n  ret void\n}\n");
        assert_eq!(sized_for_speed(&ir).0, 0);
    }

    #[test]
    fn webassembly_and_explicit_levels_are_left_alone() {
        assert!(applies('s', "x86_64-unknown-linux-gnu"));
        assert!(applies('s', "arm64-apple-macosx"));
        assert!(!applies('s', "wasm32-wasip1"));
        for level in ['0', '1', '2', '3', 'z'] {
            assert!(!applies(level, "x86_64-unknown-linux-gnu"));
        }
    }
}
