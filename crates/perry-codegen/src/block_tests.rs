// Regression witnesses for the LLVM basic-block builder.
#[test]
fn byte_owner_lifetime_uses_follow_only_actual_calls() {
    use crate::types::{DOUBLE, I32, PTR};
    let counter = std::rc::Rc::new(super::RegCounter::new());
    let mut block = super::LlBlock::new("entry", counter.clone());
    block.retain_byte_owner_root_slot("%owner");
    block.retain_byte_owner_root_slot("%owner");
    block.add(I32, "1", "2");
    block.call_void("js_shadow_slot_set", &[]);
    block.call(PTR, "js_native_buffer_data_ptr", &[]);
    assert!(
        !block
            .insts()
            .iter()
            .any(|i| i.scan_str().contains("asm sideeffect"))
    );
    block.call(DOUBLE, "collecting_callee", &[]);
    block.call_void("collecting_void_callee", &[]);
    let mut continuation = super::LlBlock::new("next", counter);
    continuation.call_indirect(DOUBLE, "%callback", &[(PTR, "null")]);
    let uses = block
        .insts()
        .iter()
        .chain(continuation.insts())
        .filter_map(|i| {
            let line = i.scan_str();
            line.contains("asm sideeffect").then_some(line)
        })
        .collect::<Vec<_>>();
    assert_eq!(uses.len(), 3);
    for line in uses {
        assert!(line.contains("\"r\""), "one exact root operand: {line}");
        assert!(
            line.contains("readnone"),
            "a lifetime use does not clobber memory"
        );
    }
}

#[test]
fn dropping_byte_owner_call_edge_turns_the_invariant_red() {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "block::tests::byte_owner_lifetime_uses_follow_only_actual_calls",
            "--nocapture",
        ])
        .env("PERRY_B4_SABOTAGE", "owner_call_edge")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&child.stdout).contains("running 1 test"));
    assert!(!child.status.success());
}
use super::*;
use crate::types::{DOUBLE, I32, I64, PTR};
use std::thread;

#[test]
fn completed_block_reclaims_emission_storage_without_changing_instructions() {
    let mut block = fresh();
    let bits = block.bitcast_double_to_i64("%arg");
    block.bitcast_i64_to_double("%other");
    block.ret(I64, &bits);
    block.instructions.reserve(1024);
    assert!(block.i64_from_double.capacity() > 0);
    assert!(block.double_from_i64.capacity() > 0);
    let before = block.to_ir();
    let capacity = block.instructions.capacity();
    block.reclaim_emission_storage();
    assert_eq!(block.to_ir(), before);
    assert_eq!(block.i64_from_double.capacity(), 0);
    assert_eq!(block.double_from_i64.capacity(), 0);
    assert!(block.instructions.capacity() < capacity);
    block.reclaim_emission_storage();
    assert_eq!(block.to_ir(), before);
}

fn fresh() -> LlBlock {
    LlBlock::new("entry.0", Rc::new(RegCounter::new()))
}

fn fresh_with(fast_math: bool, fp_contract_mode: FpContractMode) -> LlBlock {
    LlBlock::new_with_fp_flags(
        "entry.0",
        Rc::new(RegCounter::new()),
        FpFlags::new(fast_math, fp_contract_mode),
    )
}

#[test]
fn nanbox_bitcast_roundtrip_folds_to_source() {
    // #5334 lever C: i64 -> double -> i64 collapses to the original i64,
    // and the reverse collapses to the original double. Only the first
    // bitcast of each pair is emitted.
    let mut b = fresh();
    let dbl = b.bitcast_i64_to_double("%arg"); // %r1 = bitcast i64 %arg to double
    let back = b.bitcast_double_to_i64(&dbl); // folds -> %arg (no new instr)
    assert_eq!(back, "%arg");

    let unboxed = b.bitcast_double_to_i64("%v"); // %r2 = bitcast double %v to i64
    let reboxed = b.bitcast_i64_to_double(&unboxed); // folds -> %v
    assert_eq!(reboxed, "%v");

    assert_eq!(
        b.to_ir(),
        "entry.0:\n  %r1 = bitcast i64 %arg to double\n  %r2 = bitcast double %v to i64"
    );
}

