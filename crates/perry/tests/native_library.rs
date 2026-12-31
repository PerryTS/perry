//! `--output-type cdylib`: a shared C library made of native files only. A C
//! program declares its functions by hand and calls them.

// `native_library_windows.rs` has the tests of Windows.
#![cfg(not(windows))]

use object::{Object, ObjectSymbol};
use std::path::{Path, PathBuf};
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

fn library_name() -> &'static str {
    match cfg!(target_vendor = "apple") {
        true => "libcalc.dylib",
        false => "libcalc.so",
    }
}

/// Compiles `calc.ts` and returns the library.
fn library(dir: &Path, files: &[(&str, &str)], flags: &[&str]) -> PathBuf {
    let compiled = compile(dir, files, flags);
    assert!(compiled.status.success(), "{compiled:?}");
    let path = dir.join(library_name());
    assert!(path.exists(), "no {}: {compiled:?}", path.display());
    path
}

fn refusal(files: &[(&str, &str)], flags: &[&str]) -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), files, flags);
    assert!(!compiled.status.success(), "{files:?} compiled");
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

/// Builds a C program against the library and runs it.
fn run_c(dir: &Path, program: &str, args: &[&str]) -> Output {
    std::fs::write(dir.join("main.c"), program).expect("write the C program");
    let built = Command::new("cc")
        .current_dir(dir)
        .args(["-O1", "-Wno-incompatible-pointer-types", "main.c", "-L."])
        .args(["-lcalc", "-Wl,-rpath,.", "-o", "main_c"])
        .output()
        .expect("run cc");
    assert!(built.status.success(), "{built:?}");
    Command::new(dir.join("main_c"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run the C program")
}

/// The names a library exports, as C spells them.
fn exported(library: &Path) -> Vec<String> {
    let bytes = std::fs::read(library).expect("read the library");
    let file = object::File::parse(&*bytes).expect("a library");
    let mut names: Vec<String> = match file.format() {
        object::BinaryFormat::MachO => file
            .exports()
            .expect("the exports")
            .map(|export| export.expect("an export"))
            .map(|export| match export.name() {
                object::read::NameOrOrdinal::Name(name) => {
                    String::from_utf8_lossy(name).into_owned()
                }
                other => panic!("an export without a name: {other:?}"),
            })
            .map(|name| name.strip_prefix('_').unwrap_or(&name).to_string())
            .collect(),
        _ => file
            .dynamic_symbols()
            .filter(|symbol| symbol.is_definition() && symbol.is_global())
            .map(|symbol| symbol.name().expect("a name").to_string())
            .collect(),
    };
    names.sort();
    names
}

const OTHER: &str = r#""use native"
import { type u32 } from "@perryts/native"
export class Counter {
  count: u32 = 0
  step: u32 = 1
  constructor(step: u32) { this.step = step }
  bump(): u32 { this.count += this.step; return this.count }
}
export function triple(x: u32): u32 { return x * 3 }
export function notInTheLibrary(x: u32): u32 { return x + 1 }
"#;

const LABEL: &str = "export interface Label { text: string }\nconsole.log(\"never runs\")\n";

const CALC: &str = r#""use native"
import {
  arena, free, u32, type Arena, type Structs, type f32, type i8, type i16, type i32, type i64,
  type u8, type u16, type u64,
} from "@perryts/native"
import { triple, Counter } from "./other.ts"
import type { Label } from "./label.ts"

class Point { x: number = 0; y: number = 0; id: u32 = 0 }
let calls: u32 = 0
function inside(x: u32): u32 { return x + 1 }

export function addU8(a: u8, b: u8): u8 { return (a + b) & 255 }
export function widenU8(x: u8): u32 { return x }
export function widenI8(x: i8): i32 { return x }
export function widenU16(x: u16): u32 { return x }
export function widenI16(x: i16): i32 { return x }
export function sameU8(x: u8): u8 { return x }
export function sameI8(x: i8): i8 { return x }
export function sameU16(x: u16): u16 { return x }
export function sameI16(x: i16): i16 { return x }
export function sameU32(x: u32): u32 { return x }
export function sameI32(x: i32): i32 { return x }
export function u32ToNumber(x: u32): number { return x }
export function i32ToNumber(x: i32): number { return x }
export function mulU64(a: u64, b: u64): u64 { return BigInt.asUintN(64, a * b) }
export function negI64(a: i64): i64 { return BigInt.asIntN(64, -a) }
export function negate(x: boolean): boolean { return !x }
export function pick(which: boolean, a: i32, b: i32): i32 { return which ? a : b }
export function isOdd(x: u32): boolean { return (x & 1) === 1 }
export function halfF32(x: f32): f32 { return x / 2 }
export function distance(a: number, b: number): number { return Math.sqrt(a * a + b * b) }
export function rest(a: number, b: number): number { return a % b }
export function counterNew(step: u32): Counter { return new Counter(step) }
export function counterBump(counter: Counter): u32 { return counter.bump() }
export function counterCount(counter: Counter | null): u32 {
  return counter === null ? 0 : counter.count
}
export function counterFree(counter: Counter): void { free(counter) }
export function sum(a: Uint32Array): number { let s = 0; for (const x of a) s += x; return s }
export function fill(a: Uint32Array, x: u32): void { a.fill(x) }
export function scale(a: Float64Array, by: number): void {
  for (let i = 0; i < a.length; i++) a[i] = a[i] * by
}
export function maybe(a: Uint8Array | null): u32 { return a === null ? 99 : a.length }
export function pointsSum(points: Structs<Point>): number {
  let s = 0
  for (let i = 0; i < points.length; i++) {
    s += points[i].x * points[i].y + points[i].id
    points[i].id = i
  }
  return s
}
export function arenaNew(size: u32): Arena { return arena(size) }
export function arenaSquares(memory: Arena, n: u32): u32 {
  const squares = memory.alloc(u32, n)
  let s: u32 = 0
  for (let i = 0; i < n; i++) { squares[i] = i * i; s += squares[i] }
  return s
}
export function arenaFree(memory: Arena): void { free(memory) }
export function countCalls(): u32 { calls++; return calls }
export function times3(x: u32): u32 { return triple(inside(x)) }
"#;

const EXPORTS: [&str; 35] = [
    "addU8",
    "arenaFree",
    "arenaNew",
    "arenaSquares",
    "countCalls",
    "counterBump",
    "counterCount",
    "counterFree",
    "counterNew",
    "distance",
    "fill",
    "halfF32",
    "i32ToNumber",
    "isOdd",
    "maybe",
    "mulU64",
    "negI64",
    "negate",
    "pick",
    "pointsSum",
    "rest",
    "sameI16",
    "sameI32",
    "sameI8",
    "sameU16",
    "sameU32",
    "sameU8",
    "scale",
    "sum",
    "times3",
    "u32ToNumber",
    "widenI16",
    "widenI8",
    "widenU16",
    "widenU8",
];

/// `wide` and `to_double` call a function with more bits in its registers
/// than its parameters have. A C caller extends a `bool` and an integer of
/// less than 32 bits to 32 bits on x86-64 and on Apple's arm64, and a library
/// function trusts that as a C function does; there only the upper half of
/// the register is filled. On other arm64 systems a caller extends nothing
/// but a `bool` to its byte, so everything above the value is filled.
const PROGRAM: &str = r#"#include <inttypes.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

struct Counter { uint32_t count, step; };
struct Point { double x, y; uint32_t id; };
struct Arena;

uint8_t addU8(uint8_t, uint8_t);
uint32_t widenU8(uint8_t);
int32_t widenI8(int8_t);
uint32_t widenU16(uint16_t);
int32_t widenI16(int16_t);
uint8_t sameU8(uint8_t);
int8_t sameI8(int8_t);
uint16_t sameU16(uint16_t);
int16_t sameI16(int16_t);
uint32_t sameU32(uint32_t);
int32_t sameI32(int32_t);
double u32ToNumber(uint32_t);
double i32ToNumber(int32_t);
uint64_t mulU64(uint64_t, uint64_t);
int64_t negI64(int64_t);
bool negate(bool);
int32_t pick(bool, int32_t, int32_t);
bool isOdd(uint32_t);
float halfF32(float);
double distance(double, double);
double rest(double, double);
struct Counter *counterNew(uint32_t);
uint32_t counterBump(struct Counter *);
uint32_t counterCount(struct Counter *);
void counterFree(struct Counter *);
double sum(uint32_t *, uint32_t);
void fill(uint32_t *, uint32_t, uint32_t);
void scale(double *, uint32_t, double);
uint32_t maybe(uint8_t *, uint32_t);
double pointsSum(struct Point *, uint32_t);
struct Arena *arenaNew(uint32_t);
uint32_t arenaSquares(struct Arena *, uint32_t);
void arenaFree(struct Arena *);
uint32_t countCalls(void);
uint32_t times3(uint32_t);

typedef uint64_t (*wide)(uint64_t);
typedef uint64_t (*wide3)(uint64_t, uint64_t, uint64_t);
typedef double (*to_double)(uint64_t);
#define ABOVE_32 0xabcdef0100000000ull
#if defined(__aarch64__) && !defined(__APPLE__)
#define U8(x) (0xabcdef0123456700ull | (uint8_t)(x))
#define I8(x) (0xabcdef0123456700ull | (uint8_t)(x))
#define U16(x) (0xabcdef0123450000ull | (uint16_t)(x))
#define I16(x) (0xabcdef0123450000ull | (uint16_t)(x))
#else
#define U8(x) (ABOVE_32 | (uint32_t)(uint8_t)(x))
#define I8(x) (ABOVE_32 | (uint32_t)(int8_t)(x))
#define U16(x) (ABOVE_32 | (uint32_t)(uint16_t)(x))
#define I16(x) (ABOVE_32 | (uint32_t)(int16_t)(x))
#endif

int main(void) {
  printf("%u %u\n", addU8(200, 100), addU8(255, 0));
  printf("%u %d %u %d\n", (uint32_t)((wide)widenU8)(U8(255)),
         (int32_t)((wide)widenI8)(I8(-1)), (uint32_t)((wide)widenU16)(U16(65535)),
         (int32_t)((wide)widenI16)(I16(-32768)));
  printf("%u %d %u %d\n", (uint8_t)((wide)sameU8)(U8(255)),
         (int8_t)((wide)sameI8)(I8(-1)), (uint16_t)((wide)sameU16)(U16(65535)),
         (int16_t)((wide)sameI16)(I16(-32768)));
  printf("%u %d %d %d\n", sameU8(255), sameI8(-1), sameI16(-32768), sameI8(127));
  printf("%u %d %.1f %.1f\n", (uint32_t)((wide)sameU32)(ABOVE_32 | 0xffffffffull),
         (int32_t)((wide)sameI32)(ABOVE_32 | 0x80000000ull),
         ((to_double)u32ToNumber)(ABOVE_32 | 4000000000ull),
         ((to_double)i32ToNumber)(ABOVE_32 | 0xffffffffull));
  printf("%" PRIu64 " %" PRId64 " %" PRId64 "\n", mulU64(UINT64_MAX, 3), negI64(INT64_MIN + 1),
         negI64(5));
  printf("%d %d %d %d\n", negate(true), negate(false), (int)(((wide)negate)(ABOVE_32 | 1) & 255),
         (int)(((wide)negate)(ABOVE_32) & 255));
  printf("%d %d %d %d %d\n", pick(true, 7, -9), pick(false, 7, -9),
         (int32_t)((wide3)pick)(ABOVE_32 | 1, ABOVE_32 | 7, 5), isOdd(7), isOdd(8));
  printf("%.2f %.2f %.2f %.2f\n", halfF32(1.5f), distance(3, 4), rest(7.5, 2), rest(-7.5, 2));

  // One call in each statement: C does not say which argument comes first.
  struct Counter *counter = counterNew(5);
  printf("%u", counterBump(counter));
  printf(" %u", counterBump(counter));
  printf(" %u %u", counter->count, counter->step);
  counter->count = 100;
  printf(" %u", counterBump(counter));
  printf(" %u %u\n", counterCount(counter), counterCount(NULL));
  counterFree(counter);

  uint32_t numbers[4] = {1, 2, 3, 4000000000u};
  printf("%.1f %.1f", sum(numbers, 4), sum(numbers, 0));
  fill(numbers, 3, 7);
  printf(" %u %u %u %u\n", numbers[0], numbers[1], numbers[2], numbers[3]);
  double doubles[3] = {1, 2.5, -4};
  scale(doubles, 3, 0.5);
  uint8_t bytes[3] = {0};
  printf("%.2f %.2f %.2f %u %u\n", doubles[0], doubles[1], doubles[2], maybe(NULL, 0),
         maybe(bytes, 3));

  struct Point points[3] = {{1, 2, 10}, {3, 4, 20}, {0.5, 0.5, 30}};
  printf("%.2f", pointsSum(points, 3));
  printf(" %u %u %u\n", points[0].id, points[1].id, points[2].id);

  struct Arena *memory = arenaNew(1024);
  printf("%u", arenaSquares(memory, 10));
  printf(" %u\n", arenaSquares(memory, 100));
  arenaFree(memory);
  printf("%u", countCalls());
  printf(" %u %u\n", countCalls(), times3(13));
  return 0;
}
"#;

/// What Node gives for the same calls, where JavaScript has them.
const EXPECTED: &str = "44 255
255 -1 65535 -32768
255 -1 65535 -32768
255 -1 -32768 127
4294967295 -2147483648 4000000000.0 -1.0
18446744073709551613 9223372036854775807 -5
0 1 0 1
7 -9 7 1 0
0.75 5.00 1.50 -1.50
5 10 10 5 105 105 0
4000000006.0 0.0 7 7 7 4000000000
0.50 1.25 -2.00 99 3
74.25 0 1 2
285 328350
1 2 42
";

fn calc_files() -> [(&'static str, &'static str); 3] {
    [("calc.ts", CALC), ("other.ts", OTHER), ("label.ts", LABEL)]
}

#[test]
fn a_c_program_calls_the_library() {
    if !has_tool("cc") {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    library(dir.path(), &calc_files(), &[]);
    let ran = run_c(dir.path(), PROGRAM, &[]);
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), EXPECTED);
}

#[test]
fn only_the_functions_the_entry_file_exports_are_visible() {
    let dir = tempfile::tempdir().expect("a directory");
    let library = library(dir.path(), &calc_files(), &[]);
    let mut expected = EXPORTS.to_vec();
    expected.sort();
    assert_eq!(exported(&library), expected);
    let bytes = std::fs::read(&library).expect("read the library");
    for name in ["notInTheLibrary", "inside", "perry_"] {
        let found = bytes
            .windows(name.len())
            .any(|part| part == name.as_bytes());
        assert!(!found, "the library names `{name}`");
    }
}

/// The lines of a tool's output about the library.
fn described(tool: &str, flag: &str, library: &Path) -> Option<String> {
    if !has_tool(tool) {
        return None;
    }
    let output = Command::new(tool)
        .arg(flag)
        .arg(library)
        .output()
        .expect("describe the library");
    assert!(output.status.success(), "{output:?}");
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[test]
fn the_library_needs_only_the_c_library() {
    let dir = tempfile::tempdir().expect("a directory");
    let library = library(dir.path(), &calc_files(), &[]);
    if cfg!(target_vendor = "apple") {
        let Some(text) = described("otool", "-L", &library) else {
            return;
        };
        let lines: Vec<&str> = text.lines().skip(1).map(str::trim).collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].starts_with("@rpath/libcalc.dylib "), "{text}");
        assert!(
            lines[1].starts_with("/usr/lib/libSystem.B.dylib "),
            "{text}"
        );
    } else {
        let Some(text) = described("readelf", "-d", &library) else {
            return;
        };
        let in_brackets = |line: &str| {
            line.split(['[', ']'])
                .nth(1)
                .unwrap_or_default()
                .to_string()
        };
        let needed: Vec<String> = text
            .lines()
            .filter(|line| line.contains("(NEEDED)"))
            .map(in_brackets)
            .collect();
        assert!(needed.iter().any(|i| i == "libc.so.6"), "{text}");
        for name in &needed {
            assert!(
                ["libc.so.6", "libm.so.6"].contains(&name.as_str()),
                "{text}"
            );
        }
        let names: Vec<String> = text
            .lines()
            .filter(|line| line.contains("(SONAME)"))
            .map(in_brackets)
            .collect();
        assert_eq!(names, ["libcalc.so"], "{text}");
    }
}

