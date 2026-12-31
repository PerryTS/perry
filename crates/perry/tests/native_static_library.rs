//! `--output-type cstaticlib`: the C library of native files as an archive.
//! A C program links it, with its header, and needs nothing of Perry to run.

// `native_library_windows.rs` has the tests of Windows.
#![cfg(not(windows))]

use object::read::archive::{ArchiveFile, ArchiveKind};
use object::{Object, ObjectSymbol};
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
        .args(["compile", "calc.ts", "--output-type", "cstaticlib"])
        .arg("--no-cache")
        .args(flags)
        .output()
        .expect("run perry compile")
}

/// Compiles `CALC` and returns the bytes of `libcalc.a`.
fn archive(dir: &Path, flags: &[&str]) -> Vec<u8> {
    let compiled = compile(dir, &[("calc.ts", CALC)], flags);
    assert!(compiled.status.success(), "{compiled:?}");
    std::fs::read(dir.join("libcalc.a"))
        .unwrap_or_else(|error| panic!("no libcalc.a ({error}): {compiled:?}"))
}

fn has_tool(name: &str) -> bool {
    let found = Command::new(name).arg("--version").output().is_ok();
    if !found {
        eprintln!("skipped: there is no `{name}` here");
    }
    found
}

fn run(tool: &str, dir: &Path, args: &[&str]) -> String {
    let output = Command::new(tool)
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run a tool");
    assert!(output.status.success(), "{tool} {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

const CALC: &str = r#""use native"
import { arena, free, u32, type Arena, type Structs } from "@perryts/native"

export const LIMIT = 64
class Point { x: number = 0; y: number = 0; id: u32 = 0 }
class Counter {
  count: u32 = 0
  step: u32 = 1
  bump(): u32 { this.count += this.step; return this.count }
}
let calls: u32 = 0
function inside(x: u32): u32 { return x + 1 }

export function add(a: u32, b: u32): u32 { return (a + b) >>> 0 }
export function rest(a: number, b: number): number { return a % b }
export function counterNew(step: u32): Counter {
  const counter = new Counter()
  counter.step = step
  return counter
}
export function counterBump(counter: Counter): u32 { return counter.bump() }
export function counterFree(counter: Counter): void { free(counter) }
export function pointsSum(points: Structs<Point>): number {
  let s = 0
  for (let i = 0; i < points.length; i++) s += points[i].x * points[i].y + points[i].id
  return s
}
export function squares(n: u32): u32 {
  const memory = arena(1024)
  const numbers = memory.alloc(u32, n)
  let s: u32 = 0
  for (let i = 0; i < n; i++) { numbers[i] = i * i; s += numbers[i] }
  free(memory)
  return s
}
export function countCalls(): u32 { calls++; return calls }
export function next(x: u32): u32 { return inside(x) }
"#;

const EXPORTS: [&str; 9] = [
    "add",
    "countCalls",
    "counterBump",
    "counterFree",
    "counterNew",
    "next",
    "pointsSum",
    "rest",
    "squares",
];

const PROGRAM: &str = r#"#include "calc.h"
#include <stdio.h>

int main(void) {
  struct Counter *counter = counterNew(5);
  counterBump(counter);
  uint32_t bumped = counterBump(counter);
  printf("%u %g %u %u %d\n", add(3, 4), rest(7.5, 2), bumped, counter->count, LIMIT);
  counterFree(counter);
  struct Point points[2] = {{1, 2, 5}, {3, 4, 6}};
  printf("%g %u", pointsSum(points, 2), squares(5));
  printf(" %u", countCalls());
  printf(" %u %u\n", countCalls(), next(41));
  return 0;
}
"#;

#[test]
fn a_c_program_links_the_archive_and_needs_only_the_c_library() {
    if !has_tool("cc") {
        return;
    }
    for flags in [&[][..], &["--native-debug"]] {
        let dir = tempfile::tempdir().expect("a directory");
        archive(dir.path(), flags);
        assert!(dir.path().join("calc.h").exists());
        std::fs::write(dir.path().join("main.c"), PROGRAM).expect("write the program");
        let warnings = ["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"];
        let built = Command::new("cc")
            .current_dir(dir.path())
            .args(warnings)
            .args(["-O1", "main.c", "libcalc.a", "-lm", "-o", "main_c"])
            .output()
            .expect("run cc");
        assert!(built.status.success(), "{flags:?}: {built:?}");
        // The program runs where the archive no longer is.
        std::fs::remove_file(dir.path().join("libcalc.a")).expect("remove the archive");
        let ran = Command::new(dir.path().join("main_c"))
            .output()
            .expect("run the program");
        assert_eq!(ran.status.code(), Some(0), "{flags:?}: {ran:?}");
        let printed = String::from_utf8_lossy(&ran.stdout);
        assert_eq!(printed, "7 1.5 10 10 64\n25 30 1 2 42\n", "{flags:?}");
        assert_eq!(String::from_utf8_lossy(&ran.stderr), "", "{flags:?}");
        // What it loads when it starts is the C library alone.
        if cfg!(target_vendor = "apple") {
            if !has_tool("otool") {
                continue;
            }
            let text = run("otool", dir.path(), &["-L", "main_c"]);
            let loaded: Vec<&str> = text.lines().skip(1).map(str::trim).collect();
            assert_eq!(loaded.len(), 1, "{text}");
            assert!(
                loaded[0].starts_with("/usr/lib/libSystem.B.dylib "),
                "{text}"
            );
        } else {
            if !has_tool("readelf") {
                continue;
            }
            let text = run("readelf", dir.path(), &["-d", "main_c"]);
            let needed: Vec<&str> = text
                .lines()
                .filter(|line| line.contains("(NEEDED)"))
                .filter_map(|line| line.split(['[', ']']).nth(1))
                .collect();
            assert!(needed.contains(&"libc.so.6"), "{text}");
            for name in &needed {
                assert!(["libc.so.6", "libm.so.6"].contains(name), "{text}");
            }
        }
    }
}

/// The one object file of an archive, and the names in the archive's list.
fn contents(bytes: &[u8]) -> (ArchiveKind, &[u8], Vec<String>) {
    let file = ArchiveFile::parse(bytes).expect("an archive");
    let members: Vec<_> = file.members().map(|m| m.expect("a member")).collect();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].name(), b"perry_native.o");
    assert_eq!(
        (members[0].date(), members[0].uid(), members[0].gid()),
        (Some(0), Some(0), Some(0))
    );
    let listed = file.symbols().expect("the list").into_iter().flatten();
    let mut listed: Vec<String> = listed
        .map(|symbol| String::from_utf8_lossy(symbol.expect("a symbol").name()).into_owned())
        .collect();
    listed.sort();
    (
        file.kind(),
        members[0].data(bytes).expect("the object"),
        listed,
    )
}

