//! Cold arms stay cold through the statepoint rewrite and the optimizer.
//!
//! LLVM learns that a call is unlikely from `cold`. Block frequencies follow,
//! and with them block placement and the register allocator's split and spill
//! decisions: a value that is live across an unlikely call is saved and
//! restored next to that call instead of living in memory on the likely path.
//!
//! The emitter states every slow arm: a block created with
//! `LlFunction::create_cold_block` weighs the branches into it unlikely, and
//! every call emitted into it carries the `cold` call-site attribute
//! (`LlBlock::push_inst`). The site, not the declaration:
//! `rewrite-statepoints-for-gc` runs before the optimizer and replaces a
//! collecting call by `gc.statepoint(..., @callee, ...)`, keeping the
//! attributes of the call SITE only.
//!
//! Two passes carry the statement:
//! - [`apply`], before the rewrite: a conditional branch with exactly one side
//!   that cannot avoid a cold call site and no weights yet gets the
//!   `branch_weights` an `llvm.expect` on its condition would give (the
//!   emitter weighs the branch into the arm; this reaches the tests in front
//!   of it).
//! - [`reassert`], after the optimizer: the same branches get those weights
//!   again, whatever they carry. The optimizer does not keep them: LLVM 22's
//!   JumpThreading (`updatePredecessorProfileMetadata`) walks from a phi's
//!   incoming block up through a `switch` that SimplifyCFG made of a chain of
//!   tests as if it were straight-line code, and writes the INVERSE weights
//!   on the guard above it (the fast side at 1/2001). The code generator then
//!   spills the hot loop around a call that never runs. Only `!prof` changes;
//!   no instruction, operand or edge does.
//!
//! Each half alone is another roll of the register allocator and was
//! measured slower; they are one rule.
//!
//! Nothing about a call changes: same callee, same convention, same
//! statepoint, same roots. The cost is code size: the save and restore that
//! one spill could share sit at each cold call.

use inkwell::module::Module;
use inkwell::values::{AsValueRef, FunctionValue, InstructionOpcode};
use llvm_sys::core::*;
use llvm_sys::prelude::*;
use llvm_sys::LLVMAttributeFunctionIndex;
use std::collections::HashSet;

/// The emitter's one cold-arm ratio ([`crate::inst::COLD_ARM_WEIGHTS`]).
const LIKELY: u64 = crate::inst::COLD_ARM_WEIGHTS.0 as u64;
const UNLIKELY: u64 = crate::inst::COLD_ARM_WEIGHTS.1 as u64;

/// Before the statepoint rewrite. Returns (cold call sites, branches weighted).
pub(super) fn apply(module: &Module<'_>) -> (usize, usize) {
    if !crate::module::cold_paths_enabled() {
        return (0, 0);
    }
    let (sites, branches, _) = weigh(module, Pass::Fill);
    (sites, branches)
}

/// After the optimizer. Returns (cold call sites, branches rewritten, of them
/// branches whose weights said the opposite).
pub(super) fn reassert(module: &Module<'_>) -> (usize, usize, usize) {
    if !crate::module::cold_paths_enabled() {
        return (0, 0, 0);
    }
    weigh(
        module,
        Pass::Restore {
            inverted: sabotage_inverts(),
        },
    )
}

/// Negative control (`PERRY_COLD_ARM_SABOTAGE=invert`): the restored weights
/// name the slow arm as the likely side.
fn sabotage_inverts() -> bool {
    std::env::var("PERRY_COLD_ARM_SABOTAGE").as_deref() == Ok("invert")
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    /// Weigh only branches that carry no weights; sites count by their own
    /// attribute.
    Fill,
    /// Overwrite. A statepoint counts by its own attribute or its target's
    /// declaration, a plain call also by its callee's.
    Restore { inverted: bool },
}