#[test]
fn the_output_path_is_honoured() {
    let dir = tempfile::tempdir().expect("a directory");
    let files = [(
        "calc.ts",
        "\"use native\"\nexport function one(): number { return 1 }\n",
    )];
    std::fs::create_dir(dir.path().join("out")).expect("a directory");
    let compiled = compile(dir.path(), &files, &["-o", "out/one.lib"]);
    assert!(compiled.status.success(), "{compiled:?}");
    assert_eq!(exported(&dir.path().join("out/one.lib")), ["one"]);
    assert!(!dir.path().join(library_name()).exists());
}

#[test]
fn a_library_with_one_function_is_small() {
    let dir = tempfile::tempdir().expect("a directory");
    let add = "\"use native\"\nimport { type u32 } from \"@perryts/native\"\n\
               export function add(a: u32, b: u32): u32 { return (a + b) >>> 0 }\n";
    let library = library(dir.path(), &[("calc.ts", add)], &[]);
    assert_eq!(exported(&library), ["add"]);
    let size = std::fs::metadata(&library).expect("the library").len();
    println!("a library with one function: {size} bytes");
    assert!(size < 100_000, "{size} bytes");
    // Only its header lies beside the library.
    let mut left: Vec<String> = std::fs::read_dir(dir.path())
        .expect("the directory")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| !["calc.ts", "node_modules", library_name()].contains(&name.as_str()))
        .collect();
    left.sort();
    assert_eq!(left, ["calc.h"]);
}

