use super::*;
use crate::types::{DOUBLE, I32, I64, PTR};

fn collecting_body() -> LlFunction {
    let mut f = LlFunction::new("storage_probe", DOUBLE, vec![(DOUBLE, "%arg".into())]);
    f.enable_shadow_frame(1);
    let slot = f.alloca_entry(DOUBLE);
    let b = f.create_block("entry");
    b.store(DOUBLE, "%arg", &slot);
    b.call_void("js_shadow_slot_bind", &[(I32, "0"), (PTR, &slot)]);
    let value = b.load(DOUBLE, &slot);
    let bits = b.bitcast_double_to_i64(&value);
    b.call_void("js_object_alloc", &[]);
    b.call_void("consume_bits", &[(I64, &bits)]);
    b.ret(DOUBLE, &value);
    b.insts_mut().reserve(1024);
    f
}

#[test]
fn reclamation_preserves_root_reload_and_final_gc_ir() {
    for native in [false, true] {
        let _pin = if native {
            crate::codegen::helpers::NativeRootsPin::native()
        } else {
            crate::codegen::helpers::NativeRootsPin::shadow()
        };
        let mut reference = collecting_body();
        let mut reclaimed = collecting_body();
        let before = reference.render_unfinished();
        reclaimed.reclaim_emission_storage();
        assert_eq!(reclaimed.render_unfinished(), before);
        assert_eq!(reclaimed.to_ir(), reference.to_ir());
        let expected = crate::root_reload::apply_to_function(&mut reference);
        assert!(
            expected > 0,
            "the collecting window must exercise root repair"
        );
        assert_eq!(
            crate::root_reload::apply_to_function(&mut reclaimed),
            expected
        );
        assert_eq!(reclaimed.render_unfinished(), reference.render_unfinished());
        let final_ir = reference.to_ir();
        assert_eq!(reclaimed.to_ir(), final_ir);
        if native {
            assert!(final_ir.contains("gc \"statepoint-example\""));
            assert!(!final_ir.contains("call void @js_shadow_slot_bind"));
        }
        reclaimed.reclaim_emission_storage();
        assert_eq!(reclaimed.to_ir(), final_ir);
    }
}
