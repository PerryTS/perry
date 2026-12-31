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
    compile_as(dir, files, flags, &[])
}

fn compile_as(
    dir: &Path,
    files: &[(&str, &str)],
    flags: &[&str],
    variables: &[(&str, &str)],
) -> Output {
    for (name, source) in files {
        std::fs::write(dir.join(name), source).expect("write a source file");
    }
    install_memory_package(dir);
    Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args(["compile", "main.ts", "-o", "main_bin", "--no-cache"])
        .args(flags)
        .envs(variables.iter().copied())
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
fn a_bigint_made_a_number_compares_as_that_number() {
    let native = format!(
        "{HEADER}
        export function count(n: i64): u32 {{
          let c: u32 = 0
          const end = Number(n)
          for (let i = 0; i < end; i++) c++
          for (let i = 0; i < Number(n); i++) c++
          for (let i = 10; i >= end; i--) c++
          return c
        }}
        export function countWide(n: u64): u32 {{
          let c: u32 = 0
          const end = Number(n)
          for (let i = 0; i <= end; i++) {{ c++; if (i === 20) break }}
          for (let i = 0; Number(n) !== i; i++) {{ c++; if (i === 20) break }}
          return c
        }}
        export function signs(a: i64, b: i64, x: number): u32 {{
          const l = Number(a), r = Number(b)
          let bits: u32 = 0
          if (l === r) bits += 1
          if (l < r) bits += 2
          if (Number(a) <= x) bits += 4
          if (l === x) bits += 8
          if (l === 9007199254740992) bits += 16
          if (l + 1 === r) bits += 32
          if (a === b) bits += 64
          if (l > 9007199254740991) bits += 128
          return bits
        }}"
    );
    let main = "import { count, countWide, signs } from \"./native.ts\"
      const near = 9007199254740992n
      console.log([-3n, 0n, 1n, 7n, 10n].map(count).join())
      console.log([0n, 5n, 19n, near + 1n, 18446744073709551615n].map(countWide).join())
      const all = [-near - 1n, -near, -1n, 0n, near - 1n, near, near + 1n, near + 2n, 9223372036854775807n]
      for (const a of all) {
        console.log(all.map((b) => signs(a, b, Number(near))).join() + \" \" + signs(a, a, NaN))
      }";
    let near = 1i64 << 53;
    let all = [
        -near - 1,
        -near,
        -1,
        0,
        near - 1,
        near,
        near + 1,
        near + 2,
        i64::MAX,
    ];
    let signs = |a: i64, b: i64, x: f64| {
        let (l, r) = (a as f64, b as f64);
        let tests = [
            l == r,
            l < r,
            l <= x,
            l == x,
            l == 9007199254740992.0,
            l + 1.0 == r,
            a == b,
            l > 9007199254740991.0,
        ];
        tests
            .iter()
            .rev()
            .fold(0, |bits, test| bits * 2 + *test as u32)
    };
    let mut expected = "14,11,12,18,21\n1,11,39,42,42\n".to_string();
    for a in all {
        let row: Vec<String> = all
            .iter()
            .map(|b| signs(a, *b, near as f64).to_string())
            .collect();
        expected += &format!("{} {}\n", row.join(","), signs(a, a, f64::NAN));
    }
    assert_eq!(run(&[("native.ts", &native), ("main.ts", main)]), expected);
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

/// `f(BigInt(x))` hands the 64 bits over without a BigInt: the values, the
/// errors and their order are those of the two steps.
#[test]
fn a_number_made_a_bigint_for_a_native_call_keeps_its_value() {
    let native = format!(
        "{HEADER}export function big(x: u64): u64 {{ return x }}
        export function signed(x: i64): i64 {{ return x }}
        export function both(x: i64, y: u64, n: u32): i64 {{ return x * 1000n + BigInt(n) + (y & 7n) }}"
    );
    let output = run(&[
        ("native.ts", &native),
        (
            "main.ts",
            r#"import { big, signed, both } from "./native.ts"
const any = (x: unknown) => x as never
console.log(big(BigInt(0)), big(BigInt(-0)), big(BigInt(2 ** 53)), big(BigInt(2 ** 63)), signed(BigInt(-5)))
console.log(signed(BigInt(-(2 ** 63))), signed(BigInt(2 ** 53 - 1)), signed(BigInt(-(2 ** 53))), signed(BigInt(1e18)))
console.log(signed(BigInt("12")), signed(BigInt(true)), signed(BigInt(7n)), signed(BigInt(any({ valueOf: () => 9 }))))
let sum = 0n
for (let i = 0; i < 100000; i++) sum += both(BigInt(i), BigInt(i * 3), i % 10)
console.log(sum)
const log: string[] = []
const note = (x: unknown) => (log.push(String(x)), any(x))
const calls = [
  () => signed(BigInt(1.5)), () => signed(BigInt(NaN)), () => big(BigInt(Infinity)), () => big(BigInt(any(undefined))),
  () => signed(BigInt("x")), () => big(BigInt(-1)), () => signed(BigInt(2 ** 63)), () => big(BigInt(2 ** 64)),
  () => both(BigInt(note(0.5)), BigInt(note(1)), note(2)), () => both(BigInt(note(3)), BigInt(note(null)), note(4)),
]
for (const call of calls) {
  try { console.log("gave", call()) } catch (e) { console.log((e as Error).name) }
}
console.log(log.join())
"#,
        ),
    ]);
    let values = "0n 0n 9007199254740992n 9223372036854775808n -5n\n\
        -9223372036854775808n 9007199254740991n -9007199254740992n 1000000000000000000n\n\
        12n 1n 7n 9n\n4999950800000n\n";
    let errors = "RangeError\nRangeError\nRangeError\nTypeError\nSyntaxError\n\
        TypeError\nTypeError\nTypeError\nRangeError\nTypeError\n";
    assert_eq!(output, format!("{values}{errors}0.5,3,null\n"));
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

#[cfg(not(windows))]
/// Copies the suite of the memory package and its programs to `dir`.
fn copy_suite(dir: &Path) {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/perry-native/test");
    std::fs::create_dir_all(dir.join("programs")).expect("a directory");
    for folder in ["", "programs"] {
        for file in std::fs::read_dir(tests.join(folder)).expect("the suite") {
            let file = file.expect("a file");
            if file.path().is_file() {
                let target = dir.join(folder).join(file.file_name());
                std::fs::copy(file.path(), target).expect("copy a test");
            }
        }
    }
}

#[cfg(not(windows))]
fn suite_passes(flags: &[&str]) {
    let dir = tempfile::tempdir().expect("a directory");
    copy_suite(dir.path());
    let compiled = compile_with(dir.path(), &[("main.ts", "import \"./suite.ts\"\n")], flags);
    assert!(compiled.status.success(), "{compiled:?}");
    // The suite makes its file where it runs.
    let ran = Command::new(dir.path().join("main_bin"))
        .current_dir(dir.path())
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

// It calls `pread`, `fsync` and others that the C library of Windows lacks.
#[cfg(not(windows))]
#[test]
fn the_suite_of_the_memory_package_passes() {
    suite_passes(&[]);
}

// `--native-debug` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn the_suite_of_the_memory_package_passes_in_a_debug_build() {
    suite_passes(&["--native-debug"]);
}

/// A missing argument is `undefined`, and one too many is evaluated and
/// dropped, as for every function.
#[test]
fn a_native_function_called_with_another_number_of_arguments() {
    let native = format!(
        "{HEADER}export function add(a: u32, b: u32): u32 {{ return a + b }}
        export function none(): u32 {{ return 7 }}"
    );
    let output = run(&[
        ("native.ts", &native),
        (
            "main.ts",
            r#"// @ts-nocheck
import { add, none } from "./native.ts"
const log = []
const note = (x) => (log.push(String(x)), x)
const calls = [
  () => add(1, 2), () => add(1), () => add(), () => add(note(1), note(2), note(3)), () => none(note(8)),
  () => add(...[4, 5]), () => add(note(9), note("x"), note(10)),
]
for (const call of calls) {
  try { console.log("gave", call()) } catch (e) { console.log(e.name) }
}
console.log(log.join())
"#,
        ),
    ]);
    let expected = "gave 3\nTypeError\nTypeError\ngave 3\ngave 7\ngave 9\nTypeError\n";
    assert_eq!(output, format!("{expected}1,2,3,8,9,x,10\n"));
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
console.log(maybe(null), maybe(a), maybe(new Uint8Array(0)), maybe(Buffer.from("abc")), maybe(Buffer.from("abcde").subarray(1, 3)))
class Mine extends Uint8Array {}
console.log(bytes(new Mine([7, 8])), bytes(new Uint8Array(new SharedArrayBuffer(2))))
const gone = new Uint8Array([1, 2]); gone.buffer.transfer()
console.log(maybe(gone), bytes(gone))
const elastic = new ArrayBuffer(8, { maxByteLength: 16 })
const [tracking, fixed] = [new Uint8Array(elastic), new Uint8Array(elastic, 4, 4)]
for (const size of [12, 4]) { elastic.resize(size); console.log(maybe(tracking), maybe(fixed)) }
const any = (x: unknown) => x as never
for (const wrong of [new Uint32Array(1), new Uint8ClampedArray(1), new DataView(buffer), buffer, [1], null, undefined, 5, "a"]) {
  try { console.log(bytes(any(wrong))) } catch (error) { console.log((error as Error).name) }
}
"#,
        ),
    ]);
    let expected = "256 5 0 294\n0,4294967295,4294967295,4294967295,0,0\n33\n21\n\
        3 0.5,0.25,1.5\n-1294927353 -56 -25536 65535 -1294967296\n\
        9223372036854775823n 9223372036854775823n 9223372036854775807n\n99 4 0 3 2\n\
        15 0\n0 0\n12 4\n4 0\n";
    assert_eq!(output, format!("{expected}{}", "TypeError\n".repeat(9)));
}

#[test]
fn a_position_of_an_array_method_does_what_it_says_once_and_in_order() {
    let native = r#""use native"
import { type u32 } from "@perryts/native"
const ZERO: u32 = 0
export function fill(a: Uint8Array, b: Uint8Array): number {
  a.fill((b[0] = 9), ((b[1] = b[0]) & 0), (b[2] = b[1] + 1) & 0)
  a.fill(1, (b[3] = ZERO), 2)
  a.fill(2, 6, (b[4]++ & 0) + 8)
  return b[0] * 100 + b[1] * 10 + b[2]
}
export function subarray(a: Uint8Array, b: Uint8Array): number {
  const part = a.subarray((b[0] = 0), ((b[1] = b[0] + 2) & 0) + 3)
  let sum = a.subarray(((b[2] = 0) | 0), 6).length + part.length
  for (const x of a.subarray((b[3]++ & 0), (b[4] = 0))) sum += x
  return sum
}
export function copyWithin(a: Uint8Array, b: Uint8Array): number {
  a.copyWithin((b[0] = 0), ((b[1] = b[0] + 5) & 0) + 6, (b[2] = b[1] + 1) & 0)
  a.copyWithin((b[3]++ & 0), 7)
  a.copyWithin(2, (b[4] = ZERO), 1)
  return a[0] * 100 + a[2]
}
export function plain(a: Uint8Array): number {
  a.fill(3, 0); a.fill(4, 0, 2); a.copyWithin(0, 6); a.copyWithin(4, 0, 1)
  return a.subarray(0).length + a.subarray(0, 3).length
}
"#;
    let main = r#"import { fill, subarray, copyWithin, plain } from "./native.ts"
const all: [string, (a: Uint8Array, b: Uint8Array) => number][] = [["fill", fill], ["subarray", subarray], ["copyWithin", copyWithin]]
for (const [name, f] of all) {
  const a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]), b = new Uint8Array([7, 7, 7, 7, 7])
  console.log(name, f(a, b), a.join(), b.join())
}
const a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8])
console.log(plain(a), a.join())
"#;
    let output = run(&[("native.ts", native), ("main.ts", main)]);
    let expected = "fill 1000 1,1,3,4,5,6,2,2 9,9,10,0,8\n\
        subarray 9 1,2,3,4,5,6,7,8 0,2,0,8,0\n\
        copyWithin 808 8,2,8,4,5,6,7,8 0,5,6,8,0\n\
        11 3,3,3,3,3,3,3,3\n";
    assert_eq!(output, expected);
}

