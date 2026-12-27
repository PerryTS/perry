//! Small functions of native files are inlined before LLVM's own inliner runs.
//!
//! LLVM inlines from the callees up. A small function that calls a large one,
//! say for a rare slow path, first takes in the large one when nothing else
//! calls that, is then too large itself, and stays a call in every loop. So
//! Perry judges a function by the body it has in the source, before anything
//! is inlined into it, and inlines the small ones first. The large one keeps
//! its calls, and LLVM decides about each of them.
//!
//! Only a function that calls another one can grow like this. LLVM decides
//! about all others as before.
//!
//! The mark is on a call, not on a function: a small function takes in the
//! small ones it calls while there is room, and keeps the other calls.

use inkwell::module::Module;
use inkwell::values::AsValueRef;
use llvm_sys::core::*;
use llvm_sys::prelude::*;
use llvm_sys::{LLVMAttributeFunctionIndex, LLVMOpcode};
use std::collections::HashMap;

/// The pass that inlines what [`mark`] chose.
pub(super) const PASS: &str = "always-inline";

/// Instructions of a small function, with those of the functions that are
/// inlined into it here. LLVM's limit is 250 with 5 for an instruction, so it
/// would inline a body of this size as well.
const MAX_INSTRUCTIONS: usize = 40;

/// What a call costs besides its arguments, as in LLVM.
const CALL: usize = 5;

struct Call {
    site: LLVMValueRef,
    callee: LLVMValueRef,
}