#[test]
fn nanbox_bitcast_non_roundtrip_still_emits() {
    // A lone unbox with no inverse is untouched, and a fresh unbox of a
    // different value is not mistakenly folded.
    let mut b = fresh();
    let a = b.bitcast_double_to_i64("%a"); // %r1
    let c = b.bitcast_double_to_i64("%c"); // %r2 (different source, no fold)
    assert_eq!(a, "%r1");
    assert_eq!(c, "%r2");
    assert_eq!(
        b.to_ir(),
        "entry.0:\n  %r1 = bitcast double %a to i64\n  %r2 = bitcast double %c to i64"
    );
}

#[test]
fn fadd_emits_expected_ir_default() {
    // Default mode: no fast-math FMF flags emitted, bit-exact with
    // Node.
    let mut b = fresh();
    let r = b.fadd("1.0", "2.0");
    assert_eq!(r, "%r1");
    assert_eq!(b.to_ir(), "entry.0:\n  %r1 = fadd double 1.0, 2.0");
}

#[test]
fn fadd_emits_contract_when_fp_contract_on() {
    let mut b = fresh_with(false, FpContractMode::On);
    let r = b.fadd("1.0", "2.0");
    assert_eq!(r, "%r1");
    assert_eq!(b.to_ir(), "entry.0:\n  %r1 = fadd contract double 1.0, 2.0");
}

#[test]
fn fadd_emits_reassoc_when_fast_math_without_contract() {
    let mut b = fresh_with(true, FpContractMode::Off);
    let r = b.fadd("1.0", "2.0");
    assert_eq!(r, "%r1");
    assert_eq!(b.to_ir(), "entry.0:\n  %r1 = fadd reassoc double 1.0, 2.0");
}

#[test]
fn fadd_emits_reassoc_and_contract_when_both_enabled() {
    let mut b = fresh_with(true, FpContractMode::Fast);
    let r = b.fadd("1.0", "2.0");
    assert_eq!(r, "%r1");
    assert_eq!(
        b.to_ir(),
        "entry.0:\n  %r1 = fadd reassoc contract double 1.0, 2.0"
    );
}

#[test]
fn fp_flags_do_not_bleed_between_parallel_blocks() {
    let strict = thread::spawn(|| {
        let mut b = fresh_with(false, FpContractMode::Off);
        b.fmul("1.0", "2.0");
        b.to_ir()
    });
    let relaxed = thread::spawn(|| {
        let mut b = fresh_with(true, FpContractMode::On);
        b.fmul("1.0", "2.0");
        b.to_ir()
    });
    assert_eq!(
        strict.join().unwrap(),
        "entry.0:\n  %r1 = fmul double 1.0, 2.0"
    );
    assert_eq!(
        relaxed.join().unwrap(),
        "entry.0:\n  %r1 = fmul reassoc contract double 1.0, 2.0"
    );
}

#[test]
fn call_with_args() {
    let mut b = fresh();
    let r = b.call(DOUBLE, "js_nanbox_string", &[(I64, "%handle")]);
    assert_eq!(r, "%r1");
    assert!(
        b.to_ir()
            .contains("call double @js_nanbox_string(i64 %handle)")
    );
}

#[test]
fn active_stable_packed_proofs_are_dirtied_only_by_executed_non_intrinsic_calls() {
    let mut b = fresh();
    b.counter
        .push_stable_packed_revalidation_slot("%proof_dirty".to_string());
    b.call(DOUBLE, "llvm.fabs.f64", &[(DOUBLE, "%value")]);
    b.call_void("js_shadow_slot_bind", &[(I64, "0"), (PTR, "%root")]);
    b.call_void("js_write_barrier_root_nanbox", &[(I64, "%bits")]);
    b.call(DOUBLE, "js_dyn_index_get", &[(DOUBLE, "%object")]);
    b.call_indirect(DOUBLE, "%callback", &[(DOUBLE, "%value")]);
    b.counter
        .pop_stable_packed_revalidation_slot("%proof_dirty");
    b.call(DOUBLE, "js_dyn_index_get", &[(DOUBLE, "%object")]);

    let ir = b.to_ir();
    assert_eq!(
        ir.matches("store i1 1, ptr %proof_dirty").count(),
        2,
        "{ir}"
    );
    assert!(
        ir.find("call double @llvm.fabs.f64") < ir.find("store i1 1, ptr %proof_dirty"),
        "proof-preserving calls must not dirty the proof: {ir}"
    );
    let first_dirty = ir.find("store i1 1, ptr %proof_dirty").unwrap();
    assert!(
        ir.find("@js_shadow_slot_bind").unwrap() < first_dirty
            && ir.find("@js_write_barrier_root_nanbox").unwrap() < first_dirty,
        "GC bookkeeping must preserve the proof: {ir}"
    );
}

