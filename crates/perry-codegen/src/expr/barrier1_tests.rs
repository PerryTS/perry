//! BARRIER1: a proven class-field store's write barrier from the field's
//! kind fact (wpfacts F2, `FieldProof::slot_pointer_free` /
//! `FieldProof::stored_value`). Each test names the emitted store it pins:
//! a slot no write gives a pointer has no barrier and no value test; an
//! object-only slot keeps the parent gate and the barrier call without the
//! value test; object|null|undefined tests the primitive tag only and keeps
//! the SATB arm; a mixed or unclaimed (⊤) slot keeps the full value test.

use std::sync::Arc;

use perry_hir::Module;

use crate::codegen::{ElisionFacts, FactsClass, FactsField, FactsRecv, FactsRep, ProgramFactsView};
use crate::{compile_module, CompileOptions};

const SRC: &str = "export class B {\n\
  n: any = 0;\n\
  o: any = null;\n\
  p: any = null;\n\
  m: any = 0;\n\
  t: any = 0;\n\
  setN(v: any): void { this.n = v; }\n\
  setO(v: any): void { this.o = v; }\n\
  setP(v: any): void { this.p = v; }\n\
  setM(v: any): void { this.m = v; }\n\
  setT(v: any): void { this.t = v; }\n\
}\n";

fn lower(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "b1.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "b1", "b1.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

fn field(key: &str, slot: u32, kind_mask: u16) -> FactsField {
    FactsField {
        key: key.into(),
        slot,
        readonly: false,
        kind_mask,
        ta_stable: false,
        ta_kind: None,
        declared: false,
        reserved: false,
        adds_past_hole: false,
        cedes_slot: false,
        fns: Vec::new(),
        classes: Vec::new(),
        nullable: false,
        rep: FactsRep::Boxed,
        rest: false,
    }
}

/// IR of `SRC` with `this` a `B` in every method and the fields' kinds:
/// n Number, o object, p object|null|undefined, m object|string, t ⊤.
fn ir() -> String {
    let m = lower(SRC);
    let class = m.classes.iter().find(|c| c.name == "B").expect("B");
    let mut elision = ElisionFacts::default();
    for f in &class.methods {
        elision.this_of.insert(
            f.id,
            FactsRecv {
                class_ids: vec![class.id],
                nullable: false,
                checked: false,
            },
        );
    }
    elision.classes.insert(
        class.id,
        FactsClass {
            absent: Vec::new(),
            display: class.name.clone(),
            fixed_layout: true,
            fields: vec![
                field("n", 0, 0x01),
                field("o", 1, 0x80),
                field("p", 2, 0x98),
                field("m", 3, 0x82),
                field("t", 4, 0xffff),
            ],
        },
    );
    let opts = CompileOptions {
        emit_ir_only: true,
        program_layouts: Arc::new(crate::layout_families::compute(
            [("b1.ts", &m)],
            true,
            &Default::default(),
        )),
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

fn method(ir: &str, name: &str) -> String {
    let tag = format!("__B__{name}");
    let mut out = Vec::new();
    let mut inside = false;
    for line in ir.lines() {
        if line.starts_with("define ") {
            inside = line.contains(&tag) && !line.contains(&format!("{tag}$"));
        }
        if inside {
            out.push(line);
            if line == "}" {
                inside = false;
            }
        }
    }
    let f = out.join("\n");
    assert!(!f.is_empty(), "method {name} in\n{ir}");
    f
}

/// The full "may carry a heap pointer" test: its bare-address floor.
const FULL_TEST: &str = ", 4096";
const PRIM_TEST: &str = ", 32764";
const STORE: &str = "class_field_set";

fn barriered(f: &str) -> bool {
    f.contains("call void @js_write_barrier_slot")
}

#[test]
fn a_number_only_slot_stores_with_no_barrier_and_no_value_test() {
    super::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let f = method(&ir(), "setN");
    assert!(f.contains("wpfacts") || f.contains("store double"), "{f}");
    assert!(!barriered(&f), "no barrier call\n{f}");
    assert!(
        !f.contains(FULL_TEST) && !f.contains(PRIM_TEST),
        "no value test\n{f}"
    );
    assert!(
        !f.contains("satb_numeric") && !f.contains("PERRY_GC_SATB_MARKING"),
        "no SATB\n{f}"
    );
}

#[test]
fn an_object_only_slot_keeps_the_gate_and_the_barrier_without_the_value_test() {
    super::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let f = method(&ir(), "setO");
    assert!(
        f.contains(&format!("{STORE}.barrier")),
        "barrier block\n{f}"
    );
    assert!(barriered(&f), "barrier call\n{f}");
    assert!(
        f.contains("and i8") && f.contains(", 34"),
        "parent gate\n{f}"
    );
    assert!(
        !f.contains(FULL_TEST) && !f.contains(PRIM_TEST),
        "no value test\n{f}"
    );
    assert!(!f.contains("satb_numeric"), "no numeric arm\n{f}");
}

#[test]
fn an_object_or_nullish_slot_tests_the_primitive_tag_and_keeps_the_satb_arm() {
    super::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let f = method(&ir(), "setP");
    assert!(f.contains(PRIM_TEST), "primitive tag test\n{f}");
    assert!(!f.contains(FULL_TEST), "not the full test\n{f}");
    assert!(
        f.contains(&format!("{STORE}.satb_numeric")),
        "SATB arm\n{f}"
    );
    assert!(
        f.contains("PERRY_GC_SATB_MARKING"),
        "SATB arm reads the marking byte\n{f}"
    );
    assert!(barriered(&f), "barrier call\n{f}");
}

#[test]
fn a_mixed_or_unclaimed_slot_keeps_the_full_value_test() {
    super::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let ir = ir();
    for name in ["setM", "setT"] {
        let f = method(&ir, name);
        assert!(f.contains(FULL_TEST), "{name}: full value test\n{f}");
        assert!(
            f.contains(&format!("{STORE}.satb_numeric")),
            "{name}: SATB arm\n{f}"
        );
        assert!(barriered(&f), "{name}: barrier call\n{f}");
    }
}
