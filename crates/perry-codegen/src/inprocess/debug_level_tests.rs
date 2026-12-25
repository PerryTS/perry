//! `-O0`, the level of a debug build: FastISel, and stack maps the collector
//! can use at a plain call and at an `invoke`.

use super::*;

const ROOTS: &str = r#"
declare void @may_collect()
declare i32 @personality(...)
define i64 @probe(ptr addrspace(1) %a, ptr addrspace(1) %b) gc "statepoint-example" personality ptr @personality {
entry:
  call void @may_collect()
  invoke void @may_collect() to label %ok unwind label %caught
ok:
  %x = ptrtoint ptr addrspace(1) %a to i64
  %y = ptrtoint ptr addrspace(1) %b to i64
  %s = xor i64 %x, %y
  ret i64 %s
caught:
  %lp = landingpad token cleanup
  %z = ptrtoint ptr addrspace(1) %a to i64
  ret i64 %z
}
"#;

#[test]
fn a_debug_build_maps_the_roots_of_calls_and_invokes() {
    for triple in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let asm = single_piece(
            on_the_assembly_path(|| {
                compile_ll_to_object_inprocess(
                    ROOTS,
                    triple,
                    &["-S".into(), "-O0".into()],
                    "debug_level_roots",
                    true,
                )
            })
            .unwrap_or_else(|e| panic!("{triple}: {e:#}")),
        );
        let asm = String::from_utf8(asm).expect("assembly is text");
        let maps = crate::gc_map::decode_stack_map_roots(&asm, triple)
            .unwrap_or_else(|e| panic!("{triple}: {e:#}\n{asm}"));
        let (_, records) = maps
            .iter()
            .find(|(name, _)| name == "probe")
            .expect("function map");
        assert_eq!(records.len(), 2, "{triple}: the call and the invoke");
        for record in records {
            assert_eq!(record.len(), 2, "{triple}: both roots are live\n{asm}");
        }
    }
}

/// The selector is a property of the machine the production path builds.
/// AArch64's own `-O0` default is GlobalISel, so a machine without the switch
/// selects different code for the same module.
#[test]
fn a_debug_build_on_aarch64_does_not_use_global_isel() {
    let ir = r#"
define i64 @pick(i64 %a, i64 %b, ptr %p) {
entry:
  %c = icmp slt i64 %a, %b
  %s = select i1 %c, i64 %a, i64 4294967297
  %q = getelementptr i64, ptr %p, i64 %s
  %v = load i64, ptr %q
  %m = mul i64 %v, %s
  store i64 %m, ptr %p
  ret i64 %m
}
"#;
    let triple = "aarch64-unknown-linux-gnu";
    let production = single_piece(
        on_the_assembly_path(|| {
            compile_ll_to_object_inprocess(
                ir,
                triple,
                &["-S".into(), "-O0".into()],
                "debug_level_isel",
                false,
            )
        })
        .expect("emit"),
    );
    let emit = |global_isel: i32| {
        let context = Context::create();
        let module = parse_ir_text(&context, ir, "debug_level_isel").expect("parse");
        let target = TargetTriple::create(triple);
        let tm = Target::from_triple(&target)
            .expect("target")
            .create_target_machine(
                &target,
                "generic",
                "",
                OptimizationLevel::None,
                RelocMode::PIC,
                CodeModel::Default,
            )
            .expect("machine");
        unsafe {
            llvm_sys::target_machine::LLVMSetTargetMachineGlobalISel(tm.as_mut_ptr(), global_isel);
        }
        module.set_triple(&target);
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        let asm = tm
            .write_to_memory_buffer(&module, FileType::Assembly)
            .expect("assembly");
        String::from_utf8_lossy(asm.as_slice()).into_owned()
    };
    // The body only: headers and section names are not the selector's.
    let body = |asm: &str| -> Vec<String> {
        asm.lines()
            .map(|line| line.split("//").next().unwrap_or_default().trim())
            .skip_while(|line| *line != "pick:")
            .take_while(|line| !line.starts_with(".Lfunc_end"))
            .filter(|line| !line.is_empty() && !line.starts_with('.'))
            .map(str::to_string)
            .collect()
    };
    let production = body(&String::from_utf8(production).expect("assembly is text"));
    assert!(!production.is_empty());
    assert_ne!(
        body(&emit(0)),
        body(&emit(1)),
        "control: the selectors differ on this module"
    );
    assert_eq!(production, body(&emit(0)));
}