#[test]
fn direct_gc_leaf_call_places_the_callsite_attribute_after_arguments() {
    let mut b = fresh();
    let r = b.call_gc_leaf(DOUBLE, "guarded_reader", &[(I64, "%handle")]);
    assert_eq!(r, "%r1");
    assert_eq!(
        b.to_ir(),
        "entry.0:\n  %r1 = call double @guarded_reader(i64 %handle) \"gc-leaf-function\""
    );
}

#[test]
fn indirect_call_uses_opaque_pointer_syntax() {
    let mut b = fresh();
    let r = b.call_indirect(DOUBLE, "%callback", &[(I64, "%closure"), (DOUBLE, "%arg")]);
    assert_eq!(r, "%r1");
    assert_eq!(
        b.to_ir(),
        "entry.0:\n  %r1 = call double %callback(i64 %closure, double %arg)"
    );
}

#[test]
fn indirect_gc_leaf_call_places_the_callsite_attribute_after_arguments() {
    let mut b = fresh();
    let r = b.call_indirect_gc_leaf(DOUBLE, "%callback", &[(I64, "%closure"), (DOUBLE, "%arg")]);
    assert_eq!(r, "%r1");
    assert_eq!(
        b.to_ir(),
        "entry.0:\n  %r1 = call double %callback(i64 %closure, double %arg) \"gc-leaf-function\""
    );
}

#[test]
fn indirect_invoke_uses_opaque_pointer_syntax() {
    let mut b = fresh();
    b.counter.push_eh_scope("catch.0".to_string());
    let r = b.call_indirect(DOUBLE, "%callback", &[(I64, "%closure"), (DOUBLE, "%arg")]);
    assert_eq!(r, "%r1");
    assert_eq!(
        b.to_ir(),
        "entry.0:\n  %r1 = invoke double %callback(i64 %closure, double %arg) to label %eh.cont2 unwind label %catch.0\neh.cont2:"
    );
}

#[test]
fn indirect_gc_leaf_invoke_places_the_attribute_before_the_successor() {
    let mut b = fresh();
    b.counter.push_eh_scope("catch.0".to_string());
    let r = b.call_indirect_gc_leaf(DOUBLE, "%callback", &[(I64, "%closure"), (DOUBLE, "%arg")]);
    assert_eq!(r, "%r1");
    assert_eq!(
        b.to_ir(),
        "entry.0:\n  %r1 = invoke double %callback(i64 %closure, double %arg) \"gc-leaf-function\" to label %eh.cont2 unwind label %catch.0\neh.cont2:"
    );
}

#[test]
fn cold_property_miss_keeps_the_active_exception_edge() {
    let mut b = fresh();
    b.counter.push_eh_scope("catch.0".to_string());
    b.call(
        DOUBLE,
        "js_object_get_field_ic_miss_packed",
        &[
            (I64, "%receiver"),
            (I64, "%key"),
            (PTR, "%cache"),
            (PTR, "%packed"),
        ],
    );
    let ir = b.to_ir();
    assert!(
        ir.contains("invoke double @js_object_get_field_ic_miss_packed("),
        "{ir}"
    );
    assert!(ir.contains("unwind label %catch.0"), "{ir}");
    b.call(I32, "js_string_compare", &[(I64, "%a"), (I64, "%b")]);
    assert!(b.to_ir().contains("call i32 @js_string_compare("));
}

#[test]
fn terminator_blocks_further_emits() {
    let mut b = fresh();
    b.ret(DOUBLE, "0.0");
    // This would silently drop; we don't want extra lines after ret.
    let _ = b.fadd("1.0", "2.0");
    let ir = b.to_ir();
    assert!(ir.contains("ret double 0.0"));
    assert!(!ir.contains("fadd"));
}