/// Whether `site` (a call or invoke) is a cold call.
unsafe fn is_cold_site(site: LLVMValueRef, cold_kind: u32, statepoint_id: u32, pass: Pass) -> bool {
    unsafe {
        if !LLVMGetCallSiteEnumAttribute(site, LLVMAttributeFunctionIndex, cold_kind).is_null() {
            return true;
        }
        if pass == Pass::Fill {
            return false;
        }
        let declared_cold = |callee: LLVMValueRef| {
            !callee.is_null()
                && !LLVMIsAFunction(callee).is_null()
                && !LLVMGetEnumAttributeAtIndex(callee, LLVMAttributeFunctionIndex, cold_kind)
                    .is_null()
        };
        let callee = LLVMGetCalledValue(site);
        if declared_cold(callee) {
            return true;
        }
        // `gc.statepoint(id, patch bytes, target, ...)`
        statepoint_id != 0
            && !callee.is_null()
            && !LLVMIsAFunction(callee).is_null()
            && LLVMGetIntrinsicID(callee) == statepoint_id
            && LLVMGetNumArgOperands(site) > 2
            && declared_cold(LLVMGetOperand(site, 2))
    }
}

/// Returns (cold call sites, branches weighted, of them contradicted before).
fn weigh(module: &Module<'_>, pass: Pass) -> (usize, usize, usize) {
    let (mut sites, mut branches, mut contradicted) = (0, 0, 0);
    unsafe {
        let ctx = LLVMGetModuleContext(module.as_mut_ptr());
        let cold_kind = LLVMGetEnumAttributeKindForName(c"cold".as_ptr(), 4);
        let prof_kind = LLVMGetMDKindIDInContext(ctx, c"prof".as_ptr(), 4);
        let i32_ty = LLVMInt32TypeInContext(ctx);
        let statepoint = c"llvm.experimental.gc.statepoint";
        let statepoint_id = LLVMLookupIntrinsicID(statepoint.as_ptr(), statepoint.to_bytes().len());
        for function in module.get_functions() {
            let (s, b, c) = weigh_function(
                function,
                pass,
                ctx,
                cold_kind,
                prof_kind,
                i32_ty,
                statepoint_id,
            );
            sites += s;
            branches += b;
            contradicted += c;
        }
    }
    (sites, branches, contradicted)
}

