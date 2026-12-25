//! A store of a binary-image String literal (or a store-free selection of
//! literals, or a call of a function returning only such selections) takes
//! no value test and no generational barrier; any other value keeps them
//! (`with_static_child`). The slot's dropped word is still logged while a
//! cycle marks (SATBSTATIC1): the SATB arm only, unless the slot's kind fact
//! proves it never holds a heap pointer.
//!
//! The stores are `this.f = v` in a class's methods, whose shape-proven body
//! lowers them inline with their barrier, so the counts below are about this
//! exemption alone.

use std::sync::Arc;

use crate::codegen::{ElisionFacts, FactsClass, FactsField, FactsRecv, FactsRep, ProgramFactsView};

const SOURCE: &str = r#"
function pick(c: string): string { return c === "white" ? "black" : "white"; }
class Box {
  f: any = null;
  lit(): void { this.f = "white"; }
  sel(c: boolean): void { this.f = c ? "a" : "b"; }
  viaCall(c: string): void { this.f = pick(c); }
  obj(o: object): void { this.f = o; }
  storing(o: any): void { let t: any = 0; this.f = (t = o) ? "a" : t; }
}
const b = new Box();
b.lit(); b.sel(true); b.viaCall("white"); b.obj({}); b.storing(1);
console.log(b.f);
"#;

fn compile() -> String {
    compile_source(SOURCE)
}