const CHECKSUM: &str = "\"use native\"
import { alloc, crc32c, free, u8, type u32 } from \"@perryts/native\"
export function f(from: u32, to: u32): u32 {
  const bytes = alloc(u8, 9)
  for (let i = 0; i < 9; i++) bytes[i] = 49 + i
  if (from === 4) free(bytes)
  const crc = crc32c(0, bytes, from, to)
  if (from !== 4) free(bytes)
  return crc
}
";
const CHECKSUM_MAIN: &str = "import { f } from \"./native.ts\"
const [from, to] = process.argv.slice(2)
console.log(f(Number(from), Number(to)).toString(16))
";

// `--native-debug` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn a_debug_build_names_the_line_of_a_checksum_outside_of_an_array() {
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("native.ts", CHECKSUM), ("main.ts", CHECKSUM_MAIN)];
    let compiled = compile_with(dir.path(), &files, &["--native-debug"]);
    assert!(compiled.status.success(), "{compiled:?}");
    let run = |from: &str, to: &str| {
        let ran = Command::new(dir.path().join("main_bin"))
            .args([from, to])
            .output()
            .expect("run the program");
        let output = String::from_utf8_lossy(&ran.stdout).into_owned();
        (output, String::from_utf8_lossy(&ran.stderr).into_owned())
    };
    assert_eq!(run("0", "9"), ("e3069283\n".to_string(), String::new()));
    assert_eq!(run("9", "9"), ("0\n".to_string(), String::new()));
    for (from, to, message) in [
        ("0", "10", "index 10 is outside of an array with length 9"),
        ("5", "3", "-2 does not fit `u32`"),
        ("4", "9", "used after it was freed"),
    ] {
        let (output, errors) = run(from, to);
        assert_eq!(output, "", "{from} {to}: {errors}");
        assert!(errors.contains(message), "{from} {to}: {errors}");
        assert!(errors.contains("native.ts:7:"), "{from} {to}: {errors}");
    }
}