/// The names an object file defines for other files, without the `_` that
/// Apple's objects put before a name.
fn defined(object: &[u8]) -> Vec<String> {
    let file = object::File::parse(object).expect("an object");
    let is_apple = file.format() == object::BinaryFormat::MachO;
    let mut names: Vec<String> = file
        .symbols()
        .filter(|symbol| symbol.is_definition() && symbol.is_global())
        .map(|symbol| symbol.name().expect("a name").to_string())
        .map(|name| match name.strip_prefix('_') {
            Some(rest) if is_apple => rest.to_string(),
            _ => name,
        })
        .collect();
    names.sort();
    names
}

#[test]
fn only_the_exported_functions_are_names_of_the_archive() {
    for flags in [&[][..], &["--native-debug"]] {
        let dir = tempfile::tempdir().expect("a directory");
        let bytes = archive(dir.path(), flags);
        let (_, object, listed) = contents(&bytes);
        assert_eq!(defined(object), EXPORTS, "{flags:?}");
        let listed: Vec<&str> = (listed.iter())
            .map(|name| match cfg!(target_vendor = "apple") {
                true => name.strip_prefix('_').unwrap_or(name),
                false => name.as_str(),
            })
            .collect();
        assert_eq!(listed, EXPORTS, "{flags:?}");
        // `nm` says the same: what is not undefined is one of the functions.
        if !has_tool("nm") {
            continue;
        }
        let text = run("nm", dir.path(), &["-g", "libcalc.a"]);
        let mut global: Vec<&str> = text
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace().rev();
                let (name, kind) = (words.next()?, words.next()?);
                (kind.len() == 1 && kind != "U").then_some(name)
            })
            .map(|name| match cfg!(target_vendor = "apple") {
                true => name.strip_prefix('_').unwrap_or(name),
                false => name,
            })
            .collect();
        global.sort();
        assert_eq!(global, EXPORTS, "{flags:?}: {text}");
    }
}