#[test]
fn a_debug_library_names_the_line_of_a_mistake() {
    if !has_tool("cc") {
        return;
    }
    let calc = "\"use native\"
import { free, type u32 } from \"@perryts/native\"
class Item { x: u32 = 1 }
export function read(mistake: boolean): u32 {
  const item = new Item()
  if (mistake) free(item)
  const x = item.x
  if (!mistake) free(item)
  return x
}
export function leak(): void { new Item() }
";
    let program = "#include <stdbool.h>\n#include <stdint.h>\n#include <stdio.h>\n\
        uint32_t read(bool);\nvoid leak(void);\n\
        int main(int argc, char **argv) {\n  printf(\"%u\\n\", read(argc > 1));\n  \
        fflush(stdout);\n  leak();\n  return 0;\n}\n";
    let dir = tempfile::tempdir().expect("a directory");
    let library = library(dir.path(), &[("calc.ts", calc)], &["--native-debug"]);
    assert_eq!(exported(&library), ["leak", "read"]);
    let ran = run_c(dir.path(), program, &[]);
    let errors = String::from_utf8_lossy(&ran.stderr).into_owned();
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "1\n");
    assert!(errors.contains("Leak: 4 bytes"), "{errors}");
    assert!(errors.contains("calc.ts:11:"), "{errors}");
    let ran = run_c(dir.path(), program, &["mistake"]);
    let errors = String::from_utf8_lossy(&ran.stderr).into_owned();
    assert_eq!(ran.status.code(), Some(1), "{ran:?}");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "");
    assert!(errors.contains("used after it was freed"), "{errors}");
    let named: Vec<u32> = errors
        .split("calc.ts:")
        .skip(1)
        .filter_map(|rest| rest.split(':').next()?.parse().ok())
        .collect();
    assert_eq!(named, [7, 5, 6], "{errors}");
}

