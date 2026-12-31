//! `--output-type cdylib` and `cstaticlib` on Windows: a DLL with its import
//! library, and a static one, that C programs link and call.

#![cfg(windows)]

use object::Object;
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

fn compile(dir: &Path, source: &str, output_type: &str) -> Output {
    std::fs::write(dir.join("calc.ts"), source).expect("write the source");
    install_memory_package(dir);
    Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args(["compile", "calc.ts", "--output-type", output_type])
        .arg("--no-cache")
        .output()
        .expect("run perry compile")
}

/// Memory of the C library, a function of Windows, `memcpy` and `fmod`.
const CALC: &str = r#""use native"
import { alloc, free, type u32, u8 } from "@perryts/native"

declare function GetCurrentProcessId(): u32
class Counter { count: u32 = 0 }
function inside(x: u32): u32 { return x + 1 }

export const LIMIT = 64
export function next(x: u32): u32 { return inside(x) }
export function rest(a: number, b: number): number { return a % b }
export function counterNew(): Counter { return new Counter() }
export function counterBump(counter: Counter): u32 { counter.count++; return counter.count }
export function counterFree(counter: Counter): void { free(counter) }
export function copied(from: Uint8Array): u32 {
  const to = alloc(u8, from.length)
  to.set(from)
  let sum: u32 = 0
  for (let i = 0; i < to.length; i++) sum += to[i]
  free(to)
  return sum
}
export function process(): u32 { return GetCurrentProcessId() }
"#;

const EXPORTS: [&str; 7] = [
    "copied",
    "counterBump",
    "counterFree",
    "counterNew",
    "next",
    "process",
    "rest",
];

const PROGRAM: &str = r#"#include "calc.h"
#include <stdio.h>
#include <string.h>

__declspec(dllimport) unsigned long __stdcall GetCurrentProcessId(void);

int main(void) {
  struct Counter *counter = counterNew();
  counterBump(counter);
  uint32_t bumped = counterBump(counter);
  counterFree(counter);
  uint8_t bytes[1000];
  memset(bytes, 3, sizeof bytes);
  printf("%u %g %u %u %d %d\n", next(41), rest(7.5, 2), bumped, copied(bytes, 1000), LIMIT,
         process() == GetCurrentProcessId());
  return 0;
}
"#;

/// Links `PROGRAM` with `library` and returns what it prints; `None` where
/// there is no clang.
fn run_c(dir: &Path, library: &str) -> Option<String> {
    std::fs::write(dir.join("main.c"), PROGRAM).expect("write the program");
    let built = Command::new("clang")
        .current_dir(dir)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "main.c", library])
        .args(["-o", "main_c.exe"])
        .output();
    let Ok(built) = built else {
        eprintln!("skipped: there is no `clang` here");
        return None;
    };
    assert!(built.status.success(), "{library}: {built:?}");
    let ran = Command::new(dir.join("main_c.exe"))
        .output()
        .expect("run the program");
    assert_eq!(ran.status.code(), Some(0), "{library}: {ran:?}");
    Some(String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"))
}

#[test]
fn a_c_program_calls_the_dll_through_its_import_library() {
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), CALC, "cdylib");
    assert!(compiled.status.success(), "{compiled:?}");
    let bytes = std::fs::read(dir.path().join("calc.dll")).expect("calc.dll");
    let library = object::File::parse(&*bytes).expect("a library");
    let exports = library.exports().expect("the exports");
    let mut names: Vec<String> = exports
        .map(|export| match export.expect("an export").name() {
            object::read::NameOrOrdinal::Name(name) => String::from_utf8_lossy(name).into_owned(),
            other => panic!("an export without a name: {other:?}"),
        })
        .collect();
    names.sort();
    assert_eq!(names, EXPORTS);
    // Every Windows 10 has these: the program needs no redistributable.
    for import in library.imports().expect("the imports") {
        let import = import.expect("an import");
        let name = String::from_utf8_lossy(import.library()).to_lowercase();
        assert!(
            name == "kernel32.dll" || name.starts_with("api-ms-win-crt-"),
            "{name}"
        );
    }
    if let Some(printed) = run_c(dir.path(), "calc.dll.lib") {
        assert_eq!(printed, "42 1.5 2 3000 64 1\n");
    }
}

#[test]
fn a_c_program_links_the_static_library() {
    let dir = tempfile::tempdir().expect("a directory");
    let compiled = compile(dir.path(), CALC, "cstaticlib");
    assert!(compiled.status.success(), "{compiled:?}");
    if let Some(printed) = run_c(dir.path(), "calc.lib") {
        assert_eq!(printed, "42 1.5 2 3000 64 1\n");
    }
}

#[test]
fn a_function_that_windows_does_not_have_is_named_with_its_line() {
    let dir = tempfile::tempdir().expect("a directory");
    let source = "\"use native\"\nimport { type i32 } from \"@perryts/native\"\n\
                  declare function noSuchFunction(x: i32): i32\n\
                  export function f(x: i32): i32 { return noSuchFunction(x) }\n";
    let compiled = compile(dir.path(), source, "cdylib");
    assert!(!compiled.status.success(), "{compiled:?}");
    let errors = String::from_utf8_lossy(&compiled.stderr);
    assert!(errors.contains("`noSuchFunction` is declared"), "{errors}");
    assert!(errors.contains("calc.ts:3:"), "{errors}");
}