#[test]
fn a_checksum_is_the_same_on_every_processor() {
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("native.ts", CHECKSUM), ("main.ts", CHECKSUM_MAIN)];
    // Apple's processors all have the instruction.
    let levels: &[&str] = match cfg!(target_arch = "x86_64") {
        true => &["x86-64", "x86-64-v2", "x86-64-v3"],
        false => &["native"],
    };
    for level in levels {
        let compiled = compile_with(dir.path(), &files, &["--march", level]);
        assert!(compiled.status.success(), "{level}: {compiled:?}");
        let ran = Command::new(dir.path().join("main_bin"))
            .args(["0", "9"])
            .output()
            .expect("run the program");
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            "e3069283\n",
            "{level}"
        );
    }
}

// `--native-sanitize` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn the_address_sanitizer_sees_what_a_checksum_reads() {
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("native.ts", CHECKSUM), ("main.ts", CHECKSUM_MAIN)];
    if compile_watched(dir.path(), &files, "address").is_none() {
        return;
    }
    let program = dir.path().join("main_bin");
    let clean = run_watched(&program, &["0", "9"]);
    assert_eq!(clean, (true, "e3069283\n".to_string(), String::new()));
    for (from, to, report) in [
        ("0", "17", "AddressSanitizer: heap-buffer-overflow"),
        ("4", "9", "AddressSanitizer: heap-use-after-free"),
    ] {
        let (succeeded, _, errors) = run_watched(&program, &[from, to]);
        assert!(!succeeded && errors.contains(report), "{errors}");
    }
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

// `--native-debug` is refused on Windows.
#[cfg(not(windows))]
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
fn atomics_work_on_the_integers_of_an_array() {
    let native = r#""use native"
import { alloc, u32, type u64, type i64 } from "@perryts/native"
export function load(a: Int16Array, i: u32): number { return Atomics.load(a, i) }
export function store(a: Uint8Array, i: u32, x: number): number { return Atomics.store(a, i, x) }
export function add(a: Uint32Array, i: u32, x: number): number { return Atomics.add(a, i, x) }
export function sub(a: Int32Array, i: u32, x: number): number { return Atomics.sub(a, i, x) }
export function and(a: Uint16Array, i: u32, x: number): number { return Atomics.and(a, i, x) }
export function or(a: Int8Array, i: u32, x: number): number { return Atomics.or(a, i, x) }
export function xor(a: Uint32Array, i: u32, x: number): number { return Atomics.xor(a, i, x) }
export function exchange(a: Int32Array, i: u32, x: number): number { return Atomics.exchange(a, i, x) }
export function compareExchange(a: Uint8Array, i: u32, x: number, y: number): number {
  return Atomics.compareExchange(a, i, x, y)
}
export function wideLoad(a: BigInt64Array, i: u32): i64 { return Atomics.load(a, i) }
export function wideStore(a: BigInt64Array, i: u32, x: i64): i64 { return Atomics.store(a, i, x) }
export function wideAdd(a: BigUint64Array, i: u32, x: u64): u64 { return Atomics.add(a, i, x) }
export function wideSub(a: BigInt64Array, i: u32, x: i64): i64 { return Atomics.sub(a, i, x) }
export function wideAnd(a: BigUint64Array, i: u32, x: u64): u64 { return Atomics.and(a, i, x) }
export function wideOr(a: BigInt64Array, i: u32, x: i64): i64 { return Atomics.or(a, i, x) }
export function wideXor(a: BigUint64Array, i: u32, x: u64): u64 { return Atomics.xor(a, i, x) }
export function wideExchange(a: BigInt64Array, i: u32, x: i64): i64 { return Atomics.exchange(a, i, x) }
export function wideCompareExchange(a: BigUint64Array, i: u32, x: u64, y: u64): u64 {
  return Atomics.compareExchange(a, i, x, y)
}
export function reserve(a: Uint32Array, n: u32): number {
  let sum = 0
  for (let i = 0; i < n; i++) sum += Atomics.add(a, 0, 2)
  Atomics.sub(a, 1, n); Atomics.store(a, 2, sum); Atomics.exchange(a, 3, Atomics.load(a, 2) + 1)
  return sum
}
export function owned(n: u32): number {
  using a = alloc(u32, n)
  for (let i = 0; i < n; i++) Atomics.store(a, i, i * 3)
  let sum = 0
  for (let i = 0; i < n; i++) sum += Atomics.compareExchange(a, i, i * 3, 1) + a[i]
  return sum
}
"#;
    let main = r#"import { load, store, add, sub, and, or, xor, exchange, compareExchange, reserve, owned } from "./native.ts"
import { wideLoad, wideStore, wideAdd, wideSub, wideAnd, wideOr, wideXor, wideExchange, wideCompareExchange } from "./native.ts"
const i16 = new Int16Array([-5, 7])
console.log(load(i16, 0), load(i16.subarray(1), 0))
const u8 = new Uint8Array(5)
console.log(store(u8, 0, 300), store(u8, 1, -1.5), store(u8, 2, NaN), Object.is(store(u8, 3, -0.5), 0), store(u8, 4, Infinity), u8.join())
const u32 = new Uint32Array([4294967295, 6])
console.log(add(u32, 0, 2), add(u32, 0, -3), add(u32, 1, 2 ** 32 + 1.9), u32.join())
const i32 = new Int32Array([-2147483648, 5])
console.log(sub(i32, 0, 1), sub(i32, 0, -1), sub(i32, 1, 7), i32.join())
const u16 = new Uint16Array([0xffff, 0x0f0f])
console.log(and(u16, 0, 0x1234), and(u16, 0, -1), and(u16, 1, 0x100ff), u16.join())
const i8 = new Int8Array([1, -128])
console.log(or(i8, 0, 0x80), or(i8, 0, 2), or(i8, 1, 0x17f), i8.join())
console.log(xor(u32, 0, 0xffffffff), xor(u32, 0, 1), xor(u32, 1, -1), u32.join())
console.log(exchange(i32, 0, 3000000000), exchange(i32, 0, 1), exchange(i32, 1, -0), i32.join())
console.log(compareExchange(u8, 0, 44, 7), compareExchange(u8, 0, 300, 8), compareExchange(u8, 0, 7, 513), compareExchange(u8, 1, -1, 2), u8.join())
const u64 = new BigUint64Array([2n ** 64n - 1n, 5n]), i64 = new BigInt64Array([-(2n ** 63n), 9n])
console.log(wideLoad(i64, 0), wideStore(i64, 1, -4n), wideLoad(i64, 1))
console.log(wideAdd(u64, 0, 3n), wideAdd(u64, 0, 2n ** 64n - 1n), wideAdd(u64, 1, 1n), u64.join())
console.log(wideSub(i64, 0, 1n), wideSub(i64, 0, -1n), wideSub(i64, 1, 6n), i64.join())
console.log(wideAnd(u64, 0, 2n ** 63n + 1n), wideAnd(u64, 1, 4n), u64.join())
console.log(wideOr(i64, 0, 1n), wideOr(i64, 1, 2n ** 62n), i64.join())
console.log(wideXor(u64, 0, 2n ** 64n - 1n), wideXor(u64, 1, 4n), u64.join())
console.log(wideExchange(i64, 0, 2n ** 63n - 1n), wideExchange(i64, 0, 0n), i64.join())
console.log(wideCompareExchange(u64, 0, 1n, 2n), wideCompareExchange(u64, 0, 2n ** 64n - 2n, 2n), wideCompareExchange(u64, 1, 0n, 2n ** 63n), u64.join())
const slots = new Uint32Array([4294967290, 3, 0, 0])
console.log(reserve(slots, 5), slots.join(), owned(6))
const shared = new Uint32Array(new SharedArrayBuffer(16))
console.log(reserve(shared.subarray(0, 4), 3), add(shared, 1, 1), Atomics.load(shared, 1))
"#;
    let output = run(&[("native.ts", native), ("main.ts", main)]);
    let expected = "-5 7\n\
        300 -1 0 true Infinity 44,255,0,0,0\n\
        4294967295 1 6 4294967294,7\n\
        -2147483648 2147483647 5 -2147483648,-2\n\
        65535 4660 3855 4660,15\n\
        1 -127 -128 -125,-1\n\
        4294967294 1 7 0,4294967288\n\
        -2147483648 -1294967296 -2 1,0\n\
        44 7 7 255 1,2,0,0,0\n\
        -9223372036854775808n -4n -4n\n\
        18446744073709551615n 2n 5n 1,6\n\
        -9223372036854775808n 9223372036854775807n -4n -9223372036854775808,-10\n\
        1n 6n 1,4\n\
        -9223372036854775808n -10n -9223372036854775807,-10\n\
        1n 4n 18446744073709551614,0\n\
        -9223372036854775807n 9223372036854775807n 0,-10\n\
        18446744073709551614n 18446744073709551614n 0n 2,9223372036854775808\n\
        12884901878 4,4294967294,4294967286,4294967287 51\n\
        6 4294967293 4294967294\n";
    assert_eq!(output, expected);
}