fn compile_source(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "sbar.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "sbar", "sbar.ts").unwrap();
    String::from_utf8(
        crate::compile_module(
            &m,
            crate::CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

/// The pointer-arm barrier calls (`js_write_barrier_slot`, the value-tested
/// full barrier) in every body compiled for method `name`.
fn barriers(ir: &str, name: &str) -> usize {
    calls(ir, name, "call void @js_write_barrier_slot(")
}

/// The SATB-only arm's calls (`emit_satb_numeric_overwrite_barrier`).
fn satb_arms(ir: &str, name: &str) -> usize {
    calls(
        ir,
        name,
        "call void @js_write_barrier_slot_validated_parent(",
    )
}

/// The calls `needle` in every body compiled for method `name` (the generic
/// body stores through the runtime; the shape-proven clone stores inline).
fn calls(ir: &str, name: &str, needle: &str) -> usize {
    let symbol = format!("@perry_method_sbar__Box__{name}");
    let mut count = 0;
    let mut bodies = 0;
    let mut rest = ir;
    while let Some(at) = rest.find("\ndefine ") {
        let body = &rest[at + 1..];
        let end = body.find("\n}\n").map_or(body.len(), |e| e + 3);
        let head = body.lines().next().unwrap_or("");
        if head.contains(&format!("{symbol}(")) || head.contains(&format!("{symbol}$")) {
            bodies += 1;
            count += body[..end].matches(needle).count();
        }
        rest = &body[end..];
    }
    assert!(bodies > 0, "no body for {name}");
    count
}

#[test]
fn a_string_literal_store_takes_only_the_satb_arm() {
    let ir = compile();
    assert_eq!(barriers(&ir, "lit"), 0);
    assert!(satb_arms(&ir, "lit") > 0, "the dropped word is logged");
}

#[test]
fn a_selection_of_literals_or_a_literal_returning_call_takes_only_the_satb_arm() {
    let ir = compile();
    for name in ["sel", "viaCall"] {
        assert_eq!(barriers(&ir, name), 0, "{name}: no pointer arm");
        assert!(
            satb_arms(&ir, name) > 0,
            "{name}: the dropped word is logged"
        );
    }
}

#[test]
fn any_other_value_keeps_its_barrier() {
    let ir = compile();
    assert!(
        barriers(&ir, "obj") > 0,
        "an object store keeps its barrier"
    );
    // A store inside the selection is lowered here: no exemption.
    assert!(
        barriers(&ir, "storing") > 0,
        "a storing selection keeps its barrier"
    );
}

/// Controls for the call shape: a callee the program can rebind is no direct
/// call of one body, so whatever it returns (here a heap String built at run
/// time) keeps the barrier. `pick` returns only literals until it is rebound.
const REBOUND: &[(&str, &str)] = &[
    (
        "a function declaration reassigned at module level",
        r#"
function pick(c: boolean): string { return c ? "a" : "b"; }
const k = Date.now() > 0 ? "y" : "z";
// @ts-ignore
pick = function (c: boolean) { return k + String(c); };
class Box { f: any = null; viaCall(c: boolean): void { this.f = pick(c); } }
const b = new Box(); b.viaCall(true);
console.log(b.f);
"#,
    ),
    (
        "a `let` function reassigned in another function",
        r#"
let pick = function (c: boolean): string { return c ? "a" : "b"; };
const k = Date.now() > 0 ? "y" : "z";
function rebind(): void { pick = function (c: boolean) { return k + String(c); }; }
class Box { f: any = null; viaCall(c: boolean): void { this.f = pick(c); } }
rebind();
const b = new Box(); b.viaCall(true);
console.log(b.f);
"#,
    ),
    (
        "an exported `let` function",
        r#"
export let pick = function (c: boolean): string { return c ? "a" : "b"; };
class Box { f: any = null; viaCall(c: boolean): void { this.f = pick(c); } }
const b = new Box(); b.viaCall(true);
console.log(b.f);
"#,
    ),
];

#[test]
fn a_call_of_a_rebindable_function_keeps_its_barrier() {
    for (what, source) in REBOUND {
        let ir = compile_source(source);
        assert!(
            barriers(&ir, "viaCall") > 0,
            "{what}: the store keeps its barrier"
        );
    }
}

// SATBSTATIC1: the dropped word of a non-pointer store, by the slot's kind
// fact (wpfacts F2). `a` is unclaimed (⊤), `o` object|null|undefined, `n`
// number only, `k` kind 0 (no claim: may hold a pointer).
const KIND_SRC: &str = "export class S {\n\
  a: any = null;\n\
  o: any = null;\n\
  n: any = 0;\n\
  k: any = null;\n\
  clearA(): void { this.a = null; }\n\
  litA(): void { this.a = \"white\"; }\n\
  numA(x: number): void { this.a = (x | 0) + 1; }\n\
  cmpA(x: number): void { this.a = x > 1; }\n\
  objA(v: any): void { this.a = v; }\n\
  clearO(): void { this.o = null; }\n\
  objO(v: any): void { this.o = v; }\n\
  litN(): void { this.n = 5; }\n\
  clearN(): void { this.n = null; }\n\
  clearK(): void { this.k = null; }\n\
}\n";

fn kind_field(key: &str, slot: u32, kind_mask: u16) -> FactsField {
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

/// IR of `KIND_SRC` with `this` an `S` in every method and the kinds above.
fn kind_ir() -> String {
    let m = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(KIND_SRC, "ss.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "ss", "ss.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let class = m.classes.iter().find(|c| c.name == "S").expect("S");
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
                kind_field("a", 0, 0xffff),
                kind_field("o", 1, 0x98),
                kind_field("n", 2, 0x01 | 0x08),
                kind_field("k", 3, 0),
            ],
        },
    );
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        program_layouts: Arc::new(crate::layout_families::compute(
            [("ss.ts", &m)],
            true,
            &Default::default(),
        )),
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(crate::compile_module(&m, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

/// The body of method `name` of `S` (not its clones).
fn kind_method(ir: &str, name: &str) -> String {
    let tag = format!("__S__{name}");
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

/// The store emits the SATB-only arm: the marking byte, the parent gate and
/// the validated-parent entry, with no value test and no pointer arm.
fn assert_satb_only(f: &str, what: &str) {
    assert!(
        f.contains("class_field_set.satb_numeric"),
        "{what}: SATB arm\n{f}"
    );
    assert!(
        f.contains("@PERRY_GC_SATB_MARKING"),
        "{what}: marking check\n{f}"
    );
    assert!(
        f.contains("call void @js_write_barrier_slot_validated_parent("),
        "{what}: the dropped word is logged\n{f}"
    );
    assert!(
        !f.contains("call void @js_write_barrier_slot("),
        "{what}: no pointer arm\n{f}"
    );
    assert!(!f.contains(", 4096"), "{what}: no value test\n{f}");
}

/// The store emits no barrier and no SATB arm at all.
fn assert_unbarriered(f: &str, what: &str) {
    assert!(
        !f.contains("call void @js_write_barrier"),
        "{what}: no barrier call\n{f}"
    );
    assert!(
        !f.contains("satb_numeric") && !f.contains("PERRY_GC_SATB_MARKING"),
        "{what}: no SATB arm\n{f}"
    );
}

#[test]
fn null_literal_or_arithmetic_into_an_unclaimed_slot_logs_the_dropped_word() {
    crate::expr::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let ir = kind_ir();
    for name in ["clearA", "litA", "numA", "cmpA"] {
        assert_satb_only(&kind_method(&ir, name), name);
    }
}

/// Twin: the same non-pointer stores into a number|null slot owe nothing.
#[test]
fn a_non_pointer_store_into_a_number_or_null_slot_takes_no_barrier() {
    crate::expr::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let ir = kind_ir();
    for name in ["litN", "clearN"] {
        assert_unbarriered(&kind_method(&ir, name), name);
    }
}

#[test]
fn null_into_an_object_or_nullish_slot_logs_the_dropped_word() {
    crate::expr::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let ir = kind_ir();
    assert_satb_only(&kind_method(&ir, "clearO"), "clearO");
}

/// Twin: an object value into the same slot keeps the primitive-tag test
/// and the pointer arm.
#[test]
fn an_object_into_an_object_or_nullish_slot_keeps_the_pointer_arm() {
    crate::expr::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let ir = kind_ir();
    let f = kind_method(&ir, "objO");
    assert!(f.contains(", 32764"), "primitive tag test\n{f}");
    assert!(
        f.contains("call void @js_write_barrier_slot("),
        "pointer arm\n{f}"
    );
}

#[test]
fn null_into_a_kind_zero_slot_logs_the_dropped_word() {
    crate::expr::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let ir = kind_ir();
    assert_satb_only(&kind_method(&ir, "clearK"), "clearK");
}

/// Twin: an unknown value into the unclaimed slot keeps the full value test
/// and the pointer arm.
#[test]
fn an_unknown_value_into_an_unclaimed_slot_keeps_the_full_barrier() {
    crate::expr::class_field_barrier_tests::assert_default_barrier_env_not_disabled();
    let ir = kind_ir();
    let f = kind_method(&ir, "objA");
    assert!(f.contains(", 4096"), "full value test\n{f}");
    assert!(
        f.contains("call void @js_write_barrier_slot("),
        "pointer arm\n{f}"
    );
    assert!(
        f.contains("class_field_set.satb_numeric"),
        "numeric arm\n{f}"
    );
}
