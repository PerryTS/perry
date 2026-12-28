use super::*;
use crate::types::{DOUBLE, I32, I64, PTR, VOID};

fn fixture(spooled: bool) -> LlModule {
    let mut module = LlModule::new("x86_64-pc-windows-msvc");
    if spooled {
        module.enable_function_spool().unwrap();
    }
    module.add_internal_constant("class_anchor", PTR, "@closure_body");
    module.declare_function("js_object_alloc", VOID, &[]);
    module.declare_function("consume_bits", VOID, &[I64]);
    module.declare_function("js_shadow_slot_bind", VOID, &[I32, PTR]);
    let function = module.define_function(
        "closure_body",
        DOUBLE,
        vec![(PTR, "%closure".into()), (DOUBLE, "%arg".into())],
    );
    function.enable_shadow_frame(1);
    let slot = function.alloca_entry(DOUBLE);
    let block = function.create_block("entry");
    block.store(DOUBLE, "%arg", &slot);
    block.call_void("js_shadow_slot_bind", &[(I32, "0"), (PTR, &slot)]);
    let value = block.load(DOUBLE, &slot);
    let bits = block.bitcast_double_to_i64(&value);
    block.call_void("js_object_alloc", &[]);
    block.call_void("consume_bits", &[(I64, &bits)]);
    block.ret(DOUBLE, &value);
    let mut cursor = 0;
    module
        .reclaim_completed_functions_since(&mut cursor)
        .unwrap();
    module
        .define_function("class_method", VOID, vec![(PTR, "%this".into())])
        .create_block("entry")
        .ret_void();
    module
        .reclaim_completed_functions_since(&mut cursor)
        .unwrap();
    let block = module
        .define_function("entry", VOID, vec![])
        .create_block("entry");
    block.call_void("class_method", &[(PTR, "null")]);
    block.ret_void();
    module
        .reclaim_completed_functions_since(&mut cursor)
        .unwrap();
    module
}

#[test]
fn spooled_functions_preserve_pre_repair_comparisons_and_exact_final_units() {
    for native in [false, true] {
        let _pin = if native {
            crate::codegen::helpers::NativeRootsPin::native()
        } else {
            crate::codegen::helpers::NativeRootsPin::shadow()
        };
        let mut reference = fixture(false);
        let mut spooled = fixture(true);
        assert_eq!(
            reference.to_ir(),
            spooled.to_ir(),
            "pre-repair clone comparisons"
        );
        assert_eq!(
            reference.estimated_function_ir_bytes(),
            spooled.estimated_function_ir_bytes()
        );
        assert!(
            spooled
                .functions
                .iter()
                .all(|f| f.is_spooled() && f.blocks().is_empty())
        );
        let repairs = crate::root_reload::apply_to_module(&mut reference);
        assert!(repairs > 0, "must test real root reload insertion");
        assert_eq!(repairs, crate::root_reload::apply_to_module(&mut spooled));
        assert_eq!(reference.to_ir(), spooled.to_ir());
        for n in [1, 2, 3] {
            let expected = reference.render_codegen_units(n);
            let actual: Vec<String> = spooled
                .render_spooled_text_units(n)
                .unwrap()
                .iter()
                .map(|slice| slice.read().unwrap())
                .collect();
            assert_eq!(
                expected, actual,
                "exact unit bytes with {n} units native={native}"
            );
        }
        spooled.check_function_spool().unwrap();
    }
}

#[test]
fn spooled_shell_replacement_and_late_linkage_remain_authoritative() {
    let mut reference = fixture(false);
    let mut spooled = fixture(true);
    for module in [&mut reference, &mut spooled] {
        module.functions[1].name = format!("renamed_{}", "m".repeat(9000));
        module.functions[1].force_inline = true;
        assert!(module.functions[1].estimated_ir_bytes() > 8 * 1024);
        module.functions[1].linkage = "internal".into();
        crate::root_reload::apply_to_module(module);
    }
    assert_eq!(reference.to_ir(), spooled.to_ir());
    assert_eq!(
        reference.estimated_function_ir_bytes(),
        spooled.estimated_function_ir_bytes()
    );
    for n in [1, 2, 3] {
        let actual: Vec<_> = spooled
            .render_spooled_text_units(n)
            .unwrap()
            .iter()
            .map(|s| s.read().unwrap())
            .collect();
        assert_eq!(reference.render_codegen_units(n), actual);
    }
}

