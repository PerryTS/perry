//! Files that start with `"use native"`, compiled to an object of their own.
//! Every program also runs in Node, so the expected output is Node's.

use std::path::Path;
use std::process::{Command, Output};

const HEADER: &str =
    "\"use native\"\nimport { type u8, type u32, type u64, type i64 } from \"@perryts/native\"\n";

/// Puts the memory package where an import finds it.
fn install_memory_package(dir: &Path) {
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/perry-native");
    let installed = dir.join("node_modules/@perryts/native");
    std::fs::create_dir_all(installed.join("src")).expect("a package directory");
    std::fs::copy(package.join("package.json"), installed.join("package.json"))
        .expect("copy package.json");
    for file in std::fs::read_dir(package.join("src")).expect("the package source") {
        let file = file.expect("a source file");
        let target = installed.join("src").join(file.file_name());
        std::fs::copy(file.path(), target).expect("copy a source file");
    }
}

fn compile(dir: &Path, files: &[(&str, &str)]) -> Output {
    compile_with(dir, files, &[])
}

fn compile_with(dir: &Path, files: &[(&str, &str)], flags: &[&str]) -> Output {
    for (name, source) in files {
        std::fs::write(dir.join(name), source).expect("write a source file");
    }
    install_memory_package(dir);
    Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args(["compile", "main.ts", "-o", "main_bin", "--no-cache"])
        .args(flags)
        .output()
        .expect("run perry compile")
}

fn run(files: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), files);
    assert!(compiled.status.success(), "{compiled:?}");
    let ran = Command::new(dir.path().join("main_bin"))
        .output()
        .expect("run the program");
    assert!(ran.status.success(), "{ran:?}");
    String::from_utf8_lossy(&ran.stdout).into_owned()
}

fn refusal(files: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), files);
    assert!(!compiled.status.success(), "{files:?} compiled");
    String::from_utf8_lossy(&compiled.stderr).into_owned()
        + &String::from_utf8_lossy(&compiled.stdout)
}

#[test]
fn regular_code_calls_native_functions() {
    let constants = format!(
        "{HEADER}export const PRIME = 0x100000001b3n, SHIFT = 3
        export {{ twice as double }}
        function twice(x: u32): u32 {{ return (x << 1) >>> 0 }}"
    );
    let hash = format!(
        "{HEADER}import {{ PRIME, SHIFT, double as times2 }} from \"./constants.ts\"
        let calls: u32 = 0
        export function hash(n: number, seed: u32): u64 {{
          let h: u64 = 0xcbf29ce484222325n ^ BigInt(seed)
          for (let i = 0; i < n; i++) h = BigInt.asUintN(64, (h ^ BigInt(i & 255)) * PRIME)
          calls++
          return h
        }}
        export function count(): u32 {{ return calls }}
        export function reset(): void {{ calls = 0 }}
        export function shift(x: u32): u32 {{ return (times2(x) << SHIFT) >>> 0 }}
        export function not(x: boolean): boolean {{ return !x }}
        export function same(x: number): number {{ return x }}"
    );
    let output = run(&[
        ("constants.ts", &constants),
        ("hash.ts", &hash),
        (
            "main.ts",
            r#"import { hash, count, reset, shift, not, same } from "./hash.ts"
import * as all from "./hash.ts"
import { SHIFT } from "./constants.ts"
console.log(hash(0, 0), all.hash(1, 0), count(), SHIFT)
reset()
console.log(count(), [1, 2].map(x => shift(x)), not(true), Object.is(same(-0), -0), same(NaN))
"#,
        ),
    ]);
    assert_eq!(
        output,
        "14695981039346656037n 12638153115695167455n 2 3\n0 [ 16, 32 ] false true NaN\n"
    );
}

#[test]
fn an_argument_of_another_type_throws() {
    let native = format!(
        "{HEADER}export function big(x: u64): u64 {{ return x }}
        export function signed(x: i64): i64 {{ return x }}
        export function byte(x: u8): u8 {{ return x }}"
    );
    let output = run(&[
        ("native.ts", &native),
        (
            "main.ts",
            r#"import { big, signed, byte } from "./native.ts"
const any = (x: unknown) => x as never
console.log(big(0n), big(2n ** 63n), big(2n ** 64n - 1n), signed(-(2n ** 63n)), signed(2n ** 63n - 1n), byte(255))
const calls = [() => big(any(1)), () => big(-1n), () => big(2n ** 64n), () => signed(2n ** 63n),
  () => signed(-(2n ** 63n) - 1n), () => byte(256), () => byte(0.5), () => byte(any("1"))]
for (const call of calls) {
  try { console.log("gave", call()) } catch (e) { console.log((e as Error).name) }
}
"#,
        ),
    ]);
    let values = "0n 9223372036854775808n 18446744073709551615n -9223372036854775808n 9223372036854775807n 255\n";
    assert_eq!(output, format!("{values}{}", "TypeError\n".repeat(8)));
}