// `--native-debug` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn a_debug_build_names_the_line_of_an_atomic_access_outside_of_an_array() {
    let native = "\"use native\"
import { type u32 } from \"@perryts/native\"
export function f(a: Int32Array, n: u32, i: number): number {
  if (n === 0) return Atomics.add(a, i, 1)
  if (n === 1) return Atomics.load(a, i)
  if (n === 2) { Atomics.store(a, i, 5); return 0 }
  if (n === 3) return Atomics.compareExchange(a, i, 0, 1)
  return Atomics.exchange(a, 3, 7) + Atomics.sub(a, 3, 1)
}
";
    let main = "import { f } from \"./native.ts\"\n\
        console.log(f(new Int32Array(4), Number(process.argv[2]), Number(process.argv[3])))\n";
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("native.ts", native), ("main.ts", main)];
    let compiled = compile_with(dir.path(), &files, &["--native-debug"]);
    assert!(compiled.status.success(), "{compiled:?}");
    let run = |case: &str, index: &str| {
        let ran = Command::new(dir.path().join("main_bin"))
            .args([case, index])
            .output()
            .expect("run the program");
        let output = String::from_utf8_lossy(&ran.stdout).into_owned();
        let errors = String::from_utf8_lossy(&ran.stderr).into_owned();
        (ran.status.code(), output, errors)
    };
    assert_eq!(run("4", "0"), (Some(0), "7\n".to_string(), String::new()));
    assert_eq!(run("0", "3"), (Some(0), "0\n".to_string(), String::new()));
    for (case, index, line) in [
        ("0", "4", 4),
        ("1", "-1", 5),
        ("2", "4", 6),
        ("3", "1.5", 7),
    ] {
        let (code, output, errors) = run(case, index);
        assert_eq!((code, output.as_str()), (Some(1), ""), "{case}: {errors}");
        let message = format!("index {index} is outside of an array with length 4");
        assert!(errors.contains(&message), "{case}: {errors}");
        assert!(
            errors.contains(&format!("native.ts:{line}:")),
            "{case}: {errors}"
        );
    }
}

/// Native functions that start threads: with a job and an array each, on one
/// counter, from another thread, and on an array of the regular file that
/// calls them.
const THREADS: &str = include_str!("fixtures/native_threads/threads.ts");
const THREADS_MAIN: &str = include_str!("fixtures/native_threads/main.ts");
/// What Node prints for `main.ts`, where the threads run one after another:
/// node --conditions=perry main.ts
const THREADS_EXPECTED: &str = include_str!("fixtures/native_threads/expected.txt");

#[test]
fn threads_give_what_node_gives() {
    let files = [("threads.ts", THREADS), ("main.ts", THREADS_MAIN)];
    assert_eq!(run(&files), THREADS_EXPECTED);
}

// `--native-debug` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn threads_give_what_node_gives_in_a_debug_build() {
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("threads.ts", THREADS), ("main.ts", THREADS_MAIN)];
    let compiled = compile_with(dir.path(), &files, &["--native-debug"]);
    assert!(compiled.status.success(), "{compiled:?}");
    let ran = Command::new(dir.path().join("main_bin"))
        .output()
        .expect("run the program");
    // Nothing is reported, and nothing was left behind.
    assert_eq!(String::from_utf8_lossy(&ran.stderr), "");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), THREADS_EXPECTED);
    assert!(ran.status.success(), "{ran:?}");
}

// `--native-debug` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn a_debug_build_names_the_line_of_a_mistake_with_threads() {
    // The order is forced: a thread starts when the one before has been
    // joined, so every run reports the same lines.
    let native = "\"use native\"
