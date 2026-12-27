//! The compiler driver that links a program built with `--native-sanitize`.
//! The library of a sanitizer comes with clang, and clang's `-fsanitize=`
//! puts it into the program, so clang links instead of `cc`.

use anyhow::{Result, bail};
use perry_codegen::native_mode::Sanitizer;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The directory a clang keeps its own libraries in; `None` for a driver that
/// is no clang.
fn library_directory(driver: &Path) -> Option<PathBuf> {
    let output = Command::new(driver)
        .arg("--print-runtime-dir")
        .output()
        .ok()?;
    let directory = String::from_utf8(output.stdout).ok()?;
    let directory = directory.trim();
    (output.status.success() && !directory.is_empty()).then(|| PathBuf::from(directory))
}

/// Whether a file of clang's is the library of this sanitizer:
/// `libclang_rt.tsan-x86_64.a`, `libclang_rt.tsan.a` or
/// `libclang_rt.tsan_osx_dynamic.dylib`, by system.
fn is_library_of(sanitizer: Sanitizer, file: &str) -> bool {
    let start = match sanitizer {
        Sanitizer::Thread => "libclang_rt.tsan",
        Sanitizer::Address => "libclang_rt.asan",
    };
    let rest = file.strip_prefix(start);
    rest.is_some_and(|rest| rest.starts_with(['-', '.', '_']))
}

fn has_library(driver: &Path, sanitizer: Sanitizer) -> bool {
    let files = library_directory(driver).and_then(|directory| std::fs::read_dir(directory).ok());
    files.into_iter().flatten().flatten().any(|file| {
        let name = file.file_name();
        is_library_of(sanitizer, &name.to_string_lossy())
    })
}

/// The driver for a program whose native code this sanitizer watches: the
/// clang that compiles for Perry, whose library is of the same LLVM as the
/// calls in the object, or else `cc` where it is a clang.
pub(super) fn driver(sanitizer: Sanitizer) -> Result<Command> {
    let candidates = [
        perry_codegen::linker::find_clang(),
        Some(PathBuf::from("cc")),
    ];
    for candidate in candidates.into_iter().flatten() {
        if has_library(&candidate, sanitizer) {
            let mut command = Command::new(candidate);
            command.arg(sanitizer.clang_flag());
            return Ok(command);
        }
    }
    bail!(
        "--native-sanitize {name} needs clang and its sanitizer libraries to link the program, \
         and neither `clang` nor `cc` is a clang that has the one for `{name}`. Install clang \
         with its runtime libraries (compiler-rt), or set PERRY_LLVM_CLANG to a clang that has \
         them.",
        name = sanitizer.name()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_of_a_sanitizer_is_known_by_its_name() {
        for name in [
            "libclang_rt.tsan-x86_64.a",
            "libclang_rt.tsan.a",
            "libclang_rt.tsan_osx_dynamic.dylib",
        ] {
            assert!(is_library_of(Sanitizer::Thread, name), "{name}");
            assert!(!is_library_of(Sanitizer::Address, name), "{name}");
        }
        for name in [
            "libclang_rt.asan-aarch64.a",
            "libclang_rt.asan_osx_dynamic.dylib",
        ] {
            assert!(is_library_of(Sanitizer::Address, name), "{name}");
            assert!(!is_library_of(Sanitizer::Thread, name), "{name}");
        }
        for name in [
            "libclang_rt.builtins-x86_64.a",
            "libclang_rt.tsanx.a",
            "libtsan.so",
        ] {
            assert!(!is_library_of(Sanitizer::Thread, name), "{name}");
        }
    }

    #[test]
    fn a_driver_that_is_no_clang_has_no_library() {
        let missing = Path::new("no-such-compiler-driver");
        assert_eq!(library_directory(missing), None);
        for sanitizer in Sanitizer::ALL {
            assert!(!has_library(missing, sanitizer));
        }
    }
}