#[test]
fn a_function_has_any_name_that_is_free_in_c() {
    if !has_tool("cc") {
        return;
    }
    // Names that the code around the functions could have had itself.
    let calc = "\"use native\"
import { arena, free, u32, type i32 } from \"@perryts/native\"
class Item { x: u32 = 7 }
let count: u32 = 0
export function g0(): u32 { count++; return count }
export function to_int32(x: number): i32 { return x | 0 }
export function stop(): u32 {
  const item = new Item()
  const x = item.x
  free(item)
  return x
}
export function sites(n: u32): u32 {
  const memory = arena(1024)
  const numbers = memory.alloc(u32, n)
  let s: u32 = 0
  for (let i = 0; i < n; i++) { numbers[i] = i; s += numbers[i] }
  free(memory)
  return s
}
";
    let program = "#include <stdint.h>\n#include <stdio.h>\n\
        uint32_t g0(void);\nint32_t to_int32(double);\nuint32_t stop(void);\n\
        uint32_t sites(uint32_t);\n\
        int main(void) {\n  printf(\"%u\", g0());\n  printf(\" %u\", g0());\n  \
        printf(\" %d %d\", to_int32(4294967301.5), to_int32(-1.5));\n  \
        printf(\" %u %u\\n\", stop(), sites(10));\n  return 0;\n}\n";
    for flags in [&[][..], &["--native-debug"]] {
        let dir = tempfile::tempdir().expect("a directory");
        let library = library(dir.path(), &[("calc.ts", calc)], flags);
        assert_eq!(exported(&library), ["g0", "sites", "stop", "to_int32"]);
        let ran = run_c(dir.path(), program, &[]);
        assert_eq!(ran.status.code(), Some(0), "{flags:?}: {ran:?}");
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "1 2 5 -1 7 45\n");
        assert_eq!(String::from_utf8_lossy(&ran.stderr), "", "{flags:?}");
    }
}