import { alloc, free, join, thread, type Thread, u32 } from \"@perryts/native\"
class Item { x: u32 = 1 }
class Job { item: Item | null = null; values: Uint32Array | null = null; at: u32 = 0; worker: Thread | null = null }
function release(job: Job): void { const item = job.item; if (item !== null) free(item) }
function read(job: Job): void { const item = job.item; if (item !== null) job.at = item.x }
function store(job: Job): void { const values = job.values; if (values !== null) values[job.at] = 7 }
function make(job: Job): void { job.item = new Item() }
function wait(job: Job): void { const worker = job.worker; if (worker !== null) join(worker) }
function nothing(job: Job): void {}
export function f(n: u32): u32 {
  const job = new Job()
  const item = new Item()
  job.item = item
  if (n === 1) { join(thread(release, job)); join(thread(read, job)) }
  if (n === 2) { join(thread(release, job)); join(thread(release, job)) }
  if (n === 3) { job.values = alloc(u32, 4); job.at = 4; join(thread(store, job)) }
  if (n === 4) { job.worker = thread(nothing, job); return n }
  if (n === 5) { const t = thread(nothing, job); join(t); join(t) }
  if (n === 6) { join(thread(make, job)) }
  if (n === 7) { const t = thread(nothing, job); job.worker = t; join(thread(wait, job)); join(t) }
  if (n === 8) { join(job.worker!) }
  free(item)
  free(job)
  return n
}
";
    let main = "import { f } from \"./native.ts\"\nconsole.log(f(Number(process.argv[2])))\n";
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
    let lines = |errors: &str| -> Vec<u32> {
        errors
            .split("native.ts:")
            .skip(1)
            .filter_map(|rest| rest.split(':').next()?.parse().ok())
            .collect()
    };
    for _ in 0..20 {
        assert_eq!(run("0"), (Some(0), "0\n".to_string(), String::new()));
        // What a thread made and nobody freed.
        let (code, output, errors) = run("6");
        assert_eq!((code, output.as_str()), (Some(0), "6\n"), "{errors}");
        assert!(errors.starts_with("Leak: 4 bytes"), "{errors}");
        assert_eq!(lines(&errors), [8], "{errors}");
        // A thread nobody waited for, and the two objects that were left.
        let (code, output, errors) = run("4");
        assert_eq!((code, output.as_str()), (Some(0), "4\n"), "{errors}");
        let threads = "Leak: threads were started and never joined (threads: 1)\n    started at native.ts:18:";
        assert!(errors.contains(threads), "{errors}");
        assert_eq!(errors.matches("Leak: ").count(), 3, "{errors}");
        assert_eq!(lines(&errors), [12, 13, 18], "{errors}");
        for (case, message, named) in [
            // The use, where the memory was made, where it was freed.
            ("1", "used after it was freed", &[6, 13, 5][..]),
            ("2", "freed twice", &[5, 13, 5]),
            ("3", "index 4 is outside of an array with length 4", &[7]),
            // The second `join`, where the thread started, the first `join`.
            ("5", "this thread is joined twice", &[19, 19, 19]),
            ("7", "this thread is joined twice", &[21, 21, 9]),
            ("8", "`null` is joined as a thread", &[22]),
        ] {
            let (code, output, errors) = run(case);
            assert_eq!((code, output.as_str()), (Some(1), ""), "{case}: {errors}");
            assert!(errors.contains(message), "{case}: {errors}");
            assert_eq!(errors.matches("Error: ").count(), 1, "{case}: {errors}");
            assert_eq!(lines(&errors), named, "{case}: {errors}");
        }
    }
}

#[cfg(not(windows))]
/// Compiles with `--native-sanitize`; `None` where no clang with the library
/// of the sanitizer links programs, which the compiler says.
fn compile_watched(dir: &Path, files: &[(&str, &str)], sanitizer: &str) -> Option<()> {
    let compiled = compile_with(dir, files, &["--native-sanitize", sanitizer]);
    let errors = String::from_utf8_lossy(&compiled.stderr);
    if errors.contains("needs clang and its sanitizer libraries") {
        eprintln!("skipped: {errors}");
        return None;
    }
    assert!(compiled.status.success(), "{compiled:?}");
    Some(())
}

#[cfg(not(windows))]
/// Runs a program built with a sanitizer. Only native code is watched, so what
/// the runtime still holds when the program ends is no finding.
fn run_watched(program: &Path, arguments: &[&str]) -> (bool, String, String) {
    let ran = Command::new(program)
        .args(arguments)
        .env("ASAN_OPTIONS", "detect_leaks=0")
        .env_remove("TSAN_OPTIONS")
        .output()
        .expect("run the program");
    let output = String::from_utf8_lossy(&ran.stdout).into_owned();
    let errors = String::from_utf8_lossy(&ran.stderr).into_owned();
    (ran.status.success(), output, errors)
}

#[cfg(not(windows))]
/// Mistakes that two threads make together, and the same work without them.
const MISTAKES: &str = "\"use native\"
import { alloc, free, join, thread, u32 } from \"@perryts/native\"
class Item { x: u32 = 1 }
class Job { item: Item | null = null; values: Uint32Array | null = null; at: u32 = 3; count: u32 = 0; times: u32 = 1000 }
function count(job: Job): void { for (let i = 0; i < job.times; i++) job.count = job.count + 1 }
function countSafely(job: Job): void { const values = job.values; if (values !== null) { for (let i = 0; i < job.times; i++) Atomics.add(values, 0, 1) } }
function release(job: Job): void { const item = job.item; if (item !== null) free(item) }
function read(job: Job): void { const item = job.item; if (item !== null) job.count = job.count + item.x }
function store(job: Job): void { const values = job.values; if (values !== null) values[job.at] = 7 }
export function f(n: u32): u32 {
  const job = new Job()
  const item = new Item()
  const values = alloc(u32, 4)
  job.item = item
  job.values = values
  if (n === 1) { const a = thread(count, job); const b = thread(count, job); join(a); join(b) }
  if (n === 2) { join(thread(release, job)); join(thread(read, job)); return n }
  if (n === 3) { join(thread(release, job)); join(thread(release, job)); return n }
  if (n === 4) job.at = 4
  const a = thread(countSafely, job)
  const b = thread(countSafely, job)
  join(a)
  join(b)
  join(thread(read, job))
  join(thread(store, job))
  const total = values[0] + values[3] + job.count
  join(thread(release, job))
  free(values)
  free(job)
  return total
}
";

#[cfg(not(windows))]
/// `f(n)` of [`MISTAKES`], built with `sanitizer`: 20 runs without a mistake
/// report nothing, and 20 runs of each case report what the case names, in the
/// function that makes the mistake.
fn a_sanitizer_reports(sanitizer: &str, cases: &[(&str, &str, &str)]) {
    let main = "import { f } from \"./native.ts\"\nconsole.log(f(Number(process.argv[2])))\n";
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("native.ts", MISTAKES), ("main.ts", main)];
    if compile_watched(dir.path(), &files, sanitizer).is_none() {
        return;
    }
    let program = dir.path().join("main_bin");
    for _ in 0..20 {
        let clean = run_watched(&program, &["0"]);
        assert_eq!(clean, (true, "2008\n".to_string(), String::new()));
        for (case, report, function) in cases {
            let (succeeded, _, errors) = run_watched(&program, &[case]);
            assert!(!succeeded, "{case}: {errors}");
            assert!(errors.contains(report), "{case}: {errors}");
            // A report names functions where the system has a symbolizer for
            // it, and addresses where it has none.
            if errors.contains("perry_native_") {
                assert!(errors.contains(function), "{case}: {errors}");
            }
        }
    }
}