#[test]
fn two_builds_give_the_same_archive_without_a_trace_of_the_machine() {
    let (first, second) = (
        tempfile::tempdir().expect("a directory"),
        tempfile::tempdir().expect("a directory"),
    );
    for flags in [&[][..], &["--native-debug"]] {
        let bytes = archive(first.path(), flags);
        assert_eq!(bytes, archive(second.path(), flags), "{flags:?}");
        let header = std::fs::read(first.path().join("calc.h")).expect("calc.h");
        let again = std::fs::read(second.path().join("calc.h")).expect("calc.h");
        assert_eq!(header, again);
        // No directory of the build is in it.
        let home = std::env::var("HOME").unwrap_or_default();
        let temp = std::env::temp_dir().to_string_lossy().into_owned();
        let first_dir = first.path().to_string_lossy().into_owned();
        for path in [first_dir.as_str(), temp.as_str(), home.as_str()] {
            let path = path.trim_end_matches('/').as_bytes();
            let found = path.len() > 1 && bytes.windows(path.len()).any(|part| part == path);
            assert!(!found, "{flags:?}: the archive names {path:?}");
        }
    }
}

#[test]
fn the_archive_is_made_for_another_system_too() {
    for (target, kind, format) in [
        ("linux-x86_64", ArchiveKind::Gnu, object::BinaryFormat::Elf),
        ("linux-aarch64", ArchiveKind::Gnu, object::BinaryFormat::Elf),
        ("macos", ArchiveKind::Bsd, object::BinaryFormat::MachO),
        ("windows", ArchiveKind::Gnu, object::BinaryFormat::Coff),
    ] {
        let dir = tempfile::tempdir().expect("a directory");
        std::fs::create_dir(dir.path().join("out")).expect("a directory");
        let flags = ["--target", target, "-o", "out/libsmall.a"];
        let compiled = compile(dir.path(), &[("calc.ts", CALC)], &flags);
        assert!(compiled.status.success(), "{target}: {compiled:?}");
        assert!(dir.path().join("out/small.h").exists(), "{target}");
        let bytes = std::fs::read(dir.path().join("out/libsmall.a")).expect("the archive");
        let (found, object, listed) = contents(&bytes);
        assert_eq!(found, kind, "{target}");
        let file = object::File::parse(object).expect("an object");
        assert_eq!(file.format(), format, "{target}");
        let mut names = defined(object);
        if format == object::BinaryFormat::Coff {
            // Constants such as `__real@3ff0000000000000`, which the linker merges.
            names.retain(|name| !name.contains('@'));
        }
        assert_eq!(names, EXPORTS, "{target}");
        let prefix = if format == object::BinaryFormat::MachO {
            "_"
        } else {
            ""
        };
        let expected: Vec<String> = EXPORTS
            .iter()
            .map(|name| format!("{prefix}{name}"))
            .collect();
        assert_eq!(listed, expected, "{target}");
    }
}

/// Two keys are compared eight bytes at a time, as numbers with the first byte
/// highest.
const KEYS: &str = r#""use native"
import { type i32, type u32, type u64 } from "@perryts/native"

function first8(b: Uint8Array, i: u32): u64 {
  return (BigInt(b[i]) << 56n) | (BigInt(b[i + 1]) << 48n) | (BigInt(b[i + 2]) << 40n) | (BigInt(b[i + 3]) << 32n) |
    (BigInt(b[i + 4]) << 24n) | (BigInt(b[i + 5]) << 16n) | (BigInt(b[i + 6]) << 8n) | BigInt(b[i + 7])
}
export function differs(a: Uint8Array, b: Uint8Array, i: u32): boolean { return first8(a, i) !== first8(b, i) }
export function order(a: Uint8Array, ai: u32, an: u32, b: Uint8Array, bi: u32, bn: u32): i32 {
  const n: u32 = an < bn ? an : bn
  let i: u32 = 0
  while (i + 8 <= n) {
    const x = first8(a, ai + i), y = first8(b, bi + i)
    if (x !== y) return x < y ? -1 : 1
    i += 8
  }
  while (i < n) {
    const x = a[ai + i], y = b[bi + i]
    if (x !== y) return x - y
    i++
  }
  return an - bn
}
export function lowest(keys: Uint8Array, count: u32, size: u32): u32 {
  let at: u32 = 0
  for (let k: u32 = 1; k < count; k++) if (order(keys, k * size, size, keys, at * size, size) < 0) at = k
  return at
}
export function count(keys: Uint8Array, n: u32, size: u32, key: Uint8Array): u32 {
  let same: u32 = 0
  for (let k: u32 = 0; k < n; k++) if (order(keys, k * size, size, key, 0, key.length) === 0) same++
  return same
}
"#;

