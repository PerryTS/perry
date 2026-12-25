//! Files that start with `"use native"`: each gets an object file of its own,
//! and the module regular files import only calls into that object.

use super::types::CompilationContext;
use anyhow::{anyhow, bail, Context, Result};
use object::{Object, ObjectSymbol};
use perry_api_manifest::NativeAbiType;
use perry_hir::native_mode::{self, ir::Scalar, Import, Interface};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) type NativeFiles = BTreeMap<PathBuf, NativeFile>;

pub(crate) struct NativeFile {
    /// The file as lowered, before the transforms for regular code.
    module: perry_hir::Module,
    prefix: String,
    interface: Interface,
    /// The functions regular code calls.
    entries: Vec<Import>,
}

/// Native mode is not finished: without this variable a native file is only
/// checked, and then compiled as regular TypeScript.
fn is_enabled() -> bool {
    std::env::var_os("PERRY_NATIVE_MODE").is_some_and(|value| value == "1")
}

/// An error with a source position, shown as a lowering error is.
fn located(error: anyhow::Error, path: &Path) -> anyhow::Error {
    let Ok(source) = std::fs::read_to_string(path) else {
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
    ctx: &mut CompilationContext,
) -> Result<()> {
    if module.native_mode.is_none() {
        return Ok(());
    }
    if !is_enabled() {
        module.native_mode = None;
        return Ok(());
    }
    let mut prefix = perry_codegen::symbol_names::module_prefix(&module.name);
    let is_taken = |prefix: &str| {
        let mut others = ctx.native_files.iter().filter(|(other, _)| *other != path);
        others.any(|(_, file)| file.prefix == prefix)
    };
    while is_taken(&prefix) {
        prefix.push('_');
    }
    let original = native_mode::native_module(module);
    let symbol = |name: &str| perry_codegen::native_mode::symbol(&prefix, name);
    let interface =
        native_mode::interface(&original, &symbol).map_err(|error| located(error, path))?;
    let entries =
        native_mode::call_native_object(module, &symbol).map_err(|error| located(error, path))?;
    ctx.native_files.insert(
        path.to_path_buf(),
        NativeFile {
            module: original,
            prefix,
            interface,
            entries,
        },
    );
    Ok(())
}

fn abi_type(ty: Scalar) -> NativeAbiType {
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
        Scalar::Pointer(_) => unreachable!("an object stays inside its file"),
    }
}

/// How regular code calls the native functions of the program.
pub(crate) fn signatures(
    ctx: &CompilationContext,
) -> Vec<(String, Vec<NativeAbiType>, NativeAbiType)> {
    let entries = ctx.native_files.values().flat_map(|file| &file.entries);
    entries
        .map(|entry| {
            (
                entry.symbol.clone(),
                entry.params.iter().map(|ty| abi_type(*ty)).collect(),
                entry.result.map_or(NativeAbiType::Void, abi_type),
            )
        })
        .collect()
}

/// Compiles every native file and returns its object files.
pub(crate) fn write_objects(
    ctx: &CompilationContext,
    target: Option<&str>,
    directory: &Path,
) -> Result<Vec<PathBuf>> {
    let mut objects = Vec::new();
    for (path, file) in &ctx.native_files {
        let triple = target
            .map(str::to_string)
            .unwrap_or_else(perry_codegen::linker::host_triple);
        let is_supported = ["arm64-", "aarch64-", "x86_64-"]
            .iter()
            .any(|arch| triple.starts_with(arch));
        if !is_supported {
            bail!(
                "{}: a native file cannot be compiled for {triple} yet",
                path.display()
            );
        }
        let resolve = |import: &perry_hir::Import| {
            let target = import.resolved_path.as_deref()?;
            let file = ctx.native_files.get(Path::new(target))?;
            Some(&file.interface)
        };
        let module = native_mode::lower_module(&file.module, &resolve)
            .map_err(|error| located(error, path))?;
        let ir = perry_codegen::native_mode::emit(&module, &file.prefix, &triple);
        let object = perry_codegen::linker::compile_native_mode_object(ir, target)
            .with_context(|| format!("compiling the native file {}", path.display()))?;
        check_symbols(&object, &module.imports)
            .with_context(|| format!("the native file {}", path.display()))?;
        let name = format!("{}.native.o", file.prefix);
        let object_path = directory.join(name);
        std::fs::write(&object_path, object)
            .with_context(|| format!("writing {}", object_path.display()))?;
        objects.push(object_path);
    }
    Ok(objects)
}

/// What the C library or the compiler's own library may provide.
const C_FUNCTIONS: [&str; 9] = [
    "malloc", "free", "memcpy", "memset", "memmove", "fmod", "floor", "ceil", "trunc",
];

/// Native code calls only native code: anything else an object needs would
/// bring in the runtime.
fn check_symbols(object: &[u8], imports: &[Import]) -> Result<()> {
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
            || imports.iter().any(|import| import.symbol == name);
        if !is_known {
            bail!("native code must not need `{name}`; this is an error in Perry");
        }
    }
    Ok(())
}