// `--native-sanitize` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn the_thread_sanitizer_reports_two_threads_on_one_field() {
    a_sanitizer_reports(
        "thread",
        &[("1", "ThreadSanitizer: data race", "native_ts__count")],
    );
}

// `--native-sanitize` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn the_address_sanitizer_reports_memory_that_is_not_the_programs() {
    a_sanitizer_reports(
        "address",
        &[
            (
                "2",
                "AddressSanitizer: heap-use-after-free",
                "native_ts__read",
            ),
            (
                "3",
                "AddressSanitizer: attempting double-free",
                "native_ts__release",
            ),
            (
                "4",
                "AddressSanitizer: heap-buffer-overflow",
                "native_ts__store",
            ),
        ],
    );
}

// `--native-sanitize` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn a_sanitizer_finds_nothing_in_programs_that_are_right() {
    for sanitizer in ["thread", "address"] {
        // Threads, in a program of a regular and a native file.
        let dir = tempfile::tempdir().expect("a directory");
        let files = [("threads.ts", THREADS), ("main.ts", THREADS_MAIN)];
        if compile_watched(dir.path(), &files, sanitizer).is_none() {
            return;
        }
        let ran = run_watched(&dir.path().join("main_bin"), &[]);
        assert_eq!(ran, (true, THREADS_EXPECTED.to_string(), String::new()));
        // The suite of the memory package.
        let dir = tempfile::tempdir().expect("a directory");
        copy_suite(dir.path());
        let files = [("main.ts", "import \"./suite.ts\"\n")];
        compile_watched(dir.path(), &files, sanitizer).expect("the same compiler");
        let (succeeded, output, errors) = run_watched(&dir.path().join("main_bin"), &[]);
        assert!(succeeded, "{sanitizer}: {output}{errors}");
        assert!(output.contains(" passed, 0 failed"), "{output}");
        assert_eq!(errors, "", "{sanitizer}");
    }
}

// `--native-sanitize` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn a_sanitizer_is_for_programs_of_this_system() {
    let dir = tempfile::tempdir().expect("a directory");
    let native = "\"use native\"\nexport function half(n: number): number { return n / 2 }\n";
    let files = [
        (
            "main.ts",
            "import { half } from \"./half.ts\"\nconsole.log(half(9))\n",
        ),
        ("half.ts", native),
    ];
    for (flags, reason) in [
        (
            &["--native-sanitize", "thread", "--native-debug"][..],
            "--native-sanitize thread cannot be combined with --native-debug",
        ),
        (
            &["--native-sanitize", "address", "--target", "linux-aarch64"],
            "--native-sanitize address builds a program for this system only",
        ),
        (
            &["--native-sanitize", "address", "--target", "windows"],
            "--native-sanitize address is not available for Windows yet",
        ),
        (
            &["--native-sanitize", "thread", "--output-type", "cdylib"],
            "--native-sanitize thread is for programs",
        ),
        (
            &["--native-sanitize", "thread", "--output-type", "cstaticlib"],
            "--native-sanitize thread is for programs",
        ),
    ] {
        let compiled = compile_with(dir.path(), &files, flags);
        let output = String::from_utf8_lossy(&compiled.stderr);
        assert!(!compiled.status.success(), "{flags:?}: {output}");
        assert!(output.contains(reason), "{flags:?}: {output}");
    }
    // Any other name is no sanitizer.
    let compiled = compile_with(dir.path(), &files, &["--native-sanitize", "memory"]);
    assert!(!compiled.status.success(), "{compiled:?}");
}

#[test]
fn a_thread_starts_in_no_regular_function() {
    let native = "\"use native\"
import { join, thread } from \"@perryts/native\"
import { note } from \"./regular.ts\"
class Job { n: number = 0 }
export function f(n: number): number {
  const job = new Job()
  join(thread(note, job))
  return job.n + n
}
";
    let message = refusal(&[
        ("regular.ts", "export function note(job: object): void {}"),
        ("native.ts", native),
        (
            "main.ts",
            "import { f } from \"./native.ts\"\nconsole.log(f(1))",
        ),
    ]);
    assert!(
        message.contains("`note` is not a function of a native file, so no thread can start in it"),
        "{message}"
    );
    assert!(message.contains("native.ts:7"), "{message}");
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

#[test]
fn threads_compile_for_another_system() {
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("threads.ts", THREADS), ("main.ts", THREADS_MAIN)];
    for target in ["linux-aarch64", "windows-x86_64", "windows-aarch64"] {
        let compiled = compile_with(dir.path(), &files, &["--target", target, "--no-link"]);
        let output = String::from_utf8_lossy(&compiled.stderr);
        assert!(compiled.status.success(), "{target}: {output}");
    }
}

/// LLVM makes a call of `strlen` or `wcslen` out of a loop that looks for the
/// first 0. The numbers before it have bytes and halves that are 0, so a
/// function for numbers of another width would stop too early.
#[test]
fn a_loop_to_the_first_zero_counts_numbers_of_every_width() {
    let kinds = [
        ("Uint8Array", "u8", "1"),
        ("Int8Array", "i8", "-128"),
        ("Uint16Array", "u16", "0x100"),
        ("Int16Array", "i16", "-0x8000"),
        ("Uint32Array", "u32", "0x10000"),
        ("Int32Array", "i32", "0x1000000"),
    ];
    let mut native = "\"use native\"
import { alloc, free, i8, i16, i32, u8, u16, u32 } from \"@perryts/native\"
"
    .to_string();
    let mut main = String::new();
    for (array, ty, value) in kinds {
        native += &format!(
            "export function from_{ty}(a: {array}, at: u32): u32 {{
               let n: u32 = at
               while (a[n] !== 0) n++
               return n - at
             }}
             export function own_{ty}(length: u32): u32 {{
               const a = alloc({ty}, length + 1)
               for (let i = 0; i < length; i++) a[i] = {value}
               a[length] = 0
               let n: u32 = 0
               while (a[n] !== 0) n++
               free(a)
               return n
             }}\n"
        );
        main += &format!(
            "import {{ from_{ty}, own_{ty} }} from \"./native.ts\"
             {{
               const a = new {array}(100).fill({value}, 0, 67)
               a[90] = 1
               console.log(from_{ty}(a, 0), from_{ty}(a, 1), from_{ty}(a, 67), own_{ty}(0), own_{ty}(1000))
             }}\n"
        );
    }
    let output = run(&[("native.ts", &native), ("main.ts", &main)]);
    assert_eq!(output, "67 66 0 0 1000\n".repeat(kinds.len()));
}