const NATIVE: &str = "\"use native\"\nimport { alloc, u32 } from \"@perryts/native\"\n";

/// The message for a library whose entry file is `calc`.
fn refused(calc: &str) -> String {
    refusal(&[("calc.ts", &format!("{NATIVE}{calc}"))], &[])
}

#[test]
fn a_library_holds_no_regular_file() {
    let regular = "export function plus(x: number): number { return x + 1 }\n";
    let calc = format!(
        "{NATIVE}import {{ plus }} from \"./regular.ts\"\n\
         export function f(x: number): number {{ return plus(x) }}\n"
    );
    let message = refusal(&[("regular.ts", regular), ("calc.ts", &calc)], &[]);
    assert!(
        message.contains("a C library is made of native files only"),
        "{message}"
    );
    assert!(message.contains("regular.ts"), "{message}");
    assert!(message.contains("calc.ts:3:"), "{message}");

    // Found through another native file as well.
    let calc = format!(
        "{NATIVE}import {{ g }} from \"./middle.ts\"\n\
         export function f(x: number): number {{ return g(x) }}\n"
    );
    let middle = format!(
        "{NATIVE}\nimport {{ plus }} from \"./regular.ts\"\n\
         export function g(x: number): number {{ return plus(x) }}\n"
    );
    let files = [
        ("regular.ts", regular),
        ("middle.ts", middle.as_str()),
        ("calc.ts", calc.as_str()),
    ];
    let message = refusal(&files, &[]);
    assert!(
        message.contains("a C library is made of native files only"),
        "{message}"
    );
    assert!(message.contains("regular.ts"), "{message}");
    assert!(message.contains("middle.ts:4:"), "{message}");

    let message = refusal(&[("calc.ts", regular)], &[]);
    assert!(
        message.contains("a C library is made of native files only"),
        "{message}"
    );
    assert!(message.contains("calc.ts"), "{message}");
}

