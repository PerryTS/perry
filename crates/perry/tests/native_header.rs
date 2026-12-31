//! The C header that `--output-type cdylib` writes beside the library. C and
//! C++ programs include it and declare nothing of the library themselves.

// `native_library_windows.rs` has the tests of Windows.
#![cfg(not(windows))]

use std::path::Path;
use std::process::{Command, Output};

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

fn compile(dir: &Path, files: &[(&str, &str)], flags: &[&str]) -> Output {
    for (name, source) in files {
        std::fs::write(dir.join(name), source).expect("write a source file");
    }
    install_memory_package(dir);
    Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args([
            "compile",
            "calc.ts",
            "--output-type",
            "cdylib",
            "--no-cache",
        ])
        .args(flags)
        .output()
        .expect("run perry compile")
}

/// Compiles `calc.ts` to an object file and returns the header beside it.
fn header(dir: &Path, files: &[(&str, &str)], flags: &[&str]) -> String {
    let mut all = vec!["--no-link"];
    all.extend_from_slice(flags);
    let compiled = compile(dir, files, &all);
    assert!(compiled.status.success(), "{compiled:?}");
    std::fs::read_to_string(dir.join("calc.h"))
        .unwrap_or_else(|error| panic!("no calc.h ({error}): {compiled:?}"))
}

fn refused(calc: &str) -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let source = format!("{NATIVE}{calc}");
    let compiled = compile(dir.path(), &[("calc.ts", &source)], &["--no-link"]);
    assert!(!compiled.status.success(), "{calc} compiled");
    assert!(!dir.path().join("calc.h").exists(), "{calc} has a header");
    String::from_utf8_lossy(&compiled.stderr).into_owned()
        + &String::from_utf8_lossy(&compiled.stdout)
}

fn has_tool(name: &str) -> bool {
    let found = Command::new(name).arg("--version").output().is_ok();
    if !found {
        eprintln!("skipped: there is no `{name}` here");
    }
    found
}

/// The C and the C++ compiler, with every warning an error.
const COMPILERS: [(&str, &str, &[&str]); 2] = [
    (
        "cc",
        "c",
        &["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"],
    ),
    ("c++", "cpp", &["-std=c++17", "-Wall", "-Wextra", "-Werror"]),
];

const NATIVE: &str = "\"use native\"
import {
  alloc, arena, free, f64, u32, type Arena, type Structs, type f32, type i8, type i16, type i32,
  type i64, type u8, type u16, type u64,
} from \"@perryts/native\"
";

const CALC: &str = r#"
export const LIMIT = 64
export const RATE: number = 2
export const HALF = 0.5
export const MASK: u64 = 18446744073709551615n
export const LOWEST: i64 = -9223372036854775808n
export const DEBUG = false
export const SCALE: f32 = 1.5

class Point { x: number = 0; y: number = 0; id: u32 = 0 }
class Node { value: i32 = 0; next: Node | null = null }
class Box {
  a: u8 = 1; b: u16 = 2; c: u32 = 3; d: u64 = 4n
  e: i8 = -1; f: i16 = -2; g: i32 = -3; h: i64 = -4n
  i: f32 = 0.5; j: number = 0.25; ok: boolean = true
  first: Node | null = null
  points: Structs<Point>
  numbers: Uint32Array
  weights: Float64Array
  constructor(n: u32) {
    this.points = alloc(Point, n)
    this.numbers = alloc(u32, n)
    this.weights = alloc(f64, n)
  }
  sum(): number {
    return this.a + this.b + this.c + this.e + this.f + this.g + this.i + this.j
  }
}