/// How many swaps of the bytes of a register ARM64 code has.
fn swaps(object: &[u8]) -> usize {
    use object::ObjectSection;
    let file = object::File::parse(object).expect("an object");
    let code = file
        .sections()
        .filter(|s| s.kind() == object::SectionKind::Text);
    let words = |section: object::Section| {
        let data = section.data().expect("the code");
        let words = data.as_chunks::<4>().0.iter();
        let words = words.map(|w| u32::from_le_bytes(*w));
        words.filter(|w| w & 0xffff_fc00 == 0xdac0_0c00).count()
    };
    code.map(words).sum()
}

#[test]
fn numbers_of_eight_bytes_are_compared_before_they_are_swapped() {
    let build = |source: &str, target: &str| {
        let dir = tempfile::tempdir().expect("a directory");
        let compiled = compile(dir.path(), &[("calc.ts", source)], &["--target", target]);
        assert!(compiled.status.success(), "{target}: {compiled:?}");
        std::fs::read(dir.path().join("libcalc.a")).expect("the archive")
    };
    for target in ["linux", "linux-aarch64", "macos"] {
        let bytes = build(KEYS, target);
        // Small enough now that LLVM inlines it into both loops.
        assert_eq!(calls_of(contents(&bytes).1, "order"), 0, "{target}");
    }
    // Whether two numbers are the same does not depend on the order.
    let differs = &KEYS[..KEYS
        .find("export function order")
        .expect("the second function")];
    for target in ["linux-aarch64", "macos"] {
        let bytes = build(differs, target);
        assert_eq!(swaps(contents(&bytes).1), 0, "{target}");
    }
}

/// `find` has a rare slow path that nothing else calls. `add` is not large
/// itself, but the functions it calls are, and nothing else calls them either.
const SLOW_STEPS: &str = r#""use native"
import { type u32 } from "@perryts/native"

export class Cache {
  places: Uint32Array | null = null
  owners: Uint32Array | null = null
  used: Uint32Array | null = null
  changed: Uint8Array | null = null
  memory: Uint8Array | null = null
  count: u32 = 0
  taken: u32 = 1
  hand: u32 = 1
  round: u32 = 1
  status: u32 = 0
}

export function find(c: Cache, key: u32): u32 {
  const place = c.places![key]
  if (place === 0) return add(c, key)
  c.used![place] = c.round
  return place * 4096
}

function add(c: Cache, key: u32): u32 {
  const place = freePlace(c)
  if (place === 0) return 0
  const status = fill(c, key, place * 4096)
  if (status !== 0) {
    c.status = status
    return 0
  }
  keep(c, key, place)
  return place * 4096
}

function keep(c: Cache, key: u32, place: u32): void {
  c.places![key] = place
  c.owners![place] = key
  c.used![place] = c.round
  c.changed![place] = 0
}

function fill(c: Cache, key: u32, at: u32): u32 {
  const memory = c.memory!
  if (at + 4096 > memory.length) return 1
  let h: u32 = key
  for (let i: u32 = 0; i < 4096; i++) {
    h = Math.imul(h ^ i, 16777619) >>> 0
    memory[at + i] = h & 255
  }
  for (let i: u32 = 1; i < 4096; i++) if (memory[at + i] < memory[at + i - 1]) memory[at + i] = h & 63
  return h === 0 ? 2 : 0
}

function freePlace(c: Cache): u32 {
  if (c.taken < c.count) return c.taken++
  const used = c.used!, changed = c.changed!
  for (let left: u32 = 2 * c.count; left > 0; left--) {
    const place = c.hand
    c.hand = place + 1 === c.count ? 1 : place + 1
    if (changed[place] !== 0 || used[place] === c.round) continue
    if (used[place] !== 0) {
      used[place] = 0
      continue
    }
    c.places![c.owners![place]] = 0
    return place
  }
  c.status = 3
  return 0
}