#[test]
fn an_export_needs_a_name_c_can_use() {
    for (name, reason) in [
        ("register", "a keyword of C"),
        ("template", "a keyword of C++"),
        ("floor", "a function of the C library"),
        ("realloc", "a function of the C library"),
        ("main", "the function a program starts with"),
        (
            "perry_native_calc_f",
            "a name the functions inside the library have",
        ),
    ] {
        let message = refused(&format!(
            "\nexport function {name}(x: number): number {{ return x }}\n"
        ));
        assert!(
            message.contains(&format!("`{name}` is {reason}")),
            "{message}"
        );
        assert!(message.contains("calc.ts:4:"), "{name}: {message}");
    }
    // Inside the library any name will do.
    let dir = tempfile::tempdir().expect("a directory");
    let calc = format!(
        "{NATIVE}import {{ main as start }} from \"./other.ts\"\n\
         function register(x: number): number {{ return x }}\n\
         export function f(x: number): number {{ return register(x) + start() }}\n"
    );
    let other = format!("{NATIVE}export function main(): number {{ return 1 }}\n");
    let files = [("calc.ts", calc.as_str()), ("other.ts", other.as_str())];
    assert_eq!(exported(&library(dir.path(), &files, &[])), ["f"]);
}

#[test]
fn two_exports_do_not_share_a_name() {
    let message = refused(
        "function a(): number { return 1 }\nfunction b(): number { return 2 }\n\
         export { a as same }\nexport { b as same }\n",
    );
    assert!(message.contains("`same`"), "{message}");
    assert!(message.contains("calc.ts:"), "{message}");
    let message = refused("export function a(): number { return 1 }\nexport { a as b }\n");
    assert!(
        message.contains("`a` is exported a second time, as `b`"),
        "{message}"
    );
    assert!(message.contains("calc.ts:3:"), "{message}");
}