export function add8(a: u8, b: i8): i32 { return a + b }
export function add16(a: u16, b: i16): i32 { return a + b }
export function mulU64(a: u64, b: u64): u64 { return BigInt.asUintN(64, a * b) }
export function negI64(a: i64): i64 { return BigInt.asIntN(64, -a) }
export function halfF32(x: f32): f32 { return x / 2 }
export function distance(a: number, b: number): number { return Math.sqrt(a * a + b * b) }
export function negate(x: boolean): boolean { return !x }
export function limit(): u32 { return LIMIT }
export function boxNew(n: u32): Box {
  const box = new Box(n)
  for (let i = 0; i < n; i++) {
    box.numbers[i] = i * 3
    box.weights[i] = i / 2
    box.points[i].id = i
  }
  return box
}
export function boxSum(box: Box): number {
  return box.sum() + box.numbers[1] + box.weights[1] + box.points[1].x * box.points[1].y
}
export function boxWide(box: Box): u64 { return box.d }
export function boxLow(box: Box): i64 { return box.h }
export function boxFree(box: Box): void { free(box) }
export function push(head: Node | null, value: i32): Node {
  const node = new Node()
  node.value = value
  node.next = head
  return node
}
export function total(head: Node | null): number {
  return head === null ? 0 : head.value + total(head.next)
}
export function pointsSum(points: Structs<Point>): number {
  let s = 0
  for (let i = 0; i < points.length; i++) {
    s += points[i].x * points[i].y + points[i].id
    points[i].id = i
  }
  return s
}
export function sum(values: Uint32Array): number { let s = 0; for (const x of values) s += x; return s }
export function scale(values: Float64Array, by: number): void {
  for (let i = 0; i < values.length; i++) values[i] = values[i] * by
}
export function maybe(bytes: Uint8Array | null): u32 { return bytes === null ? 99 : bytes.length }
export function arenaNew(size: u32): Arena { return arena(size) }
export function arenaSquares(memory: Arena, n: u32): u32 {
  const squares = memory.alloc(u32, n)
  let s: u32 = 0
  for (let i = 0; i < n; i++) { squares[i] = i * i; s += squares[i] }
  return s
}
export function arenaFree(memory: Arena): void { free(memory) }
"#;

/// Calls every function of `CALC` and reads and writes the fields of its
/// structs. It is C and C++ at once and declares nothing of the library.
const PROGRAM: &str = r#"#include "calc.h"
#include <inttypes.h>
#include <stdio.h>

int main(void) {
  printf("%d %d %d %g %d\n", LIMIT, (int)(RATE * 3), (int)DEBUG, HALF + RATE, (int)limit());
  printf("%" PRIu64 " %" PRId64, (uint64_t)MASK, (int64_t)LOWEST);
  printf(" %g %d\n", (double)(SCALE * 2), (int)sizeof(SCALE));
  printf("%d %d", (int)add8(200, -100), (int)add16(60000, -30000));
  printf(" %" PRIu64, mulU64(UINT64_C(4294967296), UINT64_C(4294967297)));
  printf(" %" PRId64 "\n", negI64(INT64_C(5)));
  printf("%g %g", (double)halfF32(3.0f), distance(3, 4));
  printf(" %d %d\n", (int)negate(true), (int)negate(false));

  struct Box *box = boxNew(4);
  printf("%d %d %u %" PRIu64, box->a, box->b, box->c, box->d);
  printf(" %d %d %d %" PRId64, box->e, box->f, box->g, box->h);
  printf(" %g %g %d\n", (double)box->i, box->j, (int)box->ok);
  printf("%u %u %g", box->numbers.length, box->numbers.data[3], box->weights.data[3]);
  printf(" %u %d\n", box->points.data[2].id, box->first == NULL);
  double before = boxSum(box);
  box->c = 100;
  box->e = -7;
  box->points.data[1].x = 1.5;
  box->points.data[1].y = 2;
  box->numbers.data[1] = 10;
  box->ok = false;
  box->d = MASK;
  box->h = LOWEST;
  printf("%g %g", before, boxSum(box));
  printf(" %" PRIu64, boxWide(box));
  printf(" %" PRId64 "\n", boxLow(box));

  box->first = push(push(NULL, 5), -2);
  double short_list = total(box->first);
  box->first->next->value = 40;
  printf("%g %g %d\n", short_list, total(box->first), box->first->value);

  uint32_t values[4] = {1, 2, 3, 4};
  double weights[2] = {1.5, -2};
  uint8_t bytes[3] = {0, 0, 0};
  scale(weights, 2, 4);
  printf("%g %g %g", sum(values, 4), weights[0], weights[1]);
  printf(" %u %u\n", maybe(bytes, 3), maybe(NULL, 0));

  struct Point points[2] = {{1, 2, 5}, {3, 4, 6}};
  printf("%g", pointsSum(points, 2));
  printf(" %u %u\n", points[0].id, points[1].id);

  struct perry_arena *memory = arenaNew(1024);
  printf("%u\n", arenaSquares(memory, 5));
  arenaFree(memory);
  boxFree(box);
  return 0;
}
"#;