#[cfg(not(windows))]
const FILES: &str = include_str!("../../../packages/perry-native/test/programs/files.ts");
#[cfg(not(windows))]
const FILES_MAIN: &str = include_str!("fixtures/native_c/main.ts");
#[cfg(not(windows))]
/// What Node prints for `main.ts`, where the functions work on `node:fs`:
/// node --conditions=perry main.ts <folder>
const FILES_EXPECTED: &str = include_str!("fixtures/native_c/expected.txt");
#[cfg(not(windows))]
const FILES_IN_C: &str = include_str!("fixtures/native_c/files.c");

#[cfg(not(windows))]
/// Runs a program with a new folder for its file, which it leaves empty.
fn run_in_scratch(dir: &Path, program: &str) -> Output {
    let scratch = dir.join("scratch");
    std::fs::create_dir_all(&scratch).expect("a folder for the file");
    let ran = Command::new(dir.join(program))
        .arg(&scratch)
        .output()
        .expect("run the program");
    let left = std::fs::read_dir(&scratch).expect("the folder").count();
    assert_eq!(left, 0, "{ran:?}");
    ran
}

// The functions of `@perryts/native/c` are those of POSIX.
#[cfg(not(windows))]
#[test]
fn c_functions_give_what_node_and_c_give() {
    let files = [("files.ts", FILES), ("main.ts", FILES_MAIN)];
    for flags in [&[][..], &["--native-debug"]] {
        let dir = tempfile::tempdir().expect("a directory");
        let compiled = compile_with(dir.path(), &files, flags);
        assert!(compiled.status.success(), "{flags:?}: {compiled:?}");
        let ran = run_in_scratch(dir.path(), "main_bin");
        assert_eq!(String::from_utf8_lossy(&ran.stderr), "", "{flags:?}");
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            FILES_EXPECTED,
            "{flags:?}"
        );
        assert!(ran.status.success(), "{flags:?}: {ran:?}");
    }
    // The same program in C.
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("skipped: there is no `cc` here");
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(dir.path().join("files.c"), FILES_IN_C).expect("write the C program");
    let built = Command::new("cc")
        .current_dir(dir.path())
        .args(["-O1", "files.c", "-o", "files_c"])
        .output()
        .expect("run cc");
    assert!(built.status.success(), "{built:?}");
    let ran = run_in_scratch(dir.path(), "files_c");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), FILES_EXPECTED);
}

#[test]
fn a_c_function_nothing_defines_is_named_with_its_declaration() {
    let native = "\"use native\"
import { type i32, type i64, type u64 } from \"@perryts/native\"
declare function pwritee(fd: i32, bytes: Uint8Array, n: u64, at: i64): i64
export function f(bytes: Uint8Array): i64 { return pwritee(1, bytes, 0n, 0n) }
";
    let main = "import { f } from \"./native.ts\"\nconsole.log(f(new Uint8Array(1)))\n";
    let message = refusal(&[("native.ts", native), ("main.ts", main)]);
    assert!(
        message.contains("`pwritee` is declared as a C function at ")
            && message.contains("native.ts:3:1, and no library"),
        "{message}"
    );
}

#[test]
fn a_declared_c_function_takes_numbers_and_addresses_only() {
    let main = "import { g } from \"./native.ts\"\nconsole.log(g())\n";
    for (declaration, needle) in [
        (
            "declare function puts(text: string): i32",
            "takes and returns no string",
        ),
        (
            "declare function atexit(run: () => void): i32",
            "takes and returns no function",
        ),
        (
            "declare function mktime(time: Date): i64",
            "`Date` is not a type a native file declares or imports",
        ),
    ] {
        let native = format!(
            "\"use native\"\nimport {{ type i32, type i64 }} from \"@perryts/native\"\n\
             {declaration}\nexport function g(): i32 {{ return 1 }}\n"
        );
        let message = refusal(&[("native.ts", &native), ("main.ts", main)]);
        assert!(message.contains(needle), "{declaration}: {message}");
        assert!(message.contains("native.ts:3:"), "{declaration}: {message}");
    }
}

// `--native-debug` is refused on Windows.
#[cfg(not(windows))]
#[test]
fn a_debug_build_checks_what_a_c_function_gets() {
    let native = "\"use native\"
import { alloc, free, type i32, type u32, type u64, u8 } from \"@perryts/native\"
import { close, creat, pwrite, unlink } from \"@perryts/native/c\"
class Item { x: u32 = 1 }
declare function memcmp(a: Item, b: Item | null, n: u64): i32
export function f(n: u32, path: Uint8Array): number {
  const bytes = alloc(u8, 4)
  const item = new Item()
  if (n === 1) free(bytes)
  if (n === 2) free(item)
  const fd = creat(path, 0o644)
  const wrote = pwrite(fd, bytes, 4n, 0n)
  const same = memcmp(item, item, 4n)
  close(fd)
  unlink(path)
  if (n !== 1) free(bytes)
  if (n !== 2) free(item)
  return Number(wrote) + same
}
";
    let main = "import { f } from \"./native.ts\"
const name = process.argv[3] + \"/scratch.bin\"
const path = new Uint8Array(name.length + 1)
for (let i = 0; i < name.length; i++) path[i] = name.charCodeAt(i)
console.log(f(Number(process.argv[2]), path))
";
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("native.ts", native), ("main.ts", main)];
    let compiled = compile_with(dir.path(), &files, &["--native-debug"]);
    assert!(compiled.status.success(), "{compiled:?}");
    let run = |case: &str| {
        let ran = Command::new(dir.path().join("main_bin"))
            .arg(case)
            .arg(dir.path())
            .output()
            .expect("run the program");
        let output = String::from_utf8_lossy(&ran.stdout).into_owned();
        let errors = String::from_utf8_lossy(&ran.stderr).into_owned();
        (ran.status.code(), output, errors)
    };
    assert_eq!(run("0"), (Some(0), "4\n".to_string(), String::new()));
    for (case, lines) in [("1", [12, 7, 9]), ("2", [13, 8, 10])] {
        let (code, output, errors) = run(case);
        assert_eq!((code, output.as_str()), (Some(1), ""), "{case}: {errors}");
        assert!(
            errors.contains("used after it was freed"),
            "{case}: {errors}"
        );
        let named: Vec<u32> = errors
            .split("native.ts:")
            .skip(1)
            .filter_map(|rest| rest.split(':').next()?.parse().ok())
            .collect();
        assert_eq!(named, lines, "{case}: {errors}");
    }
}

#[test]
fn regular_code_does_not_call_a_declared_c_function() {
    let main = "import { close } from \"@perryts/native/c\"\nconsole.log(close(-1))\n";
    let message = refusal(&[("main.ts", main)]);
    assert!(
        message.contains("`close` is a C function that the native file"),
        "{message}"
    );
    assert!(message.contains("only a native file calls it"), "{message}");
}

