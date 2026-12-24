use super::check_module;

const HEADER: &str =
    "\"use native\"\nimport { alloc, arena, free, type Structs, u8, u32, type u64 } from \"@perryts/native\"\n";

fn check_file(source: &str, path: &str) -> Result<bool, String> {
    let module = perry_parser::parse_typescript(source, path).expect("the source parses");
    check_module(&module, path)
        .map(|native| native.is_some())
        .map_err(|e| e.to_string())
}

fn accepts(body: &str) {
    let source = format!("{HEADER}{body}");
    assert_eq!(check_file(&source, "a.ts"), Ok(true), "{body}");
}

/// The body is refused, the message names `needle`, and the span covers `at`.
fn rejects(body: &str, needle: &str, at: &str) {
    let source = format!("{HEADER}{body}");
    let module = perry_parser::parse_typescript(&source, "a.ts").expect("the source parses");
    let error = check_module(&module, "a.ts").expect_err(body);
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
fn only_a_leading_directive_in_typescript_makes_a_file_native() {
    let closure = "export const f = () => 1;";
    for source in [
        closure.to_string(),
        format!("// \"use native\"\n{closure}"),
        format!("import \"./a.ts\"\n\"use native\"\n{closure}"),
        format!("\"use\\x20native\"\n{closure}"),
        format!("(\"use native\")\n{closure}"),
        "export function f() { \"use native\"; return () => 1; }".to_string(),
    ] {
        assert_eq!(check_file(&source, "a.ts"), Ok(false), "{source}");
    }
    for start in [
        "'use native';",
        "\"use strict\"\n\"use native\"\n",
        "// text\n\"use native\"\n",
    ] {
        assert!(
            check_file(&format!("{start}{closure}"), "a.ts").is_err(),
            "{start}"
        );
    }
    // Packages for other tools use directives of their own.
    assert_eq!(
        check_file(&format!("\"use native\"\n{closure}"), "a.js"),
        Ok(false)
    );
    assert!(check_file(&format!("\"use native\"\n{closure}"), "a.mts").is_err());
}

#[test]
fn accepts_what_compiles_to_machine_code() {
    accepts(
        "class Item { value: u64 = 0n; next: Item | null = null }
         class Stack { top: Item | null = null; size: u32 = 0 }
         export function push(stack: Stack, value: u64): void {
           const item = new Item()
           item.value = value
           item.next = stack.top
           stack.top = item
           stack.size++
         }
         export function pop(stack: Stack): u64 {
           const item = stack.top
           if (item === null) return 0n
           const value = item.value
           stack.top = item.next
           stack.size--
           free(item)
           return value
         }",
    );
    accepts(
        "export class Slot {
           key: u64 = 0n
           off: u32
           len: u32 = 0
           #mark: boolean = false
           constructor() { this.off = 4 }
           get end(): u32 { return this.off + this.len }
           set start(v: u32) { this.off = v }
           moveTo(off: u32): void { this.off = off; this.#mark = true }
           static size(): u32 { return 16 }
         }
         export function make(n: u32): Structs<Slot> { return alloc(Slot, n) }
         export function sum(n: u32): u32 {
           using a = arena(4096)
           const slots = a.alloc(Slot, n)
           let total = 0
           for (const slot of slots) total += slot.len
           return total
         }",
    );
    accepts(
        "const PRIME = 0x100000001b3n, MASK = (1 << 12) - 1
         let calls: u32 = 0
         type Ref = u64 | null
         export { hash as fnv }
         function hash(bytes: Uint8Array<ArrayBuffer>, n: u32): u64 {
           let h: u64 = 0xcbf29ce484222325n
           for (let i = 0; i < n; i++) h = BigInt.asUintN(64, (h ^ BigInt(bytes[i])) * PRIME)
           calls = (calls + 1) >>> 0
           return h
         }",
    );
    accepts(
        "export function all(x: number, y: number): number {
           let r = Math.imul(x, y) | 0
           outer: do {
             while (r > 0) { r -= 1; if (r === 3) continue outer }
             switch (r & 3) { case 0: r += 1; break; default: r = -r }
           } while (r !== r && !(x < y) || y >= 2)
           return x > y ? Number(BigInt(r) as u64) : (r satisfies number)
         }",
    );
}

