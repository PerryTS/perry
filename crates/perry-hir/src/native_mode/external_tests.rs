//! `declare function`: a function of C, called directly.

use super::debug_tests::debug;
use super::ir::{External, Scalar};
use super::lower_tests::{lower, lower_files, refuses, text};

const PWRITE: &str = "declare function pwrite(fd: i32, bytes: Uint8Array, n: u64, at: i64): i64\n";

fn rejects(body: &str, needle: &str, at: &str) {
    let source =
        format!("\"use native\"\nimport {{ type i32, type u64 }} from \"@perryts/native\"\n{body}");
    let module = perry_parser::parse_typescript(&source, "a.ts").expect("the source parses");
    let error = super::check_module(&module, "a.ts").expect_err(body);
    let error = error
        .downcast_ref::<crate::error::LowerError>()
        .expect("an error with a source position");
    assert!(
        error.message.contains(needle),
        "{body}\nmessage: {}",
        error.message
    );
    let span = error.span.expect("a span");
    let base = module.span.lo.0.min(1);
    let text = &source[(span.lo.0 - base) as usize..(span.hi.0 - base) as usize];
    assert!(text.starts_with(at), "{body}\nspan covers: {text}");
}

#[test]
fn a_declared_function_is_the_c_function_of_its_name() {
    let module = lower(&format!(
        "{PWRITE}export function f(fd: i32, a: Uint8Array): i64 {{ return pwrite(fd, a, 8n, 16n) }}"
    ));
    let pwrite = External {
        name: "pwrite".to_string(),
        params: vec![
            Scalar::I32,
            Scalar::Numbers(&Scalar::U8),
            Scalar::U64,
            Scalar::I64,
        ],
        result: Some(Scalar::I64),
    };
    assert_eq!(module.externals, [pwrite]);
    // One call, with the address of the first byte and no length.
    let text = format!("{:?}", module.functions);
    let call = "Call(External(0), Some(I64), [Local(0, I32), Data(Local(1, Array)), \
                Int(I64, 8), Int(I64, 16)])";
    assert_eq!(text.matches(call).count(), 1, "{text}");
    assert_eq!(text.matches("Call(").count(), 1, "{text}");
    assert!(!text.contains("Length("), "{text}");
}

#[test]
fn a_file_without_a_declared_function_has_none() {
    let module = lower("export function f(a: u32): u32 { return a }");
    assert_eq!(module.externals, []);
}

#[test]
fn an_object_goes_as_its_address_and_null_as_no_address() {
    let body = "class Point { x: u32 = 0 }
        declare function use(point: Point | null, bytes: Uint8Array | null, flag: boolean): void
        export function f(point: Point): void { use(point, null, true); use(null, null, false) }";
    let text = text(body);
    assert!(
        text.contains("Do(Call(External(0), None, [Local(0, Ptr), Data(NoArray), Int(I1, 1)]))"),
        "{text}"
    );
    assert!(
        text.contains("Do(Call(External(0), None, [Null, Data(NoArray), Int(I1, 0)]))"),
        "{text}"
    );
}

#[test]
fn another_native_file_calls_the_same_function() {
    let entry = "import { getpid as pid, twice } from \"./b.ts\"
        export function f(): i32 { return pid() + twice() }";
    let other = "export declare function getpid(): i32
        export function twice(): i32 { return getpid() * 2 }";
    let module = lower_files(&[("a.ts", entry), ("b.ts", other)]).expect("two files");
    assert_eq!(module.externals.len(), 1);
    assert_eq!(module.externals[0].name, "getpid");
    let text = format!("{:?}", module.functions);
    assert_eq!(
        text.matches("Call(External(0), Some(I32), [])").count(),
        2,
        "{text}"
    );
}

#[test]
fn a_function_nobody_declared_is_not_called() {
    // A declaration that is not exported stays in its file.
    let entry = "import { getpid } from \"./b.ts\"
        export function f(): i32 { return getpid() }";
    let other = "declare function getpid(): i32
        export function g(): i32 { return getpid() }";
    assert!(lower_files(&[("a.ts", entry), ("b.ts", other)]).is_err());
}

#[test]
fn only_a_debug_build_checks_what_c_gets() {
    let body = format!(
        "class Point {{ x: u32 = 0 }}
         declare function use(point: Point, other: Point | null, bytes: Uint8Array | null): void
         {PWRITE}export function f(fd: i32, a: Uint8Array, point: Point): i64 {{
           use(point, point, a)
           return pwrite(fd, a, 8n, 16n)
         }}"
    );
    let release = text(&body);
    assert!(
        !release.contains("CheckMemory") && !release.contains("Require"),
        "{release}"
    );
    let module = debug(&body);
    let f = module.functions.iter().find(|f| f.symbol == "f");
    let text = format!("{:?}", f.expect("the function").body);
    // The array of `pwrite` and the object that is not `null`; nothing for
    // the two that may be `null`.
    assert_eq!(text.matches("CheckMemory").count(), 2, "{text}");
    assert_eq!(text.matches("External(").count(), 2, "{text}");
}

#[test]
fn c_gets_numbers_and_addresses_only() {
    for (declaration, needle, at) in [
        (
            "declare function puts(text: string): i32",
            "no string",
            "string",
        ),
        (
            "declare function getenv(name: Uint8Array): string",
            "no string",
            "string",
        ),
        (
            "declare function qsort(a: Uint8Array, n: u64, size: u64, less: (a: u64, b: u64) => i32): void",
            "no function",
            "(a: u64",
        ),
        (
            "declare function signal(n: i32): () => void",
            "no function",
            "() => void",
        ),
        ("declare function f(x: Date): i32", "`Date`", "Date"),
        ("declare function f(x: i32[]): i32", "alloc", "i32[]"),
        (
            "declare function f(x: unknown): i32",
            "`unknown`",
            "unknown",
        ),
        ("declare function f(x: bigint): i32", "`u64`", "bigint"),
        ("declare function f(x: void): i32", "`void`", "void"),
        ("declare function f(x): i32", "name with a type", "x"),
        ("declare function f(x?: i32): i32", "name with a type", "x"),
        (
            "declare function f(...x: i32[]): i32",
            "name with a type",
            "...x",
        ),
        ("declare function f(x: i32)", "returns", "declare function"),
        ("declare function f<T>(x: i32): i32", "generic", "<T>"),
        // Without `declare` it is a function that lost its body.
        ("function f(x: i32): i32", "body", "function f"),
    ] {
        rejects(declaration, needle, at);
    }
    // What the type check lets through and C has no form for.
    let header = "class Point { x: u32 = 0 }\n";
    for (declaration, needle) in [
        ("declare function f(points: Structs<Point>): void", "takes"),
        ("declare function f(memory: Arena): void", "takes"),
        ("declare function f(): Uint8Array", "`u64`"),
        ("declare function f(): Point", "`u64`"),
        ("declare function f(): Point | null", "`u64`"),
    ] {
        refuses(&format!("{header}{declaration}"), needle);
    }
}