export function sum(c: Cache, rows: u32): u32 {
  let s: u32 = 0
  for (let i: u32 = 0; i < rows; i++) {
    const at = find(c, i & 63)
    if (at === 0) break
    s = (s + c.memory![at + (i & 4095)]) >>> 0
  }
  return s
}
export function first(c: Cache, rows: u32): u32 {
  for (let i: u32 = 0; i < rows; i++) if (c.memory![find(c, i)] === 7) return i
  return rows
}
"#;

/// `frameOf` has a rare slow path that nothing else calls.
const SLOW_PATH: &str = r#""use native"
import { type u32 } from "@perryts/native"

function load(table: Uint32Array, n: u32): u32 {
  let h: u32 = n
  for (let i: u32 = 0; i < table.length; i++) {
    h = Math.imul(h ^ table[i], 16777619) >>> 0
    if ((h & 7) === 3) h = (h + Math.imul(i, 31)) >>> 0
    else if ((h & 7) === 5) h = (h ^ (h >>> 13)) >>> 0
    else if ((h & 63) === 9) table[i] = h
  }
  for (let i: u32 = 0; i < table.length; i++) if (table[i] > h) table[i] = (table[i] - h) >>> 0
  for (let i: u32 = 1; i < table.length; i++) {
    const row = table[i]
    let k = i
    for (; k > 0 && table[k - 1] > row; k--) table[k] = table[k - 1]
    table[k] = row
  }
  for (let i: u32 = 1; i < table.length; i++) {
    if (table[i] === table[i - 1]) table[i] = (h ^ i) >>> 0
    else if (table[i] < 9) h = (h + table[i - 1]) >>> 0
    else if ((table[i] & 1) === 0) table[i - 1] = (table[i] >>> 1) ^ h
  }
  table[n] = (h % 1000) + 1
  return table[n]
}
export function frameOf(table: Uint32Array, stamp: Uint32Array, n: u32): u32 {
  const frame = table[n]
  if (frame === 0) return load(table, n)
  stamp[frame & 7] = n
  return frame * 3
}
export function scan(table: Uint32Array, stamp: Uint32Array, rows: u32): u32 {
  let s: u32 = 0
  for (let i: u32 = 0; i < rows; i++) s = (s + frameOf(table, stamp, i & 7)) >>> 0
  return s
}
export function twice(table: Uint32Array, stamp: Uint32Array, rows: u32): u32 {
  let s: u32 = 0
  for (let i: u32 = 0; i < rows; i++) s = (s ^ frameOf(table, stamp, (i * 3) & 7)) >>> 0
  return s
}
"#;

/// `next` is not small, and a rare part of it is a call of a large function
/// that nothing else calls.
const SLOW_PART: &str = r#""use native"
import { alloc, type i32, type u32, u32 as word } from "@perryts/native"

class Cursor {
  page: Uint8Array | null = null
  cells: u32 = 0
  cell: u32 = 0
  at: u32 = 0
  left: u32 = 0
  key: u32 = 0
  size: u32 = 0
  isDone: boolean = false
}

function step(c: Cursor, pages: Uint8Array): i32 {
  using path = alloc(word, 16)
  let depth: u32 = 0, at: u32 = c.at
  while (at !== 0 && depth < 16) {
    path[depth++] = at
    at = pages[at] * 256
  }
  while (depth > 0) {
    depth--
    const page = path[depth]
    for (let i: u32 = 1; i < 255; i++) {
      if (pages[page + i] > pages[page + i + 1]) {
        c.at = page + i
        c.key = Math.imul(c.key ^ pages[page + i], 16777619) >>> 0
      } else if ((pages[page + i] & 7) === 3) c.size = pages[page + i + 1]
      else if (pages[page + i] === 9) pages[page] = i
    }
    if (c.at !== page) {
      c.cells = pages[page + 1] | (pages[page + 2] << 8)
      c.cell = 0
      c.left = c.cells
      return 1
    }
  }
  c.isDone = true
  return 0
}
export function next(c: Cursor, pages: Uint8Array): i32 {
  if (c.isDone) return 0
  const cell = c.cell + 1
  if (cell >= c.cells) return step(c, pages)
  const page = c.page!
  const slot = 16 + cell * 2
  if (slot + 2 > page.length) return -1
  const at = page[slot] * 256 + page[slot + 1]
  if (at + 8 > page.length || at < 16) return -2
  const size = page[at + 1] * 256 + page[at]
  const key = Math.imul(c.key ^ page[at + 2], 16777619) >>> 0
  if (size > 4000 || at + 8 + size > page.length) return -3
  c.cell = cell
  c.at = at + 8
  c.size = size
  c.key = key
  c.left--
  return 1
}
export function count(c: Cursor, pages: Uint8Array): u32 {
  let rows: u32 = 0
  while (next(c, pages) > 0) rows++
  return rows
}
export function sum(c: Cursor, pages: Uint8Array): u32 {
  let s: u32 = 0
  while (next(c, pages) > 0) s = (s + c.size) >>> 0
  return s
}
"#;

