use super::super::emit;
use perry_hir::native_mode::ir::{
    Callee, External, Function, Machine, NativeModule, Scalar, Stmt, Value,
};

const SYSTEMS: [&str; 3] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "arm64-apple-macosx15.0.0",
];

fn external(name: &str, params: &[Scalar], result: Option<Scalar>) -> External {
    External {
        name: name.to_string(),
        params: params.to_vec(),
        result,
    }
}

/// `f(fd, bytes, mode, ratio)` that calls each of `externals` once with what
/// its parameters name: `i32` is `fd`, an array is `bytes`, `u16` is `mode`
/// and `f32` is `ratio`.
fn module(externals: Vec<External>) -> NativeModule {
    let bytes = Scalar::Numbers(&Scalar::U8);
    let argument = |param: &Scalar| match param.machine() {
        Machine::I32 => Value::Local(0, Machine::I32),
        Machine::Array => Value::Data(Box::new(Value::Local(1, Machine::Array))),
        Machine::I16 => Value::Local(2, Machine::I16),
        Machine::F32 => Value::Local(3, Machine::F32),
        machine => Value::Int(machine, 7),
    };
    let calls = externals.iter().enumerate().map(|(index, external)| {
        let args = external.params.iter().map(argument).collect();
        let result = external.result.map(Scalar::machine);
        Stmt::Do(Value::Call(Callee::External(index as u32), result, args))
    });
    let f = Function {
        symbol: "f".to_string(),
        is_exported: true,
        is_c_function: false,
        params: vec![Scalar::I32, bytes, Scalar::U16, Scalar::F32],
        result: None,
        locals: vec![Machine::I32, Machine::Array, Machine::I16, Machine::F32],
        body: calls.collect(),
    };
    NativeModule {
        functions: vec![f],
        externals,
        ..Default::default()
    }
}

fn bytes() -> Scalar {
    Scalar::Numbers(&Scalar::U8)
}

#[test]
fn a_c_function_is_declared_once_and_called_directly() {
    let pwrite = external(
        "pwrite",
        &[Scalar::I32, bytes(), Scalar::U64, Scalar::I64],
        Some(Scalar::I64),
    );
    for triple in SYSTEMS {
        // Two files that declare it give one declaration.
        let ir = emit(&module(vec![pwrite.clone(), pwrite.clone()]), triple);
        let declaration = "\ndeclare i64 @pwrite(i32, ptr, i64, i64) #1\n";
        assert_eq!(ir.matches(declaration).count(), 1, "{ir}");
        assert_eq!(ir.matches("declare i64 @pwrite").count(), 1, "{ir}");
        // What clang writes for the call, with the address of the first byte.
        let call = " = call i64 @pwrite(i32 %v";
        assert_eq!(ir.matches(call).count(), 2, "{ir}");
        assert!(ir.contains(", ptr %v"), "{ir}");
        assert!(ir.contains(", i64 7, i64 7)\n"), "{ir}");
        // Nothing is promised about the function but that it does not unwind.
        assert!(ir.contains("\nattributes #1 = { nounwind }"), "{ir}");
    }
    // Without a declared function the IR has none of this.
    let plain = emit(&module(vec![]), SYSTEMS[0]);
    assert!(!plain.contains("pwrite"), "{plain}");
}

#[test]
fn a_function_without_a_result_or_with_small_numbers_is_called_as_c_does() {
    let small = external(
        "small",
        &[Scalar::U16, Scalar::Bool, Scalar::F32],
        Some(Scalar::U16),
    );
    let nothing = external("nothing", &[], None);
    let all = vec![small, nothing];
    for triple in [SYSTEMS[0], SYSTEMS[2]] {
        let ir = emit(&module(all.clone()), triple);
        assert!(
            ir.contains("\ndeclare zeroext i16 @small(i16 zeroext, i1 zeroext, float) #1\n"),
            "{ir}"
        );
        assert!(
            ir.contains(" = call zeroext i16 @small(i16 zeroext %v"),
            "{ir}"
        );
        assert!(ir.contains("\ndeclare void @nothing() #1\n"), "{ir}");
        assert!(ir.contains("  call void @nothing()\n"), "{ir}");
    }
    let ir = emit(&module(all), SYSTEMS[1]);
    assert!(
        ir.contains("\ndeclare i16 @small(i16, i1, float) #1\n"),
        "{ir}"
    );
    assert!(ir.contains(" = call i16 @small(i16 %v"), "{ir}");
}

#[test]
fn a_variadic_function_of_the_c_library_gets_its_other_arguments_as_c_passes_them() {
    let open = external(
        "open",
        &[bytes(), Scalar::I32, Scalar::U16],
        Some(Scalar::I32),
    );
    let printf = external(
        "printf",
        &[bytes(), Scalar::F32, Scalar::I64],
        Some(Scalar::I32),
    );
    // With no more than the declared arguments it is still called as variadic.
    let fcntl = external("fcntl", &[Scalar::I32, Scalar::I32], Some(Scalar::I32));
    for triple in SYSTEMS {
        let ir = emit(
            &module(vec![open.clone(), printf.clone(), fcntl.clone()]),
            triple,
        );
        // What clang writes for `open(path, flags, mode)`; the mode is an
        // `int` as every small integer after the declared arguments.
        assert!(
            ir.contains("\ndeclare i32 @open(ptr, i32, ...) #1\n"),
            "{ir}"
        );
        assert!(ir.contains(" = zext i16 %v"), "{ir}");
        assert!(
            ir.contains(" = call i32 (ptr, i32, ...) @open(ptr %v"),
            "{ir}"
        );
        let call = ir.lines().find(|line| line.contains("@open(ptr %v"));
        let call = call.expect("the call of `open`");
        assert_eq!(call.matches(", i32 %v").count(), 2, "{call}");
        assert!(ir.contains("\ndeclare i32 @printf(ptr, ...) #1\n"), "{ir}");
        assert!(ir.contains(" = fpext float "), "{ir}");
        assert!(ir.contains(" = call i32 (ptr, ...) @printf(ptr %v"), "{ir}");
        assert!(ir.contains(", double %v"), "{ir}");
        assert!(ir.contains(", i64 7)\n"), "{ir}");
        assert!(
            ir.contains("\ndeclare i32 @fcntl(i32, i32, ...) #1\n"),
            "{ir}"
        );
        assert!(
            ir.contains(" = call i32 (i32, i32, ...) @fcntl(i32 %v"),
            "{ir}"
        );
    }
}

#[test]
fn a_name_the_ir_already_declares_is_not_declared_again() {
    // `malloc` is what `alloc` calls, with its own declaration.
    let malloc = external("malloc", &[Scalar::U64], Some(Scalar::U64));
    let ir = emit(&module(vec![malloc]), SYSTEMS[0]);
    assert_eq!(
        ir.lines()
            .filter(|line| line.starts_with("declare ") && line.contains(" @malloc("))
            .count(),
        1,
        "{ir}"
    );
    assert!(ir.contains(" = call i64 @malloc(i64 7)"), "{ir}");
}

#[test]
fn a_name_that_is_no_plain_word_is_quoted() {
    let odd = external("odd-name", &[], None);
    let ir = emit(&module(vec![odd]), SYSTEMS[0]);
    assert!(ir.contains("\ndeclare void @\"odd-name\"() #1\n"), "{ir}");
    assert!(ir.contains("  call void @\"odd-name\"()\n"), "{ir}");
}