#[test]
fn rejects_what_needs_the_runtime() {
    let inside = |code: &str| format!("export function f(n: u32): void {{ {code} }}");
    for (code, needle, at) in [
        ("const o = { a: 1 }", "object literal", "{ a: 1 }"),
        ("const a = [1, 2]", "array literal", "[1, 2]"),
        ("const g = () => n", "closure", "() => n"),
        ("const g = function () {}", "closure", "function"),
        ("function g() {}", "closure", "function g"),
        ("class A {}", "class", "class A"),
        ("const s = \"text\"", "string", "\"text\""),
        ("const s = `a${n}`", "string", "`a"),
        ("const r = /a/", "regular expression", "/a/"),
        ("throw n", "exception", "throw"),
        ("try { f(n) } finally { f(n) }", "exception", "try"),
        ("for (const k in n) {}", "for-in", "for"),
        ("const { a } = n", "destructuring", "{ a }"),
        ("var x = 1", "`let`", "var"),
        ("const t = typeof n", "typeof", "typeof n"),
        ("const t = n instanceof f", "instanceof", "n instanceof"),
        ("const t = n?.a", "`?.`", "n?.a"),
        ("const t = undefined", "`null`", "undefined"),
        ("f(...n)", "spread", "..."),
        ("console.log(n)", "`console`", "console"),
        ("JSON.parse(n)", "`JSON`", "JSON"),
        ("const m = new Map()", "`Map`", "new Map"),
        (
            "const a = new Uint32Array(n)",
            "alloc(u32, ",
            "new Uint32Array",
        ),
        (
            "const a = new BigUint64Array(n)",
            "alloc(u64, ",
            "new BigUint64Array",
        ),
        ("const a = n as any", "`any`", "any"),
        ("const a: string = n", "`string`", "string"),
        ("import(\"./a.ts\")", "import", "import"),
    ] {
        rejects(&inside(code), needle, at);
    }
    rejects(
        "export async function f(n: u32) { await n }",
        "async",
        "async",
    );
}

#[test]
fn rejects_declarations_without_a_fixed_shape() {
    for (code, needle, at) in [
        ("export function f(x) {}", "type", "x"),
        ("export function f(x: u32 = 1) {}", "default", "x"),
        ("export function f(x?: u32) {}", "optional", "x"),
        ("export function f(...x: Uint32Array) {}", "rest", "...x"),
        ("export function f<T>(x: T) {}", "generic", "<T>"),
        ("export function* f() {}", "generator", "function*"),
        ("export function f(x: bigint) {}", "`u64`", "bigint"),
        ("export function f(x: u32[]) {}", "alloc", "u32[]"),
        ("export function f(x: u32 | u64) {}", "union", "u32 | u64"),
        ("export function f(x: Slots) {}", "`Slots`", "Slots"),
        ("export function f(x: Map<u32, u32>) {}", "`Map`", "Map"),
        ("class A { x = 1 }", "type", "x"),
        ("class A { x?: u32 }", "optional", "x"),
        ("class A { static x: u32 = 1 }", "static", "static x"),
        ("class A { static { } }", "static", "static {"),
        ("class A { [1 + 1]: u32 = 1 }", "name", "[1 + 1]"),
        ("class A {} class B extends A {}", "inheritance", "A"),
        ("class A<T> {}", "generic", "<T>"),
        (
            "class A { constructor(private x: u32) {} }",
            "field",
            "private x",
        ),
        ("interface A { x: u32 }", "class", "interface A"),
        ("enum A { B }", "const", "enum A"),
        (
            "export default function f() {}",
            "default",
            "export default",
        ),
        ("export * from \"./a.ts\"", "re-export", "export *"),
        ("export { a } from \"./a.ts\"", "re-export", "export { a }"),
        ("import fs from \"node:fs\"", "named", "fs"),
        (
            "import { readFileSync } from \"node:fs\"",
            "node:fs",
            "import",
        ),
        ("import \"./a.ts\"", "named", "import"),
        ("const table = alloc(u32, 256)", "constant", "alloc"),
        ("const table = Math.random()", "constant", "Math"),
        ("free(1)", "top level", "free"),
        ("export const f = () => 1", "constant", "()"),
    ] {
        rejects(code, needle, at);
    }
    accepts("import type { Socket } from \"node:net\"\nimport { type A } from \"node:fs\"");
    accepts(
        "import { Slot, make } from \"./slots.ts\"\nexport function f(s: Slot): void { make(s) }",
    );
}

#[test]
fn accepts_the_programs_of_the_memory_package() {
    for source in [
        include_str!("../../../../packages/perry-native/test/programs/slots.ts"),
        include_str!("../../../../packages/perry-native/test/programs/stack.ts"),
        include_str!("../../../../packages/perry-native/test/programs/tagged.ts"),
    ] {
        assert_eq!(
            check_file(&format!("\"use native\"\n{source}"), "a.ts"),
            Ok(true)
        );
    }
}