const EXPECTED: &str = "64 6 0 2.5 64
18446744073709551615 -9223372036854775808 3 4
100 30000 4294967296 -5
1.5 5 0 1
1 2 3 4 -1 -2 -3 -4 0.5 0.25 1
4 9 1.5 2 1
4.25 105.25 18446744073709551615 -9223372036854775808
3 38 -2
10 6 -8 3 99
25 0 1
30
";

#[test]
fn c_and_cpp_programs_call_the_library_through_its_header() {
    if !has_tool("cc") || !has_tool("c++") {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    let source = format!("{NATIVE}{CALC}");
    let compiled = compile(dir.path(), &[("calc.ts", &source)], &[]);
    assert!(compiled.status.success(), "{compiled:?}");
    let header = std::fs::read_to_string(dir.path().join("calc.h")).expect("calc.h");
    assert!(header.contains("\n#define SCALE 1.5f\n"), "{header}");
    for (compiler, extension, flags) in COMPILERS {
        let (main, program) = (format!("main.{extension}"), format!("main_{extension}"));
        std::fs::write(dir.path().join(&main), PROGRAM).expect("write the program");
        let built = Command::new(compiler)
            .current_dir(dir.path())
            .args(flags)
            .args(["-O1", main.as_str(), "-L.", "-lcalc", "-Wl,-rpath,."])
            .args(["-o", program.as_str()])
            .output()
            .expect("run the compiler");
        assert!(built.status.success(), "{compiler}: {built:?}");
        let ran = Command::new(dir.path().join(&program))
            .current_dir(dir.path())
            .output()
            .expect("run the program");
        assert_eq!(ran.status.code(), Some(0), "{compiler}: {ran:?}");
        assert_eq!(String::from_utf8_lossy(&ran.stdout), EXPECTED, "{compiler}");
    }
}

/// Whether a file that includes `calc.h` and nothing else compiles.
fn header_compiles(dir: &Path, compiler: &str, extension: &str, flags: &[&str]) -> Output {
    let file = format!("check.{extension}");
    let text = "#include \"calc.h\"\nint main(void) { return 0; }\n";
    std::fs::write(dir.join(&file), text).expect("write the check");
    Command::new(compiler)
        .current_dir(dir)
        .args(flags)
        .args(["-fsyntax-only", &file])
        .output()
        .expect("run the compiler")
}

/// Numbers that look random and are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % limit
    }
}

const CLASSES: u64 = 200;

/// A library of classes with fields of every type in any order.
fn random_structs() -> (String, usize) {
    const TYPES: [&str; 24] = [
        "boolean = false",
        "u8 = 0",
        "u16 = 0",
        "u32 = 0",
        "u64 = 0n",
        "i8 = 0",
        "i16 = 0",
        "i32 = 0",
        "i64 = 0n",
        "f32 = 0",
        "number = 0",
        "Uint8Array | null = null",
        "Uint16Array | null = null",
        "Uint32Array | null = null",
        "BigUint64Array | null = null",
        "Int8Array | null = null",
        "Int16Array | null = null",
        "Int32Array | null = null",
        "BigInt64Array | null = null",
        "Float32Array | null = null",
        "Float64Array | null = null",
        "Arena | null = null",
        "pointer",
        "structs",
    ];
    let mut numbers = Numbers(2026);
    let mut source = NATIVE.to_string();
    let mut fields = 0;
    for class in 0..CLASSES {
        source += &format!("class C{class} {{\n");
        // Small types come up more often: they are what moves the others.
        for field in 0..1 + numbers.below(12) {
            let small = numbers.below(3) == 0;
            let ty = match small {
                true => TYPES[numbers.below(3) as usize],
                false => TYPES[numbers.below(TYPES.len() as u64) as usize],
            };
            let other = numbers.below(CLASSES);
            let ty = match ty {
                "pointer" => format!("C{other} | null = null"),
                "structs" => format!("Structs<C{other}> | null = null"),
                ty => ty.to_string(),
            };
            source += &format!("  f{field}: {ty}\n");
            fields += 1;
        }
        source += "}\n";
    }
    for class in 0..CLASSES {
        source += &format!(
            "export function use{class}(x: C{class} | null): boolean {{ return x === null }}\n"
        );
    }
    (source, fields)
}