#[test]
fn spooled_late_leaf_fixed_point_pruning_and_eh_finish_match() {
    let _pin = crate::codegen::helpers::NativeRootsPin::native();
    let mut modules = Vec::new();
    for spool in [false, true] {
        let mut m = LlModule::new("x86_64-pc-windows-msvc");
        if spool {
            m.enable_function_spool().unwrap();
        }
        let mut cursor = 0;
        // The caller is sealed before its direct target is defined. Raw leaf
        // annotations and typed direct calls intentionally have distinct rules.
        let b = m
            .define_function("entry", VOID, vec![])
            .create_block("entry");
        b.call_void("leaf", &[]);
        b.emit_raw("call void @audited_raw() \"gc-leaf-function\"");
        b.ret_void();
        m.reclaim_completed_functions_since(&mut cursor).unwrap();
        m.define_function("leaf", VOID, vec![])
            .create_block("entry")
            .ret_void();
        let unused = m.define_function("unused_accessor", VOID, vec![]);
        unused.linkage = "internal".into();
        unused.create_block("entry").ret_void();
        let f = m.define_function("exceptional", VOID, vec![]);
        f.personality = Some("ptr @__gxx_personality_v0".into());
        f.create_block("entry");
        let ok = f.create_block("ok");
        ok.ret_void();
        let ok = ok.label.clone();
        let b = f.create_block("pad");
        b.emit_raw("%exception = landingpad { ptr, i32 } cleanup");
        b.emit_raw("resume { ptr, i32 } %exception");
        let pad = b.label.clone();
        f.block_mut(0).unwrap().emit_raw(format!(
            "invoke void @unknown() to label %{ok} unwind label %{pad}"
        ));
        m.reclaim_completed_functions_since(&mut cursor).unwrap();
        m.prune_private_capabilities(&HashSet::from(["unused_accessor".into()]));
        crate::root_reload::apply_to_module(&mut m);
        assert!(!m.has_function("unused_accessor"));
        modules.push(m);
    }
    let leaves = |m: &LlModule| {
        crate::gc_call_effects::transitive_leaf_functions(
            &m.gc_effects(),
            &m.deduped_function_refs(),
        )
    };
    assert_eq!(leaves(&modules[0]), leaves(&modules[1]));
    assert!(leaves(&modules[1]).contains("entry"));
    assert!(!leaves(&modules[1]).contains("exceptional"));
    for n in [1, 2] {
        let actual: Vec<_> = modules[1]
            .render_spooled_text_units(n)
            .unwrap()
            .iter()
            .map(|s| s.read().unwrap())
            .collect();
        assert_eq!(modules[0].render_codegen_units(n), actual);
    }
}

#[test]
fn spooled_capture_get_rematerialization_preserves_call_effects_and_ir() {
    let _pin = crate::codegen::helpers::NativeRootsPin::native();
    let mut modules = Vec::new();
    for spool in [false, true] {
        let mut m = LlModule::new("x86_64-pc-windows-msvc");
        if spool {
            m.enable_function_spool().unwrap();
        }
        let f = m.define_function("capture_reader", DOUBLE, vec![(I64, "%closure".into())]);
        let b = f.create_block("entry");
        let slot = b.alloca(I64);
        let tagged = b.or(I64, "%closure", "281474976710654");
        b.store(I64, &tagged, &slot);
        b.call_void("js_shadow_slot_bind", &[(I32, "0"), (PTR, &slot)]);
        let bits = b.load(I64, &slot);
        let ptr = b.and(I64, &bits, "281474976710655");
        let cap = b.call(
            I64,
            "js_closure_get_capture_bits",
            &[(I64, &ptr), (I32, "3")],
        );
        let value = b.bitcast_i64_to_double(&cap);
        b.call(DOUBLE, "js_object_alloc", &[]);
        let result = b.call(
            DOUBLE,
            "js_object_assign_one",
            &[(DOUBLE, &value), (DOUBLE, "0.0")],
        );
        b.ret(DOUBLE, &result);
        let mut cursor = 0;
        m.reclaim_completed_functions_since(&mut cursor).unwrap();
        assert_eq!(crate::root_reload::apply_to_module(&mut m), 1);
        let ir = m.to_ir();
        assert_eq!(
            ir.matches("call i64 @js_closure_get_capture_bits").count(),
            2
        );
        modules.push(m);
    }
    assert_eq!(modules[0].to_ir(), modules[1].to_ir());
    let leaves = |m: &LlModule| {
        crate::gc_call_effects::transitive_leaf_functions(
            &m.gc_effects(),
            &m.deduped_function_refs(),
        )
    };
    assert_eq!(leaves(&modules[0]), leaves(&modules[1]));
}