unsafe fn weigh_function(
    function: FunctionValue<'_>,
    pass: Pass,
    ctx: LLVMContextRef,
    cold_kind: u32,
    prof_kind: u32,
    i32_ty: LLVMTypeRef,
    statepoint_id: u32,
) -> (usize, usize, usize) {
    unsafe {
        let (mut sites, mut branches, mut contradicted) = (0, 0, 0);
        let mut blocks: Vec<LLVMBasicBlockRef> = Vec::new();
        let mut cold: HashSet<LLVMBasicBlockRef> = HashSet::new();
        for block in function.get_basic_blocks() {
            blocks.push(block.as_mut_ptr());
            for instruction in block.get_instructions() {
                if !matches!(
                    instruction.get_opcode(),
                    InstructionOpcode::Call | InstructionOpcode::Invoke
                ) {
                    continue;
                }
                if is_cold_site(instruction.as_value_ref(), cold_kind, statepoint_id, pass) {
                    sites += 1;
                    cold.insert(block.as_mut_ptr());
                }
            }
        }
        if cold.is_empty() {
            return (0, 0, 0);
        }
        let branch = |block: LLVMBasicBlockRef| {
            let terminator = LLVMGetBasicBlockTerminator(block);
            (!terminator.is_null() && super::branch::is_br(terminator)).then_some(terminator)
        };
        // A block whose every way on leads into a cold block cannot avoid the
        // call either.
        loop {
            let mut grew = false;
            for &block in &blocks {
                if cold.contains(&block) {
                    continue;
                }
                let Some(br) = branch(block) else { continue };
                let n = LLVMGetNumSuccessors(br);
                if n > 0 && (0..n).all(|i| cold.contains(&LLVMGetSuccessor(br, i))) {
                    cold.insert(block);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        for &block in &blocks {
            if cold.contains(&block) {
                continue;
            }
            let Some(br) = branch(block) else { continue };
            if !super::branch::is_cond_br(br) {
                continue;
            }
            let taken = cold.contains(&LLVMGetSuccessor(br, 0));
            let not_taken = cold.contains(&LLVMGetSuccessor(br, 1));
            if taken == not_taken {
                continue;
            }
            let old = LLVMGetMetadata(br, prof_kind);
            let inverted = match pass {
                Pass::Fill if !old.is_null() => continue,
                Pass::Fill => false,
                Pass::Restore { inverted } => {
                    if !old.is_null() && favours(old, taken) {
                        contradicted += 1;
                    }
                    inverted
                }
            };
            let weight = |is_cold: bool| {
                let w = if is_cold != inverted {
                    UNLIKELY
                } else {
                    LIKELY
                };
                LLVMValueAsMetadata(LLVMConstInt(i32_ty, w, 0))
            };
            let mut operands = [
                LLVMMDStringInContext2(ctx, c"branch_weights".as_ptr(), 14),
                weight(taken),
                weight(not_taken),
            ];
            let node = LLVMMDNodeInContext2(ctx, operands.as_mut_ptr(), operands.len());
            LLVMSetMetadata(br, prof_kind, LLVMMetadataAsValue(ctx, node));
            branches += 1;
        }
        (sites, branches, contradicted)
    }
}

/// Whether the `branch_weights` node `prof` of a two-way branch gives the
/// cold side (`cold_taken`: successor 0) the larger weight.
unsafe fn favours(prof: LLVMValueRef, cold_taken: bool) -> bool {
    unsafe {
        let n = LLVMGetMDNodeNumOperands(prof) as usize;
        if n < 3 {
            return false;
        }
        let mut ops = vec![std::ptr::null_mut(); n];
        LLVMGetMDNodeOperands(prof, ops.as_mut_ptr());
        let value = |v: LLVMValueRef| {
            (!v.is_null() && !LLVMIsAConstantInt(v).is_null())
                .then(|| LLVMConstIntGetZExtValue(v) & 0xffff_ffff)
        };
        let (Some(taken), Some(not_taken)) = (value(ops[n - 2]), value(ops[n - 1])) else {
            return false;
        };
        if cold_taken {
            taken > not_taken
        } else {
            not_taken > taken
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inprocess::{parse_ir_text, statepoint_rewritten_ir_with_passes};
    use crate::linker::STATEPOINT_REWRITE_PASSES;
    use inkwell::context::Context;

    const IR: &str = r#"
declare void @js_gc_loop_safepoint() cold
declare void @js_object_get_field_slow() cold
declare void @plain()
declare i32 @personality(...)
define void @diamond(i1 %c, ptr %f) {
entry:
  br i1 %c, label %arm, label %join
arm:
  call void @js_gc_loop_safepoint() cold
  call void %f()
  br label %join
join:
  ret void
}
define void @cold_on_false(i1 %c) {
entry:
  br i1 %c, label %join, label %arm
arm:
  call void @js_gc_loop_safepoint() cold
  br label %join
join:
  ret void
}
define void @through_a_block(i1 %c, i1 %d) {
entry:
  br i1 %c, label %setup, label %join
setup:
  br i1 %d, label %arm.a, label %arm.b
arm.a:
  br label %arm
arm.b:
  br label %arm
arm:
  call void @js_gc_loop_safepoint() cold
  br label %join
join:
  ret void
}
define void @both_cold(i1 %c, i1 %d) {
entry:
  br i1 %d, label %pick, label %out
pick:
  br i1 %c, label %a, label %b
a:
  call void @js_gc_loop_safepoint() cold
  ret void
b:
  call void @js_gc_loop_safepoint() cold
  ret void
out:
  ret void
}
define void @not_cold(i1 %c) {
entry:
  br i1 %c, label %arm, label %join
arm:
  call void @plain()
  br label %join
join:
  ret void
}
define void @declared_cold_only(i1 %c) {
entry:
  br i1 %c, label %arm, label %join
arm:
  call void @js_object_get_field_slow()
  br label %join
join:
  ret void
}
define void @weighted_already(i1 %c) {
entry:
  br i1 %c, label %arm, label %join, !prof !0
arm:
  call void @js_gc_loop_safepoint() cold
  br label %join
join:
  ret void
}
define void @invoked(i1 %c) personality ptr @personality {
entry:
  br i1 %c, label %arm, label %join
arm:
  invoke void @js_gc_loop_safepoint() cold to label %join unwind label %pad
join:
  ret void
pad:
  %p = landingpad { ptr, i32 } cleanup
  resume { ptr, i32 } %p
}
!0 = !{!"branch_weights", i32 7, i32 9}
"#;

    fn marked() -> (String, (usize, usize)) {
        let ctx = Context::create();
        let module = parse_ir_text(&ctx, IR, "cold_paths").unwrap();
        let (sites, branches, _) = weigh(&module, Pass::Fill);
        module.verify().expect("marked module verifies");
        (module.print_to_string().to_string(), (sites, branches))
    }

    fn body<'a>(ir: &'a str, name: &str) -> &'a str {
        let start = ir
            .find(&format!("define void @{name}("))
            .unwrap_or_else(|| panic!("no @{name} in:\n{ir}"));
        let end = ir[start..].find("\n}\n").unwrap() + start;
        &ir[start..end]
    }

    /// The attribute group of the first line of `ir` that contains `needle`.
    fn site_attrs(ir: &str, needle: &str) -> String {
        let site = ir
            .lines()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("no `{needle}` in:\n{ir}"));
        let Some(group) = site.split(" #").nth(1) else {
            return String::new();
        };
        let head = format!(
            "attributes #{} = ",
            group.split_whitespace().next().unwrap()
        );
        ir.lines()
            .find(|l| l.starts_with(&head))
            .unwrap_or("")
            .to_string()
    }

    /// The node the `!prof !N` of the line of `text` containing `needle` names.
    fn weights<'a>(ir: &'a str, text: &str, needle: &str) -> Option<&'a str> {
        let line = text.lines().find(|l| l.contains(needle))?;
        let id = line.split("!prof !").nth(1)?.split_whitespace().next()?;
        let def = format!("\n!{id} = ");
        let at = ir.find(&def)? + def.len();
        ir[at..].lines().next()
    }

    #[test]
    fn a_cold_callee_marks_its_sites_and_the_branch_into_them() {
        let (ir, (sites, branches)) = marked();
        // diamond, cold_on_false, through_a_block, both_cold x2,
        // weighted_already, invoked.
        assert_eq!(sites, 7, "{ir}");
        // diamond, cold_on_false, through_a_block (entry), both_cold (entry),
        // invoked.
        assert_eq!(branches, 5, "{ir}");
        let diamond = body(&ir, "diamond");
        assert!(
            site_attrs(&ir, "call void @js_gc_loop_safepoint()").contains("cold"),
            "{ir}"
        );
        assert!(
            site_attrs(&ir, "invoke void @js_gc_loop_safepoint()").contains("cold"),
            "{ir}"
        );
        assert_eq!(
            weights(&ir, diamond, "br i1 %c"),
            Some("!{!\"branch_weights\", i32 1, i32 2000}"),
            "{ir}"
        );
        assert_eq!(
            weights(&ir, body(&ir, "cold_on_false"), "br i1 %c"),
            Some("!{!\"branch_weights\", i32 2000, i32 1}"),
            "{ir}"
        );
        assert_eq!(
            weights(&ir, body(&ir, "invoked"), "br i1 %c"),
            Some("!{!\"branch_weights\", i32 1, i32 2000}"),
            "{ir}"
        );
    }

    #[test]
    fn a_block_that_only_leads_into_a_cold_call_is_cold_too() {
        let (ir, _) = marked();
        let f = body(&ir, "through_a_block");
        assert_eq!(
            weights(&ir, f, "br i1 %c"),
            Some("!{!\"branch_weights\", i32 1, i32 2000}"),
            "{f}"
        );
        // `setup` chooses between two ways into the same call: neither side
        // is the likely one.
        assert_eq!(weights(&ir, f, "br i1 %d"), None, "{f}");
        let f = body(&ir, "both_cold");
        assert_eq!(weights(&ir, f, "br i1 %c"), None, "{f}");
        assert_eq!(
            weights(&ir, f, "br i1 %d"),
            Some("!{!\"branch_weights\", i32 1, i32 2000}"),
            "{f}"
        );
    }

    #[test]
    fn negative_controls_keep_their_calls_and_branches() {
        let (ir, _) = marked();
        let plain = body(&ir, "not_cold");
        assert!(!plain.contains("!prof"), "{ir}");
        assert_eq!(site_attrs(&ir, "call void @plain()"), "", "{ir}");
        // `cold` on a declaration alone does not make a helper a cold arm.
        assert!(!body(&ir, "declared_cold_only").contains("!prof"), "{ir}");
        assert_eq!(
            site_attrs(&ir, "call void @js_object_get_field_slow()"),
            "",
            "{ir}"
        );
        assert_eq!(site_attrs(&ir, "call void %f()"), "", "{ir}");
        assert_eq!(
            weights(&ir, body(&ir, "weighted_already"), "br i1 %c"),
            Some("!{!\"branch_weights\", i32 7, i32 9}"),
            "weights a lowering wrote are kept:\n{ir}"
        );
    }

    const GC_IR: &str = r#"
declare void @js_gc_loop_safepoint() cold
define ptr addrspace(1) @rooted(ptr addrspace(1) %p, i1 %c) gc "statepoint-example" {
entry:
  br i1 %c, label %arm, label %join
arm:
  call void @js_gc_loop_safepoint() cold
  br label %join
join:
  ret ptr addrspace(1) %p
}
"#;

    /// What this pass exists for: the rewrite drops the callee's `cold`
    /// (negative control) and keeps the call site's. The roots are the same
    /// either way.
    #[test]
    fn the_statepoint_rewrite_keeps_only_the_call_site_attribute() {
        let target = "x86_64-unknown-linux-gnu";
        let statepoint = "@llvm.experimental.gc.statepoint";
        // The control: the same module with `cold` on the declaration only.
        let declared_only = GC_IR.replace("safepoint() cold\n  br", "safepoint()\n  br");
        assert_ne!(declared_only, GC_IR);
        let unmarked = statepoint_rewritten_ir_with_passes(
            &declared_only,
            target,
            "unmarked",
            STATEPOINT_REWRITE_PASSES,
        )
        .unwrap();
        assert!(
            !site_attrs(&unmarked, statepoint).contains("cold"),
            "without the pass the statepoint does not say cold:\n{unmarked}"
        );
        assert!(!unmarked.contains("!prof"), "{unmarked}");

        let ctx = Context::create();
        let module = parse_ir_text(&ctx, GC_IR, "marked").unwrap();
        assert_eq!(weigh(&module, Pass::Fill), (1, 1, 0));
        let marked = statepoint_rewritten_ir_with_passes(
            &module.print_to_string().to_string(),
            target,
            "marked",
            STATEPOINT_REWRITE_PASSES,
        )
        .unwrap();
        assert!(
            site_attrs(&marked, statepoint).contains("cold"),
            "the statepoint carries `cold`:\n{marked}"
        );
        assert!(
            marked.contains("!\"branch_weights\", i32 1, i32 2000"),
            "{marked}"
        );
        let relocations = |ir: &str| ir.matches("@llvm.experimental.gc.relocate").count();
        assert!(relocations(&marked) > 0, "{marked}");
        assert_eq!(relocations(&marked), relocations(&unmarked));
        assert_eq!(
            marked.matches("\"gc-live\"").count(),
            unmarked.matches("\"gc-live\"").count()
        );
    }

    /// LLVM 22 JumpThreading (`updatePredecessorProfileMetadata`): `%join`'s
    /// branch is weighted for its fast side, its phi is `false` only from
    /// `%kinds`' DEFAULT edge, and the pass walks from `%kinds` through the
    /// `switch` to `%entry` as if every way out of `%kinds` were that edge.
    const INVERTED_IR: &str = r#"
declare void @miss()
declare void @fast(i32)
define void @guarded(i1 %guard, i32 %kind) {
entry:
  br i1 %guard, label %kinds, label %arm
arm:
  call void @miss() cold
  br label %done
kinds:
  switch i32 %kind, label %join [
    i32 1, label %one
    i32 2, label %two
  ]
one:
  br label %join
two:
  br label %join
join:
  %ok = phi i1 [ false, %kinds ], [ true, %one ], [ true, %two ]
  %v = phi i32 [ 0, %kinds ], [ 1, %one ], [ 2, %two ]
  br i1 %ok, label %hot, label %other, !prof !0
hot:
  call void @fast(i32 %v)
  br label %done
other:
  call void @fast(i32 7)
  br label %done
done:
  ret void
}
!0 = !{!"branch_weights", i32 2000, i32 1}
"#;

    fn jump_threaded() -> String {
        statepoint_rewritten_ir_with_passes(
            INVERTED_IR,
            "x86_64-unknown-linux-gnu",
            "inverted",
            "jump-threading",
        )
        .unwrap()
    }

    /// The guard's weights after `pass`, as (to the fast side, to the arm).
    fn guard_weights(ir: &str) -> (String, String) {
        let w = weights(ir, body(ir, "guarded"), "br i1 %guard").expect("the guard is weighted");
        let nums: Vec<&str> = w
            .split("i32 ")
            .skip(1)
            .map(|n| n.trim_end_matches(|c: char| !c.is_ascii_digit()))
            .collect();
        assert_eq!(nums.len(), 2, "{w}");
        let line = body(ir, "guarded")
            .lines()
            .find(|l| l.contains("br i1 %guard"))
            .unwrap();
        let arm_first = line.contains("br i1 %guard, label %arm");
        if arm_first {
            (nums[1].to_string(), nums[0].to_string())
        } else {
            (nums[0].to_string(), nums[1].to_string())
        }
    }

    #[test]
    fn a_weight_the_optimizer_inverted_is_restored() {
        let threaded = jump_threaded();
        let (fast, arm) = guard_weights(&threaded);
        assert!(
            fast.parse::<u64>().unwrap() * 1000 < arm.parse::<u64>().unwrap(),
            "JumpThreading no longer weighs the guard's fast side at 1/2001 \
             ({fast} : {arm}); the restore step stays as the guard:\n{threaded}"
        );
        let ctx = Context::create();
        let module = parse_ir_text(&ctx, &threaded, "restored").unwrap();
        let before = shape(&module.print_to_string().to_string());
        assert_eq!(weigh(&module, Pass::Restore { inverted: false }), (1, 1, 1));
        module.verify().expect("restored module verifies");
        let restored = module.print_to_string().to_string();
        assert_eq!(
            guard_weights(&restored),
            (LIKELY.to_string(), UNLIKELY.to_string()),
            "{restored}"
        );
        // Only `!prof` changed: every instruction line is the same without it.
        assert_eq!(shape(&restored), before);
    }

    /// The module's lines without metadata attachments and nodes.
    fn shape(ir: &str) -> Vec<String> {
        ir.lines()
            .filter(|l| !l.starts_with('!'))
            .map(|l| l.split(", !prof").next().unwrap().to_string())
            .collect()
    }

    /// Negative control: the sabotage names the arm as the likely side.
    #[test]
    fn the_sabotage_restores_the_inverse() {
        let ctx = Context::create();
        let module = parse_ir_text(&ctx, &jump_threaded(), "sabotaged").unwrap();
        assert_eq!(weigh(&module, Pass::Restore { inverted: true }), (1, 1, 1));
        let sabotaged = module.print_to_string().to_string();
        assert_eq!(
            guard_weights(&sabotaged),
            (UNLIKELY.to_string(), LIKELY.to_string()),
            "{sabotaged}"
        );
    }

    /// The restore step overwrites, the first pass only fills; a callee
    /// declared `cold` counts after the optimizer, where a plain call still
    /// shows it.
    #[test]
    fn restore_overwrites_and_reads_declarations() {
        let ctx = Context::create();
        let module = parse_ir_text(&ctx, IR, "restore").unwrap();
        let (sites, branches, contradicted) = weigh(&module, Pass::Restore { inverted: false });
        let ir = module.print_to_string().to_string();
        assert_eq!((sites, branches, contradicted), (8, 7, 0), "{ir}");
        for f in ["weighted_already", "declared_cold_only"] {
            assert_eq!(
                weights(&ir, body(&ir, f), "br i1 %c"),
                Some("!{!\"branch_weights\", i32 1, i32 2000}"),
                "{f}:\n{ir}"
            );
        }
        assert!(!body(&ir, "not_cold").contains("!prof"), "{ir}");
    }
}