#[derive(Default)]
struct Body {
    instructions: usize,
    /// The calls of functions of the module, in their order.
    calls: Vec<Call>,
    /// It may be inlined: it has no loop, and nothing says it stays.
    is_open: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Size {
    /// Still being measured: a function that gets back here is recursive.
    Pending,
    Small(usize),
    /// Large, recursive, or decided by LLVM because it calls no other one.
    Other,
}

/// Marks the calls of small functions in `module`, if it has the native files,
/// and returns whether there are any.
pub(super) fn mark(module: &Module<'_>) -> bool {
    if module.get_global_metadata_size(crate::native_mode::MARKER) == 0 {
        return false;
    }
    let kind = |name: &std::ffi::CStr| unsafe {
        LLVMGetEnumAttributeKindForName(name.as_ptr(), name.to_bytes().len())
    };
    let (always, never) = (kind(c"alwaysinline"), kind(c"noinline"));
    let index = LLVMAttributeFunctionIndex;
    // In the order of the module, so that every build decides the same.
    let mut functions = Vec::new();
    let mut bodies = HashMap::new();
    for function in module.get_functions() {
        if function.count_basic_blocks() > 0 {
            let f = function.as_value_ref();
            let mut body = body(f);
            let is_kept = unsafe { !LLVMGetEnumAttributeAtIndex(f, index, never).is_null() };
            body.is_open = !is_kept && !super::loop_speed::has_loop(function);
            functions.push(f);
            bodies.insert(f, body);
        }
    }
    let mut sizes = HashMap::new();
    let mut sites = Vec::new();
    for function in &functions {
        measure(*function, &bodies, &mut sizes, &mut sites);
    }
    // The others have no limit: they take in every small one.
    for function in &functions {
        if sizes[function] == Size::Other {
            let small = |c: &&Call| matches!(sizes.get(&c.callee), Some(Size::Small(_)));
            sites.extend(bodies[function].calls.iter().filter(small).map(|c| c.site));
        }
    }
    for site in &sites {
        unsafe {
            let context = LLVMGetModuleContext(module.as_mut_ptr());
            LLVMAddCallSiteAttribute(*site, index, LLVMCreateEnumAttribute(context, always, 0));
        }
    }
    !sites.is_empty()
}

/// Finds the size of a function and of those it calls, and adds the calls in
/// small functions that are inlined to `sites`. Such a call goes to a function
/// whose size was known before, so these calls never form a circle. Without
/// recursion: a chain of calls may be long.
fn measure(
    function: LLVMValueRef,
    bodies: &HashMap<LLVMValueRef, Body>,
    sizes: &mut HashMap<LLVMValueRef, Size>,
    sites: &mut Vec<LLVMValueRef>,
) {
    if sizes.contains_key(&function) {
        return;
    }
    struct Step {
        function: LLVMValueRef,
        /// The next of its calls.
        next: usize,
        size: usize,
        is_small: bool,
        inlined: Vec<LLVMValueRef>,
    }
    let start = |function| {
        let body = &bodies[&function];
        Step {
            function,
            next: 0,
            size: body.instructions,
            is_small: body.is_open
                && !body.calls.is_empty()
                && body.instructions <= MAX_INSTRUCTIONS,
            inlined: Vec::new(),
        }
    };
    sizes.insert(function, Size::Pending);
    let mut path = vec![start(function)];
    while let Some(step) = path.last_mut() {
        let calls = &bodies[&step.function].calls;
        let Some(call) = calls.get(step.next).filter(|_| step.is_small) else {
            let size = match step.is_small {
                true => Size::Small(step.size),
                false => Size::Other,
            };
            sizes.insert(step.function, size);
            if step.is_small {
                sites.append(&mut step.inlined);
            }
            path.pop();
            continue;
        };
        match sizes.get(&call.callee) {
            // Comes back to this call when the size is known.
            None => {
                sizes.insert(call.callee, Size::Pending);
                path.push(start(call.callee));
                continue;
            }
            Some(Size::Pending) => step.is_small = false,
            Some(Size::Small(size)) if step.size + size <= MAX_INSTRUCTIONS => {
                step.size += size;
                step.inlined.push(call.site);
            }
            Some(_) => {}
        }
        step.next += 1;
    }
}

/// Counts what is left once the locals are in registers. A fixed distance is
/// part of the access, and an array is a pair of values.
fn body(function: LLVMValueRef) -> Body {
    let mut body = Body::default();
    let is_local = |value: LLVMValueRef| unsafe { !LLVMIsAAllocaInst(value).is_null() };
    let is_fixed = |i: LLVMValueRef| unsafe {
        let mut indices = 1..LLVMGetNumOperands(i) as u32;
        indices.all(|n| !LLVMIsAConstantInt(LLVMGetOperand(i, n)).is_null())
    };
    unsafe {
        let mut block = LLVMGetFirstBasicBlock(function);
        while !block.is_null() {
            let mut i = LLVMGetFirstInstruction(block);
            while !i.is_null() {
                body.instructions += match LLVMGetInstructionOpcode(i) {
                    LLVMOpcode::LLVMAlloca => 0,
                    LLVMOpcode::LLVMLoad if is_local(LLVMGetOperand(i, 0)) => 0,
                    LLVMOpcode::LLVMStore if is_local(LLVMGetOperand(i, 1)) => 0,
                    LLVMOpcode::LLVMUncondBr => 0,
                    LLVMOpcode::LLVMInsertValue | LLVMOpcode::LLVMExtractValue => 0,
                    LLVMOpcode::LLVMGetElementPtr if is_fixed(i) => 0,
                    LLVMOpcode::LLVMCall => {
                        let callee = LLVMGetCalledValue(i);
                        if !LLVMIsAFunction(callee).is_null() && LLVMIsDeclaration(callee) == 0 {
                            body.calls.push(Call { site: i, callee });
                        }
                        match LLVMIsAFunction(callee).is_null() || LLVMGetIntrinsicID(callee) == 0 {
                            true => CALL + LLVMGetNumArgOperands(i) as usize,
                            false => 1,
                        }
                    }
                    _ => 1,
                };
                i = LLVMGetNextInstruction(i);
            }
            block = LLVMGetNextBasicBlock(block);
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inprocess::parse_ir_text;
    use inkwell::context::Context;

    /// The marked calls in a module with these definitions, as "from to".
    fn marked(is_native: bool, definitions: &str) -> Vec<String> {
        let marker = match is_native {
            true => "!perry.native_mode = !{!0}\n!0 = !{}\n",
            false => "",
        };
        let context = Context::create();
        let text = format!("{marker}{definitions}");
        let module = parse_ir_text(&context, &text, "small").unwrap();
        let is_any = mark(&module);
        module.verify().unwrap();
        let always = unsafe { LLVMGetEnumAttributeKindForName(c"alwaysinline".as_ptr(), 12) };
        let index = LLVMAttributeFunctionIndex;
        let mut names = Vec::new();
        for function in module.get_functions() {
            let from = function.get_name().to_string_lossy().into_owned();
            for call in body(function.as_value_ref()).calls {
                if unsafe { !LLVMGetCallSiteEnumAttribute(call.site, index, always).is_null() } {
                    let mut length = 0;
                    let to = unsafe {
                        std::ffi::CStr::from_ptr(LLVMGetValueName2(call.callee, &mut length))
                    };
                    names.push(format!("{from} {}", to.to_string_lossy()));
                }
            }
        }
        assert_eq!(is_any, !names.is_empty());
        names
    }

    /// A function that calls another one: 7 instructions and these additions.
    fn caller(name: &str, callee: &str, adds: usize, attributes: &str) -> String {
        let mut text = format!(
            "define i32 @{name}(i32 %x) {attributes} {{\n  %l = alloca i32\n  \
             store i32 %x, ptr %l\n  %v0 = load i32, ptr %l\n"
        );
        for i in 0..adds {
            text += &format!("  %v{} = add i32 %v{i}, %x\n", i + 1);
        }
        text + &format!("  %r = call i32 @{callee}(i32 %v{adds})\n  ret i32 %r\n}}\n")
    }

    const LARGE: &str = "define i32 @large(i32 %x) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %n, %loop ]
  %n = add i32 %i, 1
  %c = icmp ult i32 %n, %x
  br i1 %c, label %loop, label %exit
exit:
  ret i32 %n
}
";

    #[test]
    fn a_call_of_a_small_function_that_calls_another_one_is_marked() {
        let user = caller("user", "small", 50, "");
        let of = |small: &str| format!("{LARGE}{small}{user}");
        let small = of(&caller("small", "large", 3, ""));
        assert_eq!(marked(true, &small), ["user small"]);
        assert!(marked(false, &small).is_empty());
        // Kept as a call, without a call, or a call of a C function only.
        assert!(marked(true, &of(&caller("small", "large", 3, "noinline"))).is_empty());
        assert!(marked(true, &of("define i32 @small(i32 %x) {\n  ret i32 %x\n}\n")).is_empty());
        let outside = format!("declare i32 @read(i32)\n{}", caller("small", "read", 3, ""));
        assert!(marked(true, &of(&outside)).is_empty());
    }

    #[test]
    fn only_what_becomes_code_counts() {
        let user = caller("user", "small", 50, "");
        for (adds, expected) in [(33, vec!["user small"]), (34, vec![])] {
            let small = caller("small", "large", adds, "").replace(
                "  %r = call",
                "  %p = insertvalue { ptr, i32 } poison, ptr %l, 0
  %q = extractvalue { ptr, i32 } %p, 0
  %g = getelementptr i8, ptr %q, i64 8
  %r = call",
            );
            assert_eq!(marked(true, &format!("{LARGE}{small}{user}")), expected);
        }
    }

    #[test]
    fn a_callee_that_does_not_fit_stays_a_call_in_a_small_function() {
        let user = caller("user", "f", 50, "");
        let inner = caller("inner", "large", 10, "");
        for (adds, expected) in [
            (16, vec!["f inner", "user f"]),
            (17, vec!["user f"]),
            (33, vec!["user f"]),
            (34, vec!["f inner"]),
        ] {
            let f = caller("f", "inner", adds, "");
            assert_eq!(marked(true, &format!("{LARGE}{inner}{f}{user}")), expected);
        }
    }

    #[test]
    fn the_marked_calls_are_never_a_circle() {
        assert!(marked(true, &caller("f", "f", 1, "")).is_empty());
        let circle = caller("a", "b", 1, "") + &caller("b", "c", 1, "") + &caller("c", "a", 1, "");
        assert_eq!(marked(true, &circle), ["a b", "c a"]);
    }

    #[test]
    fn a_long_chain_of_calls_needs_no_stack() {
        let mut chain = String::new();
        for i in 0..50_000 {
            chain += &caller(&format!("f{i}"), &format!("f{}", i + 1), 0, "");
        }
        chain += &caller("f50000", "large", 0, "");
        // Seven instructions each: 7, 14, 21, 28, 35, and the next one takes in none.
        assert_eq!(marked(true, &format!("{chain}{LARGE}")).len(), 40_000);
    }
}