#[test]
fn zero_divided_by_zero_stays_nan() {
    let native = format!(
        "{HEADER}export function constant(n: u32): number {{ return 0 / n * 5 }}
        function ratio(a: number, b: number): number {{ return a / b }}
        export function inlined(n: u32): number {{ return ratio(0, n) / 4 }}
        export function first(n: u32): number {{
          let last = 1
          for (let i = 0; i < 1; i++) last = i / n * 0
          return last
        }}
        export function any(a: number, b: number): number {{ return a / b * 5 }}"
    );
    let output = run(&[
        ("native.ts", &native),
        (
            "main.ts",
            r#"import { constant, inlined, first, any } from "./native.ts"
console.log(constant(0), inlined(0), first(0), any(0, 0), constant(3), inlined(3), first(3))
console.log(any(-0, 2), any(0, -2), any(6, 2), any(1, 0), any(-1, 0), any(NaN, 1))
"#,
        ),
    ]);
    assert_eq!(
        output,
        "NaN NaN NaN NaN 0 0 0\n-0 -0 15 Infinity -Infinity NaN\n"
    );
}

#[test]
fn objects_live_in_memory_of_their_own() {
    let native = r#""use native"
import { free, type u8, type u32, type u64, type i64 } from "@perryts/native"
class Item {
  value: u64 = 0n
  small: u8 = 7
  isBig: boolean = false
  #weight: number = 0.5
  next: Item | null = null
  constructor(value: u64) { this.value = value; this.isBig = value > 100n }
  get weight(): number { return this.#weight * this.small }
  set weight(x: number) { this.#weight = x }
  push(by: u8): u8 { return this.small += by }
}
class Stack {
  top: Item | null = null
  size: u32 = 0
  push(value: u64): Item {
    const item = new Item(value)
    item.next = this.top
    this.top = item
    this.size++
    return item
  }
  pop(): u64 {
    const item = this.top
    if (item === null) return 0n
    const value = item.value
    this.top = item.next
    this.size--
    free(item)
    return value
  }
  static of(count: u32): Stack {
    const stack = new Stack()
    for (let i = 0; i < count; i++) stack.push(BigInt(i) * 30n)
    return stack
  }
}
let kept: Stack | null = null
export function sum(count: u32): u64 {
  const stack = Stack.of(count)
  let total: u64 = 0n
  while (stack.top !== null) total = BigInt.asUintN(64, total * 3n + stack.pop())
  free(stack)
  return total
}
export function fields(value: u64): number {
  const item = new Item(value), old = item.small++
  item.weight = item.weight + item.push(2)
  const result = item.weight * 10 + old + (item.isBig ? 1000 : 0)
  free(item)
  return result
}
export function keep(value: u64): u32 {
  const stack = kept ?? (kept = new Stack())
  const item = stack.push(value)
  return stack.top === item && item.next !== item ? stack.size : 0
}
export function release(): i64 {
  if (!kept) return -1n
  const last = kept.pop()
  while (kept.size > 0) kept.pop()
  free(kept)
  kept = null
  return last
}
"#;
    let output = run(&[
        ("native.ts", native),
        (
            "main.ts",
            r#"import { sum, fields, keep, release } from "./native.ts"
console.log(sum(0), sum(5), sum(1000), fields(1n), fields(101n))
console.log(release(), keep(4n), keep(5n), keep(6n), release(), release(), keep(1n))
"#,
        ),
    ]);
    assert_eq!(
        output,
        "0n 12780n 12237873497462248264n 1407 2407\n-1n 1 2 3 6n -1n 1\n"
    );
}

#[test]
fn native_files_share_classes() {
    let item = format!(
        "{HEADER}import {{ type List }} from \"./list.ts\"
        let made: u32 = 0
        export class Item {{
          value: u64
          owner: List
          next: Item | null = null
          constructor(owner: List, value: u64) {{ this.owner = owner; this.value = value; made++ }}
          get isFirst(): boolean {{ return this.owner.first === this }}
        }}
        export function count(): u32 {{ return made }}"
    );
    let list = format!(
        "{HEADER}import {{ free }} from \"@perryts/native\"
        import {{ Item }} from \"./item.ts\"
        export class List {{
          first: Item | null = null
          add(value: u64): Item {{
            const item = new Item(this, value)
            item.next = this.first
            this.first = item
            return item
          }}
        }}
        export function sum(n: u32): u64 {{
          const list = new List()
          let total: u64 = 0n
          for (let i = 0; i < n; i++) if (list.add(BigInt(i)).isFirst) total += 1000n
          for (let item = list.first; item !== null;) {{
            total += item.value + (item.isFirst ? 5n : 0n)
            const next: Item | null = item.next
            free(item)
            item = next
          }}
          free(list)
          return total
        }}"
    );
    let output = run(&[
        ("item.ts", &item),
        ("list.ts", &list),
        (
            "main.ts",
            r#"import { sum } from "./list.ts"
import { count, type Item } from "./item.ts"
import { type List } from "./list.ts"
type Both = [Item, List]
console.log(sum(4), count(), sum(0), count())
"#,
        ),
    ]);
    assert_eq!(output, "4011n 4 0n 4\n");
}

#[test]
fn native_code_does_not_call_regular_code() {
    let native = format!(
        "{HEADER}import {{ plus }} from \"./regular.ts\"\nexport function f(x: number): number {{\n  return plus(x)\n}}\n"
    );
    let message = refusal(&[
        (
            "regular.ts",
            "export function plus(x: number): number { return x + 1 }",
        ),
        ("native.ts", &native),
        (
            "main.ts",
            "import { f } from \"./native.ts\"\nconsole.log(f(1))",
        ),
    ]);
    assert!(
        message.contains("`plus` is not a function of a native file"),
        "{message}"
    );
    assert!(message.contains("native.ts:5"), "{message}");
}

#[test]
fn regular_code_holds_native_objects() {
    let native = format!(
        "{HEADER}import {{ free }} from \"@perryts/native\"
        class Item {{ value: u64 = 0n; next: Item | null = null }}
        export class Stack {{ top: Item | null = null; size: u32 = 0 }}
        export class Other {{ x: u32 = 0 }}
        export function createStack(): Stack {{ return new Stack() }}
        export function createOther(): Other {{ return new Other() }}
        export function push(stack: Stack, value: u64): Stack {{
          const item = new Item()
          item.value = value
          item.next = stack.top
          stack.top = item
          stack.size++
          return stack
        }}
        export function pop(stack: Stack): u64 {{
          const item = stack.top
          if (item === null) return 0n
          const value = item.value
          stack.top = item.next
          stack.size--
          free(item)
          return value
        }}
        export function top(stack: Stack | null): Item | null {{ return stack === null ? null : stack.top }}
        export function size(stack: Stack): u32 {{ return stack.size }}
        export function destroyStack(stack: Stack): void {{
          while (stack.top !== null) pop(stack)
          free(stack)
        }}"
    );
    let output = run(&[
        ("stack.ts", &native),
        (
            "main.ts",
            r#"import { createStack, createOther, push, pop, top, size, destroyStack, type Stack } from "./stack.ts"
const a: Stack = createStack(), b = createStack()
console.log(push(a, 7n) === a, a === b, top(b), top(null), top(a) === top(a), typeof a)
const names = new Map<Stack, string>([[a, "a"], [b, "b"]])
const weak = new WeakMap<Stack, number>([[b, 2]])
let same = 0
for (let i = 0; i < 200000; i++) {
  if (push(i % 2 === 0 ? a : b, BigInt(i)) === (i % 2 === 0 ? a : b)) same++
  top(a)
}
console.log(same, size(a), size(b), names.get(push(a, 1n)), names.get(push(b, 2n)), weak.get(push(b, 3n)))
console.log(pop(a), pop(b), pop(b), pop(b))
destroyStack(a)
destroyStack(b)
"#,
        ),
    ]);
    assert_eq!(
        output,
        "true false null null true object\n200000 100001 100000 a b 2\n1n 3n 2n 199999n\n"
    );
    // Node has no types at run time, so only Perry can refuse these.
    let output = run(&[
        ("stack.ts", &native),
        (
            "main.ts",
            r#"import { createOther, size } from "./stack.ts"
for (const wrong of [createOther(), null, undefined, {}, 1, "s"]) {
  try { console.log(size(wrong as never)) } catch (error) { console.log(error instanceof TypeError) }
}
"#,
        ),
    ]);
    assert_eq!(output, "true\n".repeat(6));
}

#[test]
fn regular_code_does_not_create_native_objects() {
    let native = format!("{HEADER}export class Item {{ x: u32 = 0 }}");
    let message = refusal(&[
        ("native.ts", &native),
        (
            "main.ts",
            "import { Item } from \"./native.ts\"\nconsole.log(new Item())",
        ),
    ]);
    assert!(
        message.contains(
            "`Item` is a class of a native file, which regular code can only use as a type"
        ),
        "{message}"
    );
}

fn suite_passes(flags: &[&str]) {
    let dir = tempfile::tempdir().expect("a directory");
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/perry-native/test");
    std::fs::create_dir_all(dir.path().join("programs")).expect("a directory");
    for folder in ["", "programs"] {
        for file in std::fs::read_dir(tests.join(folder)).expect("the suite") {
            let file = file.expect("a file");
            if file.path().is_file() {
                let target = dir.path().join(folder).join(file.file_name());
                std::fs::copy(file.path(), target).expect("copy a test");
            }
        }
    }
    let compiled = compile_with(dir.path(), &[("main.ts", "import \"./suite.ts\"\n")], flags);
    assert!(compiled.status.success(), "{compiled:?}");
    let ran = Command::new(dir.path().join("main_bin"))
        .output()
        .expect("run the suite");
    let output = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success(), "{output}");
    assert!(output.contains(" passed, 0 failed"), "{output}");
    assert!(
        output.contains("ok   tagged: leads back to the object"),
        "{output}"
    );
}

#[test]
fn the_suite_of_the_memory_package_passes() {
    suite_passes(&[]);
}

#[test]
fn the_suite_of_the_memory_package_passes_in_a_debug_build() {
    suite_passes(&["--native-debug"]);
}

#[test]
fn a_native_function_works_on_the_arrays_of_its_caller() {
    let native = "\"use native\"
        import { type u8, type u32, type u64, type i64 } from \"@perryts/native\"
        export function bytes(a: Uint8Array): u32 { let s: u32 = 0; for (const x of a) s += x; return s }
        export function fill(a: Uint32Array, x: number): void { a.fill(x) }
        export function views(a: Uint8Array, b: Uint32Array): u32 {
          let s: u32 = 0
          for (let i = 0; i < b.length; i++) { b[i] = i + 1; s += a[i * 4]; a[i * 4] = 9; s += b[i] }
          return s
        }
        export function halves(a: Float64Array, b: Float32Array): number {
          for (let i = 0; i < a.length; i++) a[i] = b[i] / 2
          return a.length
        }
        export function small(a: Int8Array, b: Int16Array, c: Uint16Array, d: Int32Array): number {
          a[0] = 200; b[0] = 40000; c[0] = -1; d[0] = 3000000000
          return a[0] + b[0] + c[0] + d[0]
        }
        export function wide(a: BigUint64Array, b: BigInt64Array): u64 { a[0] = a[1] * 3n; b[0]--; return a[0] }
        export function maybe(a: Uint8Array | null): u32 { return a === null ? 99 : a.length }";
    let output = run(&[
        ("native.ts", native),
        (
            "main.ts",
            r#"import { bytes, fill, views, halves, small, wide, maybe } from "./native.ts"
const a = new Uint8Array([1, 2, 3, 250])
console.log(bytes(a), bytes(a.subarray(1, 3)), bytes(new Uint8Array(0)), bytes(Buffer.from("abc")))
const all = new Uint32Array(6)
fill(all.subarray(1, 4), -1)
console.log(all.join())
const buffer = new ArrayBuffer(12)
console.log(views(new Uint8Array(buffer), new Uint32Array(buffer)))
console.log(views(new Uint8Array(buffer, 0, 8), new Uint32Array(buffer, 0, 2)))
const half = new Float64Array(3)
console.log(halves(half, new Float32Array([1, 0.5, 3])), half.join())
const [b, c, d, e] = [new Int8Array(1), new Int16Array(1), new Uint16Array(1), new Int32Array(1)]
console.log(small(b, c, d, e), b[0], c[0], d[0], e[0])
const f = new BigUint64Array([0n, 2n ** 63n + 5n]), g = new BigInt64Array([-(2n ** 63n)])
console.log(wide(f, g), f[0], g[0])
console.log(maybe(null), maybe(a), maybe(new Uint8Array(0)))
const any = (x: unknown) => x as never
for (const wrong of [new Uint32Array(1), new Uint8ClampedArray(1), new DataView(buffer), buffer, [1], null, undefined, 5, "a"]) {
  try { console.log(bytes(any(wrong))) } catch (error) { console.log((error as Error).name) }
}
"#,
        ),
    ]);
    let expected = "256 5 0 294\n0,4294967295,4294967295,4294967295,0,0\n33\n21\n\
        3 0.5,0.25,1.5\n-1294927353 -56 -25536 65535 -1294967296\n\
        9223372036854775823n 9223372036854775823n 9223372036854775807n\n99 4 0\n";
    assert_eq!(output, format!("{expected}{}", "TypeError\n".repeat(9)));
}

#[test]
fn an_array_stays_in_native_code() {
    let refuses = |function: &str, message: &str| {
        let native = format!(
            "\"use native\"\nimport {{ alloc, u32, type Arena, type Structs }} from \"@perryts/native\"
            class Slot {{ x: u32 = 0 }}\nexport {function}"
        );
        let output = refusal(&[
            ("native.ts", &native),
            (
                "main.ts",
                "import { f } from \"./native.ts\"\nf(null as never)\n",
            ),
        ]);
        assert!(output.contains(message), "{function}\n{output}");
        assert!(output.contains("native.ts:"), "{output}");
    };
    let hold = "a regular file cannot hold this";
    refuses(
        "function f(n: u32): Uint32Array { return alloc(u32, n) }",
        hold,
    );
    refuses(
        "function f(n: u32): Structs<Slot> { return alloc(Slot, n) }",
        hold,
    );
    let pass = "a regular file cannot pass this";
    refuses(
        "function f(a: Structs<Slot>): u32 { return a.length }",
        pass,
    );
    refuses("function f(a: Arena): u32 { return a.size }", pass);
}

#[test]
fn a_debug_build_names_the_line_of_a_mistake() {
    let native = "\"use native\"
import { alloc, arena, free, u8, u32 } from \"@perryts/native\"
class Item { x: u32 = 1; next: Item | null = null }
export function f(n: u32, x: number): number {
  using a = alloc(u32, 4)
  const item = new Item()
  if (n === 0) { free(item); return a[3] + x }
  if (n === 1) return a[x]
  if (n === 2) { free(item); return item.x }
  if (n === 3) { free(item); free(item) }
  if (n === 4) return item.next!.x
  if (n === 5) { const small: u8 = x * 100; return small }
  if (n === 6) { const r = arena(64); const b = r.alloc(u32, 2); free(r); return b[1] }
  return x
}
";
    let main = "import { f } from \"./native.ts\"\nconsole.log(f(Number(process.argv[2]), 4))\n";
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("native.ts", native), ("main.ts", main)];
    let compiled = compile_with(dir.path(), &files, &["--native-debug"]);
    assert!(compiled.status.success(), "{compiled:?}");
    let run = |case: &str| {
        let ran = Command::new(dir.path().join("main_bin"))
            .arg(case)
            .output()
            .expect("run the program");
        let output = String::from_utf8_lossy(&ran.stdout).into_owned();
        let errors = String::from_utf8_lossy(&ran.stderr).into_owned();
        (ran.status.code(), output, errors)
    };
    assert_eq!(run("0"), (Some(0), "4\n".to_string(), String::new()));
    let (code, output, errors) = run("7");
    assert_eq!((code, output.as_str()), (Some(0), "4\n"));
    assert!(errors.contains("Leak: 16 bytes"), "{errors}");
    assert!(errors.contains("native.ts:6:"), "{errors}");
    for (case, message, lines) in [
        (
            "1",
            "index 4 is outside of an array with length 4",
            &[8][..],
        ),
        ("2", "used after it was freed", &[9, 6, 9]),
        ("3", "freed twice", &[10, 6, 10]),
        ("4", "`null` is used as an object", &[11]),
        ("5", "400 does not fit `u8`", &[12]),
        ("6", "used after it was freed", &[13, 13, 13]),
    ] {
        let (code, output, errors) = run(case);
        assert_eq!((code, output.as_str()), (Some(1), ""), "{case}: {errors}");
        assert!(errors.contains(message), "{case}: {errors}");
        let named: Vec<u32> = errors
            .split("native.ts:")
            .skip(1)
            .filter_map(|rest| rest.split(':').next()?.parse().ok())
            .collect();
        assert_eq!(named, lines, "{case}: {errors}");
    }
}

#[test]
fn a_native_file_compiles_for_another_system() {
    let dir = tempfile::tempdir().expect("a directory");
    let files = [
        (
            "main.ts",
            "import { half } from \"./half.ts\"\nconsole.log(half(9))\n",
        ),
        (
            "half.ts",
            "\"use native\"\nimport { type u32 } from \"@perryts/native\"\n\
             export function half(n: u32): u32 { return n >>> 1 }\n",
        ),
    ];
    for target in ["linux-x86_64", "linux-aarch64"] {
        let compiled = compile_with(dir.path(), &files, &["--target", target, "--no-link"]);
        let output = String::from_utf8_lossy(&compiled.stderr);
        assert!(compiled.status.success(), "{target}: {output}");
        assert!(!output.contains("regular TypeScript"), "{target}: {output}");
    }
}