/// How many calls the code has of the function with this name.
fn calls_of(object: &[u8], name: &str) -> usize {
    use object::{ObjectSection, RelocationTarget};
    let file = object::File::parse(object).expect("an object");
    let code = file
        .sections()
        .filter(|s| s.kind() == object::SectionKind::Text);
    let is_it = |target: RelocationTarget| {
        let RelocationTarget::Symbol(symbol) = target else {
            return false;
        };
        let symbol = file.symbol_by_index(symbol).expect("a symbol");
        symbol.name().unwrap_or("").trim_start_matches('_') == name
    };
    code.map(|section| {
        let calls = section.relocations().filter(|(_, r)| is_it(r.target()));
        calls.count()
    })
    .sum()
}

#[test]
fn a_function_with_a_large_slow_path_is_inlined() {
    for target in ["linux", "linux-aarch64", "macos"] {
        for (source, name) in [
            (SLOW_PATH, "frameOf"),
            (SLOW_STEPS, "find"),
            (SLOW_PART, "next"),
        ] {
            let dir = tempfile::tempdir().expect("a directory");
            let compiled = compile(dir.path(), &[("calc.ts", source)], &["--target", target]);
            assert!(compiled.status.success(), "{target}: {compiled:?}");
            let bytes = std::fs::read(dir.path().join("libcalc.a")).expect("the archive");
            let (_, object, _) = contents(&bytes);
            assert_eq!(calls_of(object, name), 0, "{target} {name}");
        }
    }
}

#[test]
fn what_a_shared_library_refuses_an_archive_refuses() {
    let refusal = |files: &[(&str, &str)], flags: &[&str]| {
        let dir = tempfile::tempdir().expect("a directory");
        let compiled = compile(dir.path(), files, flags);
        assert!(!compiled.status.success(), "{files:?} compiled");
        assert!(!dir.path().join("libcalc.a").exists());
        assert!(!dir.path().join("calc.h").exists());
        String::from_utf8_lossy(&compiled.stderr).into_owned()
    };
    let one = "\"use native\"\nexport function one(): number { return 1 }\n";
    let message = refusal(&[("calc.ts", one)], &["--target", "web"]);
    assert!(
        message.contains("--output-type cstaticlib needs native mode"),
        "{message}"
    );
    let regular = "export function plus(x: number): number { return x + 1 }\n";
    let calc = "\"use native\"\nimport { plus } from \"./regular.ts\"\n\
        export function f(x: number): number { return plus(x) }\n";
    let message = refusal(&[("regular.ts", regular), ("calc.ts", calc)], &[]);
    assert!(
        message.contains("a C library is made of native files only"),
        "{message}"
    );
    let message = refusal(
        &[(
            "calc.ts",
            "\"use native\"\nexport function register(): number { return 1 }\n",
        )],
        &[],
    );
    assert!(
        message.contains("`register` is a keyword of C"),
        "{message}"
    );
    let message = refusal(
        &[("calc.ts", "\"use native\"\nexport const LIMIT = 64\n")],
        &[],
    );
    assert!(message.contains("exports no function"), "{message}");
}

#[test]
fn without_linking_the_object_is_written_as_for_a_shared_library() {
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), &[("calc.ts", CALC)], &["--no-link"]);
    assert!(compiled.status.success(), "{compiled:?}");
    let object = std::fs::read(dir.path().join("calc.o")).expect("calc.o");
    assert_eq!(defined(&object), EXPORTS);
    assert!(dir.path().join("calc.h").exists());
    assert!(!dir.path().join("libcalc.a").exists());
    // It is the object the archive holds.
    let bytes = archive(dir.path(), &[]);
    let (_, member, _) = contents(&bytes);
    assert!(member.starts_with(&object));
}