#[test]
fn regs_are_function_unique_not_block_unique() {
    let counter = Rc::new(RegCounter::new());
    let mut b1 = LlBlock::new("a", counter.clone());
    let mut b2 = LlBlock::new("b", counter);
    let r1 = b1.fadd("1.0", "2.0");
    let r2 = b2.fadd("3.0", "4.0");
    assert_eq!(r1, "%r1");
    assert_eq!(r2, "%r2");
}

#[test]
fn widened_i32_source_stops_at_the_definition_of_the_value() {
    use crate::types::{DOUBLE, I32};
    let counter = std::rc::Rc::new(super::RegCounter::new());
    let mut other = super::LlBlock::new("other", counter.clone());
    let foreign = other.sitofp(I32, "%x", DOUBLE);
    let mut block = super::LlBlock::new("entry", counter);
    let signed = block.sitofp(I32, "%a", DOUBLE);
    let unsigned = block.uitofp(I32, "%b", DOUBLE);
    let sum = block.fadd(&signed, &unsigned);
    for _ in 0..4 {
        block.fadd("1.0", "2.0");
    }
    // Defined here by a widening: its source, from either cast.
    assert_eq!(block.widened_i32_source(&signed).as_deref(), Some("%a"));
    assert_eq!(block.widened_i32_source(&unsigned).as_deref(), Some("%b"));
    // Only `sitofp` gives a signed int32.
    assert_eq!(block.signed_i32_source(&signed).as_deref(), Some("%a"));
    assert_eq!(block.signed_i32_source(&unsigned), None);
    // Defined here by something else: the scan ends at that definition.
    assert_eq!(block.widened_i32_source(&sum), None);
    assert_eq!(block.signed_i32_source(&sum), None);
    // Not defined here: another block's register, a constant, a parameter.
    assert_eq!(block.widened_i32_source(&foreign), None);
    assert_eq!(block.widened_i32_source("1.0"), None);
    assert_eq!(block.widened_i32_source("%arg3"), None);
    assert_eq!(block.widened_i32_source("%this_closure"), None);
    // The fast ToInt32 of a widened double is the i32 itself, no conversion.
    let before = block.insts().len();
    assert_eq!(block.toint32_fast(&signed), "%a");
    assert_eq!(block.insts().len(), before);
    // A double that was not widened is converted.
    block.toint32_fast(&sum);
    assert!(block.insts().len() > before);
}

#[test]
fn a_branch_into_an_emitter_cold_arm_is_weighted_unlikely() {
    use crate::types::{I1, VOID};
    let mut f = crate::function::LlFunction::new("f", VOID, vec![(I1, "%c".to_string())]);
    let entry = f.create_block("entry").label.clone();
    let fast = f.create_block("x.fast").label.clone();
    let slow = f.create_cold_block("x.slow").label.clone();
    let other = f.create_block("x.other").label.clone();
    let rendered = |b: &super::LlBlock| {
        b.insts()
            .iter()
            .map(|i| {
                let mut line = String::new();
                i.render_into(&mut line);
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let block = f.block_mut(0).unwrap();
    assert_eq!(block.label, entry);
    block.cond_br("%c", &fast, &slow);
    let text = rendered(block);
    assert!(
        text.ends_with(&format!(
            "br i1 %c, label %{fast}, label %{slow}, !prof !{{!\"branch_weights\", i32 2000, i32 1}}"
        )),
        "{text}"
    );
    let block = f.block_mut(1).unwrap();
    block.cond_br("%c", &slow, &other);
    assert!(
        rendered(block).ends_with("i32 1, i32 2000}"),
        "{}",
        rendered(block)
    );
    // Neither side, or both sides, cold: no weights.
    let block = f.block_mut(3).unwrap();
    block.cond_br("%c", &fast, &other);
    assert!(!rendered(block).contains("!prof"));
    let block = f.block_mut(2).unwrap();
    block.cond_br("%c", &slow, &slow);
    assert!(!rendered(block).contains("!prof"));
}

/// R-COLD-ARM: every call emitted into a slow arm says `cold` at its site
/// (direct, void, indirect), and the same calls in a plain block do not.
#[test]
fn a_call_in_an_emitter_cold_arm_says_cold_at_the_site() {
    use crate::types::{DOUBLE, I1, I64, VOID};
    if !crate::module::cold_paths_enabled() {
        return;
    }
    let mut f = crate::function::LlFunction::new("f", VOID, vec![(I1, "%c".to_string())]);
    f.create_block("x.fast");
    f.create_cold_block("x.slow");
    let rendered = |b: &super::LlBlock| {
        b.insts()
            .iter()
            .map(|i| {
                let mut line = String::new();
                i.render_into(&mut line);
                line
            })
            .collect::<Vec<_>>()
    };
    let mut lines = Vec::new();
    for index in 0..2 {
        let block = f.block_mut(index).unwrap();
        block.call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, "0.0"), (DOUBLE, "0.0")],
        );
        block.call_void("js_gc_loop_safepoint", &[]);
        block.call_indirect(I64, "%fp", &[(I64, "0")]);
        // An intrinsic is no call the arm makes.
        block.call(I1, "llvm.expect.i1", &[(I1, "%c"), (I1, "true")]);
        // Nor is a root-lowering directive: the native-roots lowering reads
        // the line as written (`parse_shadow_set`) and erases it.
        block.call_void(
            "js_shadow_slot_set",
            &[(crate::types::I32, "0"), (I64, "0")],
        );
        lines.push(rendered(block));
    }
    let (plain, cold) = (&lines[0], &lines[1]);
    assert_eq!(plain.len(), 5, "{plain:?}");
    assert!(plain.iter().all(|l| !l.contains("cold")), "{plain:?}");
    for (line, callee) in cold
        .iter()
        .zip(["@js_dyn_index_get(", "@js_gc_loop_safepoint(", "%fp("])
    {
        assert!(line.contains(callee) && line.ends_with(") cold"), "{line}");
    }
    assert!(!cold[3].contains("cold"), "{}", cold[3]);
    assert!(
        cold[4].ends_with("@js_shadow_slot_set(i32 0, i64 0)"),
        "{}",
        cold[4]
    );
}

