//! DVLEN1: a declared DataView's `byteLength` / `byteOffset` / `buffer` read
//! is answered from its cell (`data_view_named.rs`) behind the cell test, the
//! bag test and `%DataView.prototype%`'s shadow bit; every other receiver keeps
//! the complete property read alone.

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Param, Stmt};

const VIEW: u32 = 1;
const COND: u32 = 2;

fn param(id: u32, name: &str, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

/// `function access(view: <ty>, c: any) { return view.<property> }`, or with
/// `looped` `{ while (c) view.<property>; return }`. The body of `access`.
fn compile(property: &str, view_ty: Type, looped: bool) -> String {
    let mut hir = HirModule::new("data_view_named");
    let read = Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(VIEW)),
        property: property.to_string(),
        byte_offset: 41,
    };
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "access".to_string(),
        type_params: Vec::new(),
        params: vec![param(VIEW, "view", view_ty), param(COND, "c", Type::Any)],
        return_type: Type::Any,
        body: if looped {
            vec![
                Stmt::While {
                    condition: Expr::LocalGet(COND),
                    body: vec![Stmt::Expr(read)],
                },
                Stmt::Return(None, 0),
            ]
        } else {
            vec![Stmt::Return(Some(read), 0)]
        },
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    let ir = String::from_utf8(bytes).expect("LLVM IR is UTF-8");
    let start = ir
        .lines()
        .position(|l| l.starts_with("define") && l.contains("access"))
        .expect("access is defined");
    ir.lines()
        .skip(start)
        .take_while(|l| *l != "}")
        .collect::<Vec<_>>()
        .join("\n")
}

fn data_view() -> Type {
    Type::Named("DataView".to_string())
}

fn brand_test() -> String {
    ((crate::runtime_abi::GC_TYPE_BUFFER_DATA_VIEW | crate::runtime_abi::BYTES_TYPE_VIEW) as u64)
        .to_string()
}

fn has_shadow_test(ir: &str) -> bool {
    let end = (crate::runtime_abi::LAYOUT_ORDINARY_END as i32).to_string();
    ir.lines()
        .any(|l| l.contains("icmp ult i32") && l.trim_end().ends_with(&format!(", {end}")))
}

fn block_text(ir: &str, label: &str) -> String {
    ir.lines()
        .skip_while(|l| !l.starts_with(label))
        .skip(1)
        .take_while(|l| !l.trim().is_empty() && !l.ends_with(':'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_declared_data_view_byte_length_is_its_length_word_behind_the_cell_bag_and_prototype_tests() {
    let ir = compile("byteLength", data_view(), false);
    assert!(
        ir.contains(&format!(", {}", brand_test())),
        "DataView brand test:\n{ir}"
    );
    assert!(
        has_shadow_test(&ir),
        "%DataView.prototype% shadow bit:\n{ir}"
    );
    let hit = block_text(&ir, "dvnamed.hit");
    assert!(
        hit.contains("uitofp i32"),
        "the length word as a Number:\n{hit}"
    );
    assert!(!hit.contains("call "), "no call on the hit:\n{hit}");
    assert!(
        ir.contains("@js_object_get_field_value"),
        "every miss takes the complete read:\n{ir}"
    );
}

#[test]
fn a_declared_data_view_byte_offset_reads_the_aux_word_of_a_view() {
    let ir = compile("byteOffset", data_view(), false);
    let hit = block_text(&ir, "dvnamed.hit");
    let aux = crate::runtime_abi::BYTES_AUX.to_string();
    assert!(hit.contains(&format!(", {aux}")), "the aux word:\n{hit}");
    assert!(hit.contains("select i1"), "an owner's offset is 0:\n{hit}");
    assert!(!hit.contains("call "), "{hit}");
}

#[test]
fn a_declared_data_view_buffer_is_its_owner_only_when_the_owner_is_an_array_buffer() {
    let ir = compile("buffer", data_view(), false);
    let ab = crate::runtime_abi::GC_TYPE_BUFFER_ARRAY_BUFFER.to_string();
    assert!(
        ir.lines()
            .any(|l| l.contains("icmp eq i64") && l.trim_end().ends_with(&format!(", {ab}"))),
        "the owner type test:\n{ir}"
    );
    assert!(!block_text(&ir, "dvnamed.hit").contains("call "), "{ir}");
}

#[test]
fn an_unknown_receiver_keeps_the_complete_read() {
    for property in ["byteLength", "byteOffset", "buffer"] {
        let ir = compile(property, Type::Any, false);
        assert!(!ir.contains("dvnamed"), "no arm without a selection:\n{ir}");
    }
}

#[test]
fn a_data_view_parameter_read_in_a_loop_takes_the_entry_proof() {
    let ir = compile("byteLength", data_view(), true);
    assert!(
        ir.contains("bytes.hoist.roots"),
        "the entry proof is installed:\n{ir}"
    );
    let access = block_text(&ir, "dv.hoisted");
    assert!(
        !access.contains(&format!(", {}", brand_test())),
        "no per-read cell test:\n{access}"
    );
    assert!(
        !has_shadow_test(&access),
        "no per-read prototype test:\n{access}"
    );
    assert!(
        has_shadow_test(&block_text(&ir, "bytes.access.revalidate")),
        "the refresh tests the prototype:\n{ir}"
    );
}