/// The program for one system, in which each branch calls a function that no
/// library has, except the one of this system.
#[test]
fn a_c_function_of_another_system_is_not_needed() {
    let here = match std::env::consts::OS {
        "macos" => 0,
        "windows" => 3,
        _ => 4,
    };
    let native = format!(
        "\"use native\"
import {{ type i32 }} from \"@perryts/native\"
declare const __platform__: number
const HERE = __platform__ === {here}
declare function nothing_has_this_one(): i32
declare function abs(x: i32): i32
export function f(x: i32): i32 {{
  if (!HERE) return nothing_has_this_one()
  if (HERE || nothing_has_this_one() === 1) x--
  return HERE ? abs(x) : nothing_has_this_one()
}}
export function platform(): i32 {{ return __platform__ }}
"
    );
    let main = "import { f, platform } from \"./native.ts\"
declare const __platform__: number
console.log(f(-6), platform() === __platform__)
";
    for flags in [&[][..], &["--native-debug"]] {
        // `--native-debug` is refused on Windows.
        if cfg!(windows) && !flags.is_empty() {
            continue;
        }
        let dir = tempfile::tempdir().expect("a directory");
        let files = [("native.ts", native.as_str()), ("main.ts", main)];
        let compiled = compile_with(dir.path(), &files, flags);
        assert!(compiled.status.success(), "{flags:?}: {compiled:?}");
        let ran = Command::new(dir.path().join("main_bin"))
            .output()
            .expect("run the program");
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            "7 true\n",
            "{flags:?}"
        );
    }
}

/// The numbers of `@perryts/native/c` are those of the headers of this system.
#[test]
fn the_numbers_of_the_c_module_are_those_of_the_system() {
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("skipped: there is no `cc` here");
        return;
    }
    let names = [
        "O_RDONLY",
        "O_WRONLY",
        "O_RDWR",
        "O_CREAT",
        "O_EXCL",
        "O_TRUNC",
        "O_APPEND",
        "O_CLOEXEC",
        "O_DSYNC",
        "O_SYNC",
        "F_FULLFSYNC",
    ];
    let prints: String = (names.iter())
        .map(|name| format!("printf(\"{name} %d\\n\", {name});\n"))
        .collect();
    let c = format!(
        "#define _GNU_SOURCE\n#include <fcntl.h>\n#include <stdio.h>\n\
         #ifndef F_FULLFSYNC\n#define F_FULLFSYNC -1\n#endif\n\
         int main(void) {{\n{prints}return 0;\n}}\n"
    );
    let reads: String = (names.iter())
        .map(|name| format!("export function read_{name}(): i32 {{ return {name} }}\n"))
        .collect();
    let list = names.join(", ");
    let native = format!(
        "\"use native\"\nimport {{ type i32 }} from \"@perryts/native\"\n\
         import {{ {list} }} from \"@perryts/native/c\"\n{reads}"
    );
    let prints: String = (names.iter())
        .map(|name| format!("console.log(\"{name} \" + read_{name}())\n"))
        .collect();
    let functions = names.map(|name| format!("read_{name}")).join(", ");
    let main = format!("import {{ {functions} }} from \"./native.ts\"\n{prints}");
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile_with(
        dir.path(),
        &[("native.ts", &native), ("main.ts", &main)],
        &[],
    );
    assert!(compiled.status.success(), "{compiled:?}");
    std::fs::write(dir.path().join("flags.c"), c).expect("write the C program");
    let built = Command::new("cc")
        .current_dir(dir.path())
        .args(["flags.c", "-o", "flags_c"])
        .output()
        .expect("run cc");
    assert!(built.status.success(), "{built:?}");
    let run = |name: &str| {
        let ran = Command::new(dir.path().join(name)).output().expect("run");
        String::from_utf8_lossy(&ran.stdout).into_owned()
    };
    let expected = run("flags_c");
    assert_eq!(expected.lines().count(), names.len(), "{expected}");
    assert_eq!(run("main_bin"), expected);
}

/// What regular code computes from the result of a native function. Native
/// code writes the elements of an array it gets, and `await` splits a
/// function where a value has to be right on both sides.
#[test]
fn regular_code_goes_on_after_a_native_call() {
    let native = format!(
        "{HEADER}export class Counter {{ value: u32 = 0 }}
        export function make(): Counter {{ return new Counter() }}
        export function zero(x: u32): u32 {{ return (x - x) >>> 0 }}
        export function big(x: u64): u64 {{ return x + 1n }}
        export function no(x: boolean): boolean {{ return !x }}
        export function add(counter: Counter, by: u32): void {{ counter.value += by }}
        export function read(counter: Counter): u32 {{ return counter.value }}
        export function fill(to: Uint8Array, value: u8): void {{
          for (let i: u32 = 0; i < to.length; i++) to[i] = value
        }}"
    );
    let main = r#"
import { add, big, fill, make, no, read, zero } from "./native.ts"
const tests: [string, () => boolean][] = [
  ["number", () => zero(3) === 0],
  ["bigint", () => big(1n) === 2n],
  ["boolean", () => no(false)],
  ["nothing", () => add(make(), 1) === undefined],
]
const turn = (): Promise<void> => new Promise(done => setImmediate(() => done()))
async function number(): Promise<string> {
  let n = 0
  if (zero(3) === 0) n = 7
  const kept = n
  await turn()
  return `${kept} ${n}`
}
async function bigint(): Promise<string> {
  let n = 0
  if (big(1n) === 2n) n = 7
  const kept = n
  await turn()
  return `${kept} ${n}`
}
async function boolean(): Promise<string> {
  let n = 0
  if (no(false)) n = 7
  const kept = n
  await turn()
  return `${kept} ${n}`
}
async function nothing(): Promise<string> {
  const counter = make()
  let n = 0
  add(counter, 5)
  n = 7
  const kept = n
  await turn()
  return `${kept} ${n} ${read(counter)}`
}
async function array(): Promise<string> {
  const bytes = new Uint8Array(4)
  fill(bytes, 9)
  const first = bytes[0], sum = bytes[1] + bytes[2]
  await turn()
  return `${first} ${sum} ${bytes.join()}`
}
async function promised(): Promise<string> {
  let n = 0
  void Promise.resolve(zero(3)).then(x => { if (x === 0) n = 7 })
  await turn()
  const kept = n
  await turn()
  return `${kept} ${n}`
}
console.log(await number(), await bigint(), await boolean())
console.log(await nothing(), await array(), await promised())
console.log(tests.map(([name, test]) => `${name} ${test()}`).join())
"#;
    let expected = "7 7 7 7 7 7\n7 7 5 9 18 9,9,9,9 7 7\n\
                    number true,bigint true,boolean true,nothing true\n";
    let files = [("native.ts", native.as_str()), ("main.ts", main)];
    assert_eq!(run(&files), expected);
    // Without the signatures the calls are calls of unknown code.
    let dir = tempfile::tempdir().expect("a directory");
    let unknown = [("PERRY_FACTS_NATIVE_EXTERN", "0")];
    let compiled = compile_as(dir.path(), &files, &[], &unknown);
    assert!(compiled.status.success(), "{compiled:?}");
    let ran = Command::new(dir.path().join("main_bin"))
        .output()
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), expected, "{ran:?}");
}