/// R-RELEASE-ENTRY: the release point stands directly before a call that may
/// create a native cell, after the instructions that evaluate its arguments;
/// other runtime calls, re-entering ones too, get none, and neither does a
/// target whose compiled loops poll.
#[test]
fn a_call_that_may_create_a_native_cell_runs_owed_releases_after_its_arguments() {
    use crate::types::{DOUBLE, VOID};
    let row = |births_native| {
        let mut row = perry_gc_effects::Entry::unknown(perry_gc_effects::Class::Reenters, true);
        row.births_native = births_native;
        row
    };
    let table = [
        ("js_makes_a_cell".to_string(), row(true)),
        ("js_reenters_only".to_string(), row(false)),
    ]
    .into_iter()
    .collect();
    let effects = std::sync::Arc::new(crate::gc_call_effects::GcEffects::from_sidecar(&table));
    let calls = |scan: bool| {
        let _pin = if scan {
            crate::codegen::helpers::NativeRootsPin::scan()
        } else {
            crate::codegen::helpers::NativeRootsPin::shadow()
        };
        let mut f = crate::function::LlFunction::new("f", VOID, vec![]);
        f.set_gc_effects(std::sync::Arc::clone(&effects));
        f.create_block("entry");
        let block = f.block_mut(0).unwrap();
        let argument = block.call(DOUBLE, "js_reenters_only", &[]);
        block.call(DOUBLE, "js_makes_a_cell", &[(DOUBLE, &argument)]);
        // An extension crate defines it: no row of the archives.
        block.call(DOUBLE, "js_better_sqlite3_open", &[(DOUBLE, &argument)]);
        block.call(DOUBLE, "perry_fn_user", &[(DOUBLE, &argument)]);
        block
            .insts()
            .iter()
            .map(|i| {
                let mut line = String::new();
                i.render_into(&mut line);
                let name = line.split('@').nth(1).unwrap_or("");
                name.split('(').next().unwrap_or("").to_string()
            })
            .collect::<Vec<_>>()
    };
    let entry = crate::gc_call_effects::NATIVE_ENTRY;
    assert_eq!(
        calls(true),
        [
            "js_reenters_only",
            entry,
            "js_makes_a_cell",
            entry,
            "js_better_sqlite3_open",
            "perry_fn_user"
        ]
    );
    assert!(!calls(false).iter().any(|c| c == entry));
}