#[test]
fn a_library_exports_a_function() {
    let message = refused("export const LIMIT = 64\nfunction f(): number { return LIMIT }\n");
    assert!(
        message.contains("exports no function; a C library needs one"),
        "{message}"
    );
    assert!(message.contains("calc.ts"), "{message}");
}

#[test]
fn a_library_function_does_not_return_an_array() {
    for function in [
        "function f(n: u32): Uint32Array { return alloc(u32, n) }",
        "function f(a: Float64Array): Float64Array { return a }",
    ] {
        let message = refused(&format!("\nexport {function}\n"));
        assert!(
            message.contains("pass the array to fill, or return an object that holds it"),
            "{message}"
        );
        assert!(message.contains("calc.ts:4:"), "{message}");
    }
}

#[test]
fn a_library_needs_a_system_with_native_mode() {
    let files = [(
        "calc.ts",
        "\"use native\"\nexport function one(): number { return 1 }\n",
    )];
    for target in ["web", "wasi"] {
        let message = refusal(&files, &["--target", target]);
        assert!(
            message.contains("--output-type cdylib needs native mode"),
            "{target}: {message}"
        );
    }
    let message = refusal(&files, &["--target", "windows"]);
    assert!(
        message.contains("cannot link a library for windows on this system; with --no-link"),
        "{message}"
    );
}

#[test]
fn a_library_compiles_for_another_system() {
    let dir = tempfile::tempdir().expect("a directory");
    for (target, arch) in [
        ("linux-x86_64", object::Architecture::X86_64),
        ("linux-aarch64", object::Architecture::Aarch64),
        ("windows-x86_64", object::Architecture::X86_64),
        ("windows-aarch64", object::Architecture::Aarch64),
    ] {
        let flags = ["--target", target, "--no-link", "-o", "calc.o"];
        let compiled = compile(dir.path(), &calc_files(), &flags);
        assert!(compiled.status.success(), "{target}: {compiled:?}");
        let bytes = std::fs::read(dir.path().join("calc.o")).expect("the object");
        let file = object::File::parse(&*bytes).expect("an object");
        assert_eq!(file.architecture(), arch);
        let defined = |scope: object::SymbolScope| {
            let symbols = file.symbols();
            let mut names: Vec<&str> = symbols
                .filter(|symbol| symbol.is_definition() && symbol.scope() == scope)
                .map(|symbol| symbol.name().expect("a name"))
                .collect();
            names.sort();
            names
        };
        let mut expected = EXPORTS.to_vec();
        expected.sort();
        let mut exported = defined(object::SymbolScope::Dynamic);
        let mut hidden = defined(object::SymbolScope::Linkage);
        if target.starts_with("windows") {
            // An object for Windows does not say which names a DLL exports, and
            // it has constants such as `__real@3ff0000000000000`, which the
            // linker merges.
            hidden.retain(|name| !name.contains('@'));
            std::mem::swap(&mut exported, &mut hidden);
        }
        assert_eq!(exported, expected, "{target}");
        // Nothing is left for a linker to find by name.
        assert_eq!(hidden, Vec::<&str>::new(), "{target}");
    }
}

const FILES: &str = include_str!("../../../packages/perry-native/test/programs/files.ts");
const FILES_CALLER: &str = include_str!("fixtures/native_c/caller.c");
const FILES_EXPECTED: &str = include_str!("fixtures/native_c/expected.txt");

#[test]
fn a_library_calls_c_functions() {
    if !has_tool("cc") {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    let library = library(dir.path(), &[("calc.ts", FILES)], &[]);
    // The functions of C it calls are no functions of the library.
    assert_eq!(
        exported(&library),
        [
            "failures",
            "flagsAndNames",
            "fullSync",
            "readOver",
            "reasons",
            "resize",
            "writeAndSum"
        ]
    );
    let scratch = dir.path().join("scratch");
    std::fs::create_dir_all(&scratch).expect("a folder for the file");
    let ran = run_c(dir.path(), FILES_CALLER, &[&scratch.to_string_lossy()]);
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), FILES_EXPECTED);
    assert_eq!(std::fs::read_dir(&scratch).expect("the folder").count(), 0);
}
