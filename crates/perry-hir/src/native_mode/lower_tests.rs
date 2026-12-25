use super::ir::{BinaryOp, Machine, NativeModule, Stmt, Value};
use super::{call_native_object, lower_program, native_module, FileError, SourceFile};

const HEADER: &str = "\"use native\"\nimport { free, type u8, type i32, type u32, type u64, type i64 } from \"@perryts/native\"\n";

pub(super) fn hir(body: &str) -> crate::Module {
    let source = format!("{HEADER}{body}");
    let module = perry_parser::parse_typescript(&source, "a.ts").expect("the source parses");
    crate::lower_module(&module, "a", "a.ts").expect("the file is native")
}

/// Lowers native files that import each other by name.
pub(super) fn lower_files(files: &[(&str, &str)]) -> Result<NativeModule, FileError> {
    let modules: Vec<crate::Module> = files
        .iter()
        .map(|(_, body)| native_module(&hir(body)))
        .collect();
    let file_of = |import: &crate::Import| {
        let name = import.source.strip_prefix("./")?;
        files.iter().position(|(file, _)| *file == name)
    };
    let sources: Vec<SourceFile> = modules
        .iter()
        .zip(files)
        .map(|(module, (file, _))| SourceFile {
            module,
            symbol: Box::new(move |name| format!("{file}:{name}")),
            imports: module.imports.iter().map(file_of).collect(),
        })
        .collect();
    lower_program(&sources)
}

pub(super) fn lower(body: &str) -> NativeModule {
    lower_files(&[("a.ts", body)]).unwrap_or_else(|(_, error)| panic!("{body}\n{error}"))
}

pub(super) fn refuses(body: &str, needle: &str) {
    let (_, error) = lower_files(&[("a.ts", body)]).expect_err(body);
    let error = error.to_string();
    assert!(error.contains(needle), "{body}\nmessage: {error}");
}

pub(super) fn text(body: &str) -> String {
    format!("{:?}", lower(body).functions)
}

#[test]
fn integer_loops_and_remainders_need_no_double() {
    let text = text(
        "export function gcd(a: u32, b: u32): u32 {
           while (b !== 0) { const t = a % b; a = b; b = t }
           return a
         }
         export function sum(n: u32): u32 {
           let total: u32 = 0
           for (let i = 0; i < n; i++) total += i & 7
           return total
         }",
    );
    assert!(text.contains("URem"), "{text}");
    assert!(!text.contains("F64") && !text.contains("I64"), "{text}");
}

#[test]
fn a_limit_a_loop_does_not_change_becomes_an_integer() {
    let fixed = "export function f(n: number): u32 {
        let c: u32 = 0
        for (let i = 0; i < n; i++) c++
        return c
    }";
    assert!(text(fixed).contains("ToInt64Saturating"));
    let changed = fixed.replace("c++", "n -= 1");
    assert!(!text(&changed).contains("ToInt64Saturating"));
}

#[test]
fn only_a_type_in_the_source_is_trusted() {
    // `v` can hold more than an `i32`, though its first value is one.
    let guessed = lower("export function f(p: i32): number { let v = p; v = v * p; return v }");
    assert_eq!(guessed.functions[0].locals, [Machine::I32, Machine::F64]);
    let declared =
        lower("export function f(p: i32): number { let v: i32 = p; v = v * p; return v }");
    assert_eq!(declared.functions[0].locals, [Machine::I32, Machine::I32]);
}

#[test]
fn a_value_is_tested_for_zero_before_it_is_cut() {
    let text = text("export function f(a: u32): u32 { return ((a / 16) || 5) >>> 0 }");
    assert!(text.contains("FDiv") && text.contains("FNonZero"), "{text}");
}

#[test]
fn only_a_division_that_can_be_zero_by_zero_hides_its_numerator() {
    let hides = |division: &str| {
        text(&format!(
            "export function f(x: number, n: u32): number {{ return {division} }}"
        ))
        .contains("HideZero")
    };
    assert!(hides("x / n") && hides("0 / x") && hides("n / x"));
    assert!(!hides("x / 3") && !hides("1 / x") && !hides("n / ((n & 7) + 1)"));
}

#[test]
fn wrapped_bigints_stay_in_one_register() {
    let module = lower(
        "const PRIME = 0x100000001b3n
         export function f(h: u64, b: u32): u64 {
           return BigInt.asUintN(64, (h ^ BigInt(b)) * PRIME)
         }",
    );
    let [Stmt::Return(Some(Value::Binary { op, ty, .. }))] = module.functions[0].body.as_slice()
    else {
        panic!("{:?}", module.functions[0].body);
    };
    assert_eq!((*op, *ty), (BinaryOp::Mul, Machine::I64));
}

