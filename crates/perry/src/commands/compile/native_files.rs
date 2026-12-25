//! Files that start with `"use native"`: together they get one object file, and
//! the modules regular files import only call into that object.

use super::collect_modules::ModuleWalk;
use super::types::CompilationContext;
use anyhow::{anyhow, bail, Context, Result};
use object::{Object, ObjectSymbol};
use perry_api_manifest::{NativeAbiType, NativeHandleAbi, NativeHandleThreadAffinity};
use perry_hir::native_mode::{self, ir::Scalar, EntryType, SourceFile};
use perry_parser::reads;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) type NativeFiles = BTreeMap<PathBuf, NativeFile>;

#[derive(Clone)]
pub(crate) struct NativeFile {
    /// The file as lowered, before the transforms for regular code.
    module: perry_hir::Module,
    prefix: String,
}

/// The digest of the files as lowered.
pub(crate) fn digest(files: &NativeFiles) -> reads::Digest {
    let files = files.iter().map(|(path, file)| {
        let module = perry_hir::stable_hash::hash_module(&file.module);
        (path, module, &file.prefix)
    });
    reads::digest_of(&files.collect::<Vec<_>>())
}

/// The LLVM triple native files are compiled for; `None` where they are compiled
/// as regular TypeScript, which gives the same results.
fn native_triple(target: Option<&str>) -> Option<String> {
    let triple = match target {
        Some(name) => perry_codegen::resolve_target_triple(name)?,
        None => perry_codegen::linker::host_triple(),
    };
    let is_supported = ["arm64-", "aarch64-", "x86_64-"]
        .iter()
        .any(|arch| triple.starts_with(arch));
    is_supported.then_some(triple)
}

/// An error with a source position, shown as a lowering error is.
fn located(error: anyhow::Error, path: &Path) -> anyhow::Error {
    let Ok(source) = reads::read_to_string(path) else {
        return error;
    };
    let name = path.to_string_lossy();
    match crate::commands::lower_diagnostic::render_compile_lower_error(&error, &name, &source) {
        Some(rendered) => anyhow!("{rendered}"),
        None => error,
    }
}

/// Takes a native file out of regular compilation, right after it is lowered.
pub(crate) fn collect(
    path: &Path,
    module: &mut perry_hir::Module,
    ctx: &mut ModuleWalk<'_>,
    target: Option<&str>,
) -> Result<()> {
    if module.native_mode.is_none() {
        return Ok(());
    }
    if native_triple(target).is_none() {
        eprintln!(
            "note: {} is compiled as regular TypeScript: there is no native mode for {} yet",
            path.display(),
            target.unwrap_or("this system")
        );
        module.native_mode = None;
        return Ok(());
    }
    let mut prefix = perry_codegen::symbol_names::module_prefix(&module.name);
    let is_taken = |prefix: &str| {
        let mut others = ctx
            .view
            .native_files()
            .iter()
            .filter(|(other, _)| *other != path);
        others.any(|(_, file)| file.prefix == prefix)
    };
    while is_taken(&prefix) {
        prefix.push('_');
    }
    let original = native_mode::native_module(module);
    let symbol = |name: &str| perry_codegen::native_mode::symbol(&prefix, name);
    native_mode::call_native_object(module, &symbol).map_err(|error| located(error, path))?;
    ctx.out.native_files.insert(
        path.to_path_buf(),
        NativeFile {
            module: original,
            prefix,
        },
    );
    Ok(())
}

fn scalar_abi(ty: Scalar) -> NativeAbiType {
    match ty {
        Scalar::Bool => NativeAbiType::Bool,
        Scalar::U8 => NativeAbiType::U8,
        Scalar::U16 => NativeAbiType::U16,
        Scalar::U32 => NativeAbiType::U32,
        Scalar::U64 => NativeAbiType::BigU64,
        Scalar::I8 => NativeAbiType::I8,
        Scalar::I16 => NativeAbiType::I16,
        Scalar::I32 => NativeAbiType::I32,
        Scalar::I64 => NativeAbiType::BigI64,
        Scalar::F32 => NativeAbiType::F32,
        Scalar::F64 => NativeAbiType::F64,
        _ => unreachable!("an entry names the class of an object or an array"),
    }
}

/// The runtime's number for the typed array class with these elements.
fn array_kind(element: Scalar) -> u8 {
    match element {
        Scalar::I8 => perry_hir::TYPED_ARRAY_KIND_INT8,
        Scalar::U8 => perry_hir::TYPED_ARRAY_KIND_UINT8,
        Scalar::I16 => perry_hir::TYPED_ARRAY_KIND_INT16,
        Scalar::U16 => perry_hir::TYPED_ARRAY_KIND_UINT16,
        Scalar::I32 => perry_hir::TYPED_ARRAY_KIND_INT32,
        Scalar::U32 => perry_hir::TYPED_ARRAY_KIND_UINT32,
        Scalar::F32 => perry_hir::TYPED_ARRAY_KIND_FLOAT32,
        Scalar::F64 => perry_hir::TYPED_ARRAY_KIND_FLOAT64,
        Scalar::I64 => perry_hir::TYPED_ARRAY_KIND_BIGINT64,
        Scalar::U64 => perry_hir::TYPED_ARRAY_KIND_BIGUINT64,
        _ => unreachable!("an array of numbers"),
    }
}