#[test]
fn c_lays_out_random_structs_as_perry_does() {
    if !has_tool("cc") || !has_tool("c++") {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    let (source, fields) = random_structs();
    let text = header(dir.path(), &[("calc.ts", &source)], &[]);
    let checks: Vec<&str> = (text.lines())
        .filter(|line| line.starts_with("PERRY_LAYOUT("))
        .collect();
    let of_classes = |start: &str| checks.iter().filter(|c| c.contains(start)).count();
    assert_eq!(of_classes("(sizeof(struct C"), CLASSES as usize);
    assert_eq!(of_classes("(offsetof(struct C"), fields);
    for (compiler, extension, flags) in COMPILERS {
        let checked = header_compiles(dir.path(), compiler, extension, flags);
        assert!(checked.status.success(), "{compiler}: {checked:?}");
    }
    // A number that is not the C compiler's stops it, whichever it is.
    let mut numbers = Numbers(7);
    for round in 0..24u32 {
        let check = checks[numbers.below(checks.len() as u64) as usize];
        let (start, number) = check.rsplit_once("== ").expect("a number");
        let number: u32 = number.trim_end_matches(");").parse().expect("a number");
        let wrong = format!("{start}== {});", number + 1 + round % 2 * 7);
        assert_eq!(text.matches(check).count(), 1, "{check}");
        std::fs::write(dir.path().join("calc.h"), text.replace(check, &wrong))
            .expect("write the header");
        let (compiler, extension, flags) = COMPILERS[round as usize % 2];
        let checked = header_compiles(dir.path(), compiler, extension, flags);
        let errors = String::from_utf8_lossy(&checked.stderr);
        assert!(!checked.status.success(), "{wrong} was accepted");
        assert!(errors.contains("assert"), "{wrong}: {errors}");
    }
}

const SMALL: &str = "
export const LIMIT = 64
class Item { id: u32 = 0; weight: number = 0; next: Item | null = null }
export function next(item: Item, memory: Arena): Item | null { return item.next }
export function count(items: Structs<Item>): u32 { return items.length }
export function isHeavy(item: Item): boolean { return item.weight > LIMIT }
";

const SMALL_HEADER: &str = r#"/* Made by Perry. Do not edit. */
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

struct perry_arena;
struct Item;

struct Item {
    uint32_t id;
    double weight;
    struct Item *next;
};

#define LIMIT 64

struct Item *next(struct Item *item, struct perry_arena *memory);
uint32_t count(struct Item *items, uint32_t items_length);
bool isHeavy(struct Item *item);

#ifdef __cplusplus
}
#endif

/* Where Perry puts every field. A compiler that puts one elsewhere stops here. */
#ifdef __cplusplus
#define PERRY_LAYOUT(what) static_assert(what, #what)
#else
#define PERRY_LAYOUT(what) _Static_assert(what, #what)
#endif
PERRY_LAYOUT(sizeof(struct Item) == 24);
PERRY_LAYOUT(offsetof(struct Item, id) == 0);
PERRY_LAYOUT(offsetof(struct Item, weight) == 8);
PERRY_LAYOUT(offsetof(struct Item, next) == 16);
#undef PERRY_LAYOUT
"#;

#[test]
fn the_header_of_a_small_library_is_this_text() {
    let source = format!("{NATIVE}{SMALL}");
    let files = [("calc.ts", source.as_str())];
    let dir = tempfile::tempdir().expect("a directory");
    assert_eq!(header(dir.path(), &files, &[]), SMALL_HEADER);
    // The same input gives the same bytes, also with debug memory and for
    // another system.
    let again = tempfile::tempdir().expect("a directory");
    assert_eq!(header(again.path(), &files, &[]), SMALL_HEADER);
    for flags in [
        &["--native-debug"][..],
        &["--target", "linux-x86_64"],
        &["--target", "linux-aarch64"],
        &["--target", "macos"],
    ] {
        let dir = tempfile::tempdir().expect("a directory");
        assert_eq!(header(dir.path(), &files, flags), SMALL_HEADER, "{flags:?}");
    }
}