const FILES: &str = include_str!("../../../packages/perry-native/test/programs/files.ts");
const FILES_CALLER: &str = include_str!("fixtures/native_c/caller.c");
const FILES_EXPECTED: &str = include_str!("fixtures/native_c/expected.txt");

#[test]
fn an_archive_calls_c_functions() {
    if !has_tool("cc") {
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), &[("calc.ts", FILES)], &[]);
    assert!(compiled.status.success(), "{compiled:?}");
    std::fs::write(dir.path().join("main.c"), FILES_CALLER).expect("write the program");
    let warnings = ["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"];
    let built = Command::new("cc")
        .current_dir(dir.path())
        .args(warnings)
        .args(["-O1", "main.c", "libcalc.a", "-lm", "-o", "main_c"])
        .output()
        .expect("run cc");
    assert!(built.status.success(), "{built:?}");
    let scratch = dir.path().join("scratch");
    std::fs::create_dir_all(&scratch).expect("a folder for the file");
    let ran = Command::new(dir.path().join("main_c"))
        .arg(&scratch)
        .output()
        .expect("run the program");
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), FILES_EXPECTED);
    assert_eq!(std::fs::read_dir(&scratch).expect("the folder").count(), 0);
}

/// Places of two neighbouring numbers, each a computed one.
const NEIGHBOURS: &str = r#""use native"
import { type i32, type u32 } from "@perryts/native"
function r16(b: Uint8Array, i: u32): u32 { return b[i] | (b[i + 1] << 8) }
export function sum(b: Uint8Array, i: u32, j: u32): u32 { return b[i + j] | (b[i + j + 1] << 8) }
export function local(b: Uint8Array, i: u32, j: u32): u32 { const p: u32 = i + j; return b[p] | (b[p + 1] << 8) }
export function fromSigned(b: Uint8Array, i: i32): u32 { return b[i] | (b[i + 1] << 8) }
export function four(b: Uint8Array, i: i32): u32 {
  return (b[i] | (b[i + 1] << 8) | (b[i + 2] << 16) | (b[i + 3] << 24)) >>> 0
}
export function before(b: Uint8Array, i: u32): u32 { return b[i - 2] | (b[i - 1] << 8) }
export function twice(b: Uint8Array, i: u32): u32 { return b[2 * i] | (b[2 * i + 1] << 8) }
export function page(b: Uint8Array, p: u32): u32 { const at = p * 16384 + 24; return b[at] | (b[at + 1] << 8) }
export function through(b: Uint8Array, p: u32): u32 { return r16(b, p + r16(b, p + 32) + 4) }
"#;

/// The instructions of an ARM64 object that load one byte.
fn byte_loads(object: &[u8]) -> usize {
    use object::ObjectSection;
    let file = object::File::parse(object).expect("an object");
    let code = file
        .sections()
        .filter(|s| s.kind() == object::SectionKind::Text);
    code.map(|section| {
        let data = section.data().expect("the code");
        let words = data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        // `ldrb` with a fixed offset and with a register, and `ldurb`.
        let is_byte = |w: &u32| {
            w & 0xffc0_0000 == 0x3940_0000
                || w & 0xffe0_0c00 == 0x3860_0800
                || w & 0xffe0_0c00 == 0x3840_0000
        };
        words.filter(is_byte).count()
    })
    .sum()
}

#[test]
fn neighbouring_bytes_are_loaded_together() {
    let wraps = "\"use native\"
import { type u32 } from \"@perryts/native\"
export function wraps(b: Uint8Array, i: u32): u32 { return b[i] | (b[(i + 1) >>> 0] << 8) }
";
    for target in ["linux-aarch64", "macos"] {
        for (source, expected) in [(NEIGHBOURS, 0), (wraps, 2)] {
            let dir = tempfile::tempdir().expect("a directory");
            let compiled = compile(dir.path(), &[("calc.ts", source)], &["--target", target]);
            assert!(compiled.status.success(), "{target}: {compiled:?}");
            let bytes = std::fs::read(dir.path().join("libcalc.a")).expect("the archive");
            let (_, object, _) = contents(&bytes);
            assert_eq!(byte_loads(object), expected, "{target}\n{source}");
        }
    }
}