/// Names the line and column of a position in this file.
fn place_in(path: &Path) -> Box<dyn Fn(u32) -> String> {
    let text = reads::read_to_string(path).unwrap_or_default();
    let mut lines = vec![0];
    lines.extend(text.match_indices('\n').map(|(at, _)| at + 1));
    let folder = std::env::current_dir().ok();
    let name = folder.and_then(|folder| path.strip_prefix(folder).ok().map(Path::to_path_buf));
    let name = name.unwrap_or_else(|| path.to_path_buf());
    Box::new(move |position| {
        // The parser counts bytes from 1.
        let at = (position as usize).saturating_sub(1);
        let line = lines.partition_point(|start| *start <= at);
        let column = at - lines[line - 1] + 1;
        format!("{}:{line}:{column}", name.display())
    })
}

fn sources(ctx: &CompilationContext) -> Vec<SourceFile<'_>> {
    let file_of = |import: &perry_hir::Import| {
        let target = Path::new(import.resolved_path.as_deref()?);
        ctx.native_files.keys().position(|path| path == target)
    };
    ctx.native_files
        .iter()
        .map(|(path, file)| SourceFile {
            module: &file.module,
            symbol: Box::new(|name| perry_codegen::native_mode::symbol(&file.prefix, name)),
            imports: file.module.imports.iter().map(file_of).collect(),
            place: ctx.native_debug.then(|| place_in(path)),
        })
        .collect()
}

fn located_in(ctx: &CompilationContext, (file, error): native_mode::FileError) -> anyhow::Error {
    match ctx.native_files.keys().nth(file) {
        Some(path) => located(error, path),
        None => error,
    }
}

/// How regular code calls the native functions of the program.
pub(crate) fn signatures(
    ctx: &CompilationContext,
) -> Result<Vec<(String, Vec<NativeAbiType>, NativeAbiType)>> {
    let entries = native_mode::entries(&sources(ctx)).map_err(|error| located_in(ctx, error))?;
    let prefixes: Vec<&String> = ctx.native_files.values().map(|file| &file.prefix).collect();
    let abi_type = |ty: &EntryType| match ty {
        EntryType::Scalar(ty) => scalar_abi(*ty),
        EntryType::Numbers { element, nullable } => NativeAbiType::NumberArray {
            kind: array_kind(*element),
            nullable: *nullable,
        },
        EntryType::Object {
            file,
            class,
            nullable,
        } => {
            let mut abi = NativeHandleAbi::borrowed(Some(format!("{}.{class}", prefixes[*file])));
            abi.nullable = *nullable;
            abi.thread = NativeHandleThreadAffinity::Creator;
            abi.debug_name = class.clone();
            NativeAbiType::NativeObject(abi)
        }
    };
    Ok(entries
        .iter()
        .map(|entry| {
            (
                entry.symbol.clone(),
                entry.params.iter().map(abi_type).collect(),
                entry.result.as_ref().map_or(NativeAbiType::Void, abi_type),
            )
        })
        .collect())
}

/// Compiles the native files and returns their object file, if there are any.
pub(crate) fn write_object(
    ctx: &CompilationContext,
    target: Option<&str>,
    directory: &Path,
) -> Result<Option<PathBuf>> {
    if ctx.native_files.is_empty() {
        return Ok(None);
    }
    let triple = native_triple(target).context("native files for a system without native mode")?;
    if ctx.native_debug && triple.contains("windows") {
        bail!("--native-debug is not available for Windows yet");
    }
    let module =
        native_mode::lower_program(&sources(ctx)).map_err(|error| located_in(ctx, error))?;
    let ir = perry_codegen::native_mode::emit(&module, &triple);
    let object =
        perry_codegen::linker::compile_native_mode_object(ir, target.and(Some(triple.as_str())))
            .context("compiling the native files")?;
    check_symbols(&object, ctx.native_debug)?;
    let path = directory.join("perry_native_files.o");
    std::fs::write(&path, object).with_context(|| format!("writing {}", path.display()))?;
    reads::note_written(&path);
    Ok(Some(path))
}

/// What the C library or the compiler's own library may provide. LLVM makes
/// calls of `bzero` and `memset_pattern16` out of loops on Apple systems, and
/// Windows objects name `_fltused` when they use floating point.
const C_FUNCTIONS: [&str; 19] = [
    "malloc",
    "calloc",
    "free",
    "memcpy",
    "memset",
    "memmove",
    "bzero",
    "memset_pattern16",
    "fmod",
    "floor",
    "ceil",
    "trunc",
    "fmodf",
    "floorf",
    "ceilf",
    "truncf",
    "__floattidf",
    "__floatuntidf",
    "_fltused",
];

/// What the memory of a debug build needs as well.
const DEBUG_FUNCTIONS: [&str; 4] = ["realloc", "atexit", "exit", "dprintf"];

/// Native code calls only native code: anything else an object needs would
/// bring in the runtime.
fn check_symbols(object: &[u8], is_debug: bool) -> Result<()> {
    let object = object::File::parse(object)?;
    let is_macho = object.format() == object::BinaryFormat::MachO;
    for symbol in object.symbols().filter(|symbol| symbol.is_undefined()) {
        let name = symbol.name()?;
        let name = match is_macho {
            true => name.strip_prefix('_').unwrap_or(name),
            false => name,
        };
        let is_known = name.is_empty()
            || C_FUNCTIONS.contains(&name)
            || (is_debug && DEBUG_FUNCTIONS.contains(&name));
        if !is_known {
            bail!("native code must not need `{name}`; this is an error in Perry");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::native_triple;

    #[test]
    fn names_of_64_bit_targets_have_native_mode() {
        for name in [
            "linux",
            "linux-aarch64",
            "macos",
            "ios",
            "android",
            "windows",
        ] {
            assert!(native_triple(Some(name)).is_some(), "{name}");
        }
        assert!(native_triple(None).is_some());
    }

    #[test]
    fn a_web_page_has_no_native_mode() {
        assert_eq!(native_triple(Some("web")), None);
    }
}