#[test]
fn a_wrapped_constant_keeps_its_sign() {
    let text = text(
        "export function f(): boolean { return BigInt.asIntN(64, 18446744073709551615n) - 1n < 7n }",
    );
    assert!(!text.contains("18446744073709551615"), "{text}");
}

#[test]
fn refuses_what_has_no_machine_type() {
    refuses(
        "export function f(a: u64, b: u64): boolean { return a * a * b > 1n }",
        "can need more than 64 bits",
    );
    refuses(
        "export function f(n: u32): u64 { let x = 1n; for (let i = 0; i < n; i++) x *= 3n; return x }",
        "declare it as `u64` or `i64`",
    );
    refuses(
        "export function f(a: u32): u32 { if (a > 1) return 1 }",
        "can end without returning a value",
    );
    refuses(
        "export function f(a: u32): u64 { return a as unknown as u64 }"
            .replace("as unknown ", "")
            .as_str(),
        "a number cannot be used as a bigint",
    );
    refuses(
        "export function f(a: number): i64 { return BigInt.asIntN(64, BigInt(a)) }",
        "may not be whole",
    );
    refuses(
        "export function f(a: u32): u32 { let x: boolean = true; x = a; return a }",
        "use two variables",
    );
}

#[test]
fn a_native_file_calls_native_functions_only() {
    let caller = "import { twice, LIMIT, other } from \"./b.ts\"
        export function f(a: u32): u32 { return a < LIMIT ? twice(a) : other(a) }";
    let (file, error) = lower_files(&[("a.ts", caller)]).expect_err("no native file");
    assert_eq!(file, 0);
    assert!(error.to_string().contains("native file"), "{error}");

    let callee = "const LIMIT = 9
        function double(a: u32): u32 { return (a << 1) >>> 0 }
        export { LIMIT, double as twice, double as other }";
    let module = lower_files(&[("a.ts", caller), ("b.ts", callee)]).expect("both are native");
    let symbols: Vec<&str> = module.functions.iter().map(|f| f.symbol.as_str()).collect();
    assert_eq!(symbols, ["a.ts:f", "b.ts:double"]);
    let text = format!("{:?}", module.functions[0].body);
    assert_eq!(text.matches("Call(Function(1)").count(), 2, "{text}");
}

#[test]
fn constants_and_variables_of_several_files_stay_apart() {
    let module = lower_files(&[
        (
            "a.ts",
            "import { B } from \"./b.ts\"
            export const A = B + 1
            let calls: u32 = 1
            export function f(): u32 { calls++; return calls + A }",
        ),
        (
            "b.ts",
            "import { C } from \"./c.ts\"
            export const B = C * 2
            let calls: u32 = 2
            export function g(): u32 { calls++; return calls }",
        ),
        ("c.ts", "export const C = 21"),
    ])
    .expect("the files are native");
    assert_eq!(module.globals.len(), 2);
    let text = |index: usize| format!("{:?}", module.functions[index].body);
    assert!(text(0).contains("43"), "{}", text(0));
    let (first, second) = (text(0), text(1));
    assert_ne!(
        first.contains("SetGlobal(0"),
        second.contains("SetGlobal(0")
    );
}

#[test]
fn a_variable_that_changes_is_not_imported() {
    let files = [
        (
            "a.ts",
            "import { calls } from \"./b.ts\"\nexport function f(): u32 { return calls }",
        ),
        ("b.ts", "export let calls: u32 = 0"),
    ];
    let (file, error) = lower_files(&files).expect_err("it changes");
    assert_eq!(file, 1);
    assert!(error.to_string().contains("export a function"), "{error}");
}

#[test]
fn regular_code_gets_only_calls_of_the_exported_functions() {
    let mut module = hir("function inner(a: u32): u32 { return a }
        export function f(a: u32, b: u64): u64 { inner(a); return b }
        export function g(): void {}");
    let entries = call_native_object(&mut module, &|name| format!("native_{name}")).unwrap();
    let symbols: Vec<&str> = entries.iter().map(|entry| entry.symbol.as_str()).collect();
    assert_eq!(symbols, ["native_f", "native_g"]);
    assert_eq!(module.functions.len(), 2);
    for function in &module.functions {
        assert_eq!(function.body.len(), 1);
        assert!(format!("{:?}", function.body).contains("native_"));
    }
}

#[test]
fn a_global_needs_no_check_that_it_has_a_value() {
    // An importer in a cycle could run `count` early, so lowering adds one.
    let module = hir("import { twice } from \"./b.ts\"
        let calls: u32 = 0
        export function count(): u32 { calls++; return calls }");
    assert!(format!("{:?}", module.functions).contains("js_tdz_check_binding"));
    let native = native_module(&module);
    assert!(!format!("{:?}", native.functions).contains("js_tdz_check_binding"));
}
