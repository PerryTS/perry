use super::super::{emit, emit_for};
use crate::linker::{compile_native_mode_object, cpu_has_crc32c};
use perry_hir::native_mode::ir::{Callee, Function, Machine, NativeModule, Scalar, Stmt, Value};

const X64: &str = "x86_64-unknown-linux-gnu";
const ARM64: &str = "aarch64-unknown-linux-gnu";
const APPLE: &str = "arm64-apple-macosx15.0.0";

/// `f(crc, bytes, from, to)`, with 16 KB from the start if `is_page`.
fn module(is_page: bool) -> NativeModule {
    let wide = |local: u32, fixed: i128| match is_page {
        true => Value::Int(Machine::I64, fixed),
        false => Value::Cast(
            perry_hir::native_mode::ir::Cast::ZExt,
            Machine::I64,
            Box::new(Value::Local(local, Machine::I32)),
        ),
    };
    let args = vec![
        Value::Local(0, Machine::I32),
        Value::Data(Box::new(Value::Local(1, Machine::Array))),
        wide(2, 0),
        wide(3, 16384),
    ];
    let crc = Value::Call(Callee::Crc32c, Some(Machine::I32), args);
    let f = Function {
        symbol: "f".to_string(),
        is_exported: true,
        is_c_function: false,
        params: vec![
            Scalar::U32,
            Scalar::Numbers(&Scalar::U8),
            Scalar::U32,
            Scalar::U32,
        ],
        result: Some(Scalar::U32),
        locals: vec![Machine::I32, Machine::Array, Machine::I32, Machine::I32],
        body: vec![Stmt::Return(Some(crc))],
    };
    NativeModule {
        functions: vec![f],
        has_crc32c: true,
        ..Default::default()
    }
}

/// How many CRC-32C instructions of 8 bytes the object holds.
fn instructions(object: &[u8], triple: &str) -> usize {
    if triple == X64 {
        // crc32q: F2, a REX prefix with W, 0F 38 F1.
        let is_crc =
            |w: &&[u8]| w[0] == 0xf2 && w[1] & 0xf8 == 0x48 && w[2..] == [0x0f, 0x38, 0xf1];
        return object.windows(5).filter(is_crc).count();
    }
    let words = object.chunks_exact(4);
    let is_crc32cx = |word: &&[u8]| {
        let word = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        word & 0xffe0_fc00 == 0x9ac0_5c00
    };
    words.filter(is_crc32cx).count()
}

#[test]
fn a_checksum_is_the_instruction_of_the_processor() {
    for triple in [X64, APPLE] {
        for is_page in [false, true] {
            let ir = emit_for(&module(is_page), triple, None, true);
            let object = compile_native_mode_object(ir, Some(triple), None).expect("an object");
            assert!(instructions(&object, triple) > 0, "{triple} {is_page}");
        }
    }
}

#[test]
fn without_the_instruction_a_checksum_is_a_table() {
    for triple in [X64, ARM64, APPLE] {
        let ir = emit(&module(false), triple);
        assert!(ir.contains("@perry.crc32c_table = "), "{ir}");
        let object = compile_native_mode_object(ir, Some(triple), None).expect("an object");
        assert_eq!(instructions(&object, triple), 0, "{triple}");
    }
    let without = emit(&NativeModule::default(), X64);
    assert!(!without.contains("crc32c"), "{without}");
}

#[test]
fn the_processor_says_whether_it_has_the_instruction() {
    for (triple, cpu, has) in [
        (X64, "x86-64", false),
        (X64, "core2", false),
        (X64, "x86-64-v2", true),
        (X64, "x86-64-v3", true),
        (X64, "znver2", true),
        (ARM64, "", false),
        (ARM64, "cortex-a72", true),
        (ARM64, "neoverse-n1", true),
        (APPLE, "apple-m1", true),
        // LLVM does not know the instruction there, or knows another one.
        ("wasm32-unknown-wasip2", "", false),
        ("arm64_32-apple-watchos10.0", "", false),
        ("armv7-unknown-linux-gnueabihf", "", false),
    ] {
        // LLVM-C.dll cannot be asked, so a Windows host knows only the x86-64 levels.
        let has = has && (!cfg!(windows) || cpu.starts_with("x86-64-v"));
        assert_eq!(
            cpu_has_crc32c(triple, cpu).expect(cpu),
            has,
            "{triple} {cpu}"
        );
    }
}