#[test]
fn the_header_lies_beside_what_is_written() {
    let source = format!("{NATIVE}{SMALL}");
    let files = [("calc.ts", source.as_str())];
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::create_dir(dir.path().join("out")).expect("a directory");
    let compiled = compile(dir.path(), &files, &["--no-link", "-o", "out/libsmall.o"]);
    assert!(compiled.status.success(), "{compiled:?}");
    let written = std::fs::read_to_string(dir.path().join("out/small.h"));
    assert_eq!(written.expect("out/small.h"), SMALL_HEADER);
    assert!(!dir.path().join("calc.h").exists());
    if !has_tool("cc") {
        return;
    }
    let library = match cfg!(target_vendor = "apple") {
        true => "out/libsmall.dylib",
        false => "out/libsmall.so.1",
    };
    std::fs::remove_file(dir.path().join("out/small.h")).expect("remove the header");
    let compiled = compile(dir.path(), &files, &["-o", library]);
    assert!(compiled.status.success(), "{compiled:?}");
    assert!(dir.path().join(library).exists());
    let written = std::fs::read_to_string(dir.path().join("out/small.h"));
    assert_eq!(written.expect("out/small.h"), SMALL_HEADER);
}

#[test]
fn what_a_header_cannot_say_is_refused() {
    let cases = [
        (
            "export let count: u32 = 0\nexport function f(): u32 { return count }\n",
            "`count` is exported and can change",
            "calc.ts:6:",
        ),
        (
            "class Item { x: u32 = 0 }\nexport const NONE: Item | null = null\n\
             export function f(): void {}\n",
            "`NONE` is not a boolean or a number",
            "calc.ts:7:",
        ),
        (
            "const a = 1\nexport { a as register }\nexport function f(): void {}\n",
            "`register` is a keyword of C; give the constant another name",
            "calc.ts:6:",
        ),
        (
            "export const PERRY_LIMIT = 1\nexport function f(): void {}\n",
            "`PERRY_LIMIT` starts with `perry_`",
            "calc.ts:6:",
        ),
        (
            "export const x = 1\nexport function f(x: u32): u32 { return x }\n",
            "`x` is a constant and another name of the header",
            "calc.ts:6:",
        ),
        (
            "export function f(a: u32,\n  template: u32): u32 { return a + template }\n",
            "`template` is a keyword of C++; give the parameter another name",
            "calc.ts:7:",
        ),
        (
            "export function f(a: Uint8Array, a_length: u32): u32 { return a_length }\n",
            "two parameters are `a_length` in C",
            "calc.ts:6:",
        ),
        (
            "class Item {\n  x: u32 = 0\n  int: u32 = 0\n}\n\
             export function f(item: Item): u32 { return item.x }\n",
            "`int` is a keyword of C; give the field another name",
            "calc.ts:8:",
        ),
        (
            "class Item {\n  #x: u32 = 0\n}\nexport function f(item: Item): void {}\n",
            "`#x` is not a name in C",
            "calc.ts:7:",
        ),
        (
            "class union {\n  x: u32 = 0\n}\nexport function f(item: union): void {}\n",
            "`union` is a keyword of C; give the class another name",
            "calc.ts:7:",
        ),
    ];
    for (calc, message, place) in cases {
        let refusal = refused(calc);
        assert!(refusal.contains(message), "{calc}\n{refusal}");
        assert!(refusal.contains(place), "{calc}\n{refusal}");
    }
}

#[test]
fn two_classes_of_one_name_are_refused() {
    let other = "\"use native\"\nimport { type u64 } from \"@perryts/native\"\n\
        export class Item {\n  y: u64 = 0n\n}\n\
        export function make(): Item { return new Item() }\n";
    let calc = format!(
        "{NATIVE}import {{ Item as Other, make }} from \"./other.ts\"\n\
         class Item {{ x: u32 = 0 }}\n\
         export function f(item: Item): u32 {{ return item.x }}\n\
         export function g(): Other {{ return make() }}\n"
    );
    let dir = tempfile::tempdir().expect("a directory");
    let files = [("other.ts", other), ("calc.ts", calc.as_str())];
    let compiled = compile(dir.path(), &files, &["--no-link"]);
    let refusal = String::from_utf8_lossy(&compiled.stderr);
    assert!(!compiled.status.success(), "{compiled:?}");
    assert!(
        refusal.contains("the header of the library has two classes `Item`"),
        "{refusal}"
    );
    assert!(refusal.contains("other.ts:4:"), "{refusal}");
}
