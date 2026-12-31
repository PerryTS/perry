//! Files that start with `"use native"`: together they get one object file, and
//! the modules regular files import only call into that object.

use super::collect_modules::ModuleWalk;
use super::types::{CompilationContext, CompileArgs};
use anyhow::{Context, Result, anyhow, bail};
use object::{Object, ObjectSymbol};
use perry_api_manifest::{NativeAbiType, NativeHandleAbi, NativeHandleThreadAffinity};
use perry_codegen::native_mode::Sanitizer;
use perry_hir::native_mode::{self, EntryType, Library, SourceFile, ir::Scalar};
use perry_parser::reads;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use swc_common::{BytePos, Span};

pub(crate) type NativeFiles = BTreeMap<PathBuf, NativeFile>;

#[derive(Clone)]
pub(crate) struct NativeFile {
    /// The file as lowered, before the transforms for regular code.
    module: perry_hir::Module,
    prefix: String,
}

/// Its module has no comparison that covers source positions, so no two are
/// known to be equal.
impl PartialEq for NativeFile {
    fn eq(&self, _: &Self) -> bool {
        false
    }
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
        perry_parser::say!(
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

/// The native symbol behind each function that regular code imports, by the
/// symbol of the function that converts its arguments and calls it. Only for a
/// function exported under its own name: then both symbols are named after it.
pub(crate) fn direct_calls(ctx: &CompilationContext) -> Vec<(String, String)> {
    let mut calls = Vec::new();
    for (path, file) in &ctx.native_files {
        let prefix = super::resolve::compute_module_prefix(
            &path.to_string_lossy(),
            &ctx.project_root,
            &ctx.module_prefix_overrides,
        );
        for export in &file.module.exports {
            let perry_hir::Export::Named { local, exported } = export else {
                continue;
            };
            if local == exported && file.module.functions.iter().any(|f| f.name == *local) {
                calls.push((
                    perry_codegen::symbol_names::function(&prefix, local),
                    perry_codegen::native_mode::symbol(&file.prefix, local),
                ));
            }
        }
    }
    calls
}

/// Why `--native-sanitize` cannot build this, if it cannot. A library has no
/// program of its own to put the sanitizer into, and the libraries of a
/// sanitizer are those of the clang of this system.
fn sanitizer_refusal(
    is_debug: bool,
    output_type: &str,
    target: Option<&str>,
    is_windows: bool,
) -> Option<String> {
    if is_debug {
        let advice = "build the program once with each";
        Some(format!("cannot be combined with --native-debug: {advice}"))
    } else if is_windows || target.is_some_and(|target| target.contains("windows")) {
        Some("is not available for Windows yet".to_string())
    } else if output_type != "executable" {
        Some(format!(
            "is for programs: `--output-type {output_type}` is not built with a sanitizer"
        ))
    } else if target.is_some() {
        Some("builds a program for this system only: leave out --target".to_string())
    } else {
        None
    }
}

/// Refuses what `--native-sanitize` cannot build, before anything is compiled.
pub(crate) fn check_sanitizer(args: &CompileArgs) -> Result<()> {
    let Some(sanitizer) = &args.checks.native_sanitize else {
        return Ok(());
    };
    let (output_type, target) = (args.output_type.as_str(), args.target.as_deref());
    match sanitizer_refusal(args.checks.native_debug, output_type, target, cfg!(windows)) {
        Some(reason) => bail!("--native-sanitize {sanitizer} {reason}"),
        None => Ok(()),
    }
}

/// The sanitizer that watches the native files of this program, if it has
/// native files and one was asked for.
pub(crate) fn sanitizer(ctx: &CompilationContext) -> Option<Sanitizer> {
    ctx.native_sanitize.filter(|_| !ctx.native_files.is_empty())
}

/// What the native files of a program are compiled to.
pub(crate) struct Compiled {
    pub object: Vec<u8>,
    /// The functions a C library exports.
    pub functions: Vec<String>,
    /// The C header of a library.
    pub header: Option<String>,
    /// The code starts a thread or waits for one.
    pub has_threads: bool,
}

/// Compiles the native files, to a C library if `library` says which.
fn compile(
    ctx: &CompilationContext,
    target: Option<&str>,
    library: Option<&Library<'_>>,
) -> Result<Compiled> {
    let triple = native_triple(target).context("native files for a system without native mode")?;
    if ctx.native_debug && triple.contains("windows") {
        bail!("--native-debug is not available for Windows yet");
    }
    let platform = perry_codegen::platform_number(&triple) as u32;
    let module = native_mode::lower_program(&sources(ctx), library, platform)
        .map_err(|error| located_in(ctx, error))?;
    if module.has_threads && triple.contains("windows") {
        bail!("`thread` and `join` of native files are not available for Windows yet");
    }
    let sanitizer = sanitizer(ctx);
    let target = target.and(Some(triple.as_str()));
    let has_crc32c = module.has_crc32c && perry_codegen::linker::has_crc32c(target)?;
    let ir = perry_codegen::native_mode::emit_for(&module, &triple, sanitizer, has_crc32c);
    let object = perry_codegen::linker::compile_native_mode_object(ir, target, sanitizer)
        .context("compiling the native files")?;
    let declared: Vec<&str> = module.externals.iter().map(|c| c.name.as_str()).collect();
    let has_threads = module.has_threads;
    check_symbols(&object, ctx.native_debug, has_threads, sanitizer, &declared)?;
    let c_functions = module.functions.into_iter().filter(|f| f.is_c_function);
    Ok(Compiled {
        object,
        functions: c_functions.map(|f| f.symbol).collect(),
        header: module.header,
        has_threads: module.has_threads,
    })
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
    let object = compile(ctx, target, None)?.object;
    let path = directory.join("perry_native_files.o");
    std::fs::write(&path, object).with_context(|| format!("writing {}", path.display()))?;
    reads::note_written(&path);
    Ok(Some(path))
}

/// The LLVM triple a C library is compiled for.
pub(crate) fn library_triple(output_type: &str, target: Option<&str>) -> Result<String> {
    let Some(triple) = native_triple(target) else {
        bail!(
            "--output-type {output_type} needs native mode, and there is none for {} yet",
            target.unwrap_or("this system")
        );
    };
    if triple.contains("windows") {
        bail!("--output-type {output_type} is not available for Windows yet");
    }
    Ok(triple)
}

/// An error at the place where `file` imports `source`.
fn at_import(message: String, file: &Path, source: &str) -> anyhow::Error {
    let text = reads::read_to_string(file).unwrap_or_default();
    let quoted = [format!("\"{source}\""), format!("'{source}'")];
    let Some(at) = quoted.iter().find_map(|quoted| text.find(quoted)) else {
        return anyhow!("{}: {message}", file.display());
    };
    // The parser counts bytes from 1.
    let at = BytePos(at as u32 + 1);
    let error = perry_hir::error::LowerError::new(message, Span::new(at, at + BytePos(1)));
    located(error.into(), file)
}

/// A C library has no runtime, so all of its code is in native files.
fn only_native_files(ctx: &CompilationContext, entry: &Path) -> Result<()> {
    if !ctx.native_files.contains_key(entry) {
        bail!(
            "{} does not start with \"use native\"; a C library is made of native files only",
            entry.display()
        );
    }
    for (path, file) in &ctx.native_files {
        for import in &file.module.imports {
            let is_type = import.type_only || import.runtime_erased;
            if is_type || native_mode::is_memory_package(&import.source) {
                continue;
            }
            let imported = import.resolved_path.as_deref().map(Path::new);
            if imported.is_some_and(|imported| ctx.native_files.contains_key(imported)) {
                continue;
            }
            let name = |path: &Path| match path.file_name() {
                Some(name) => name.to_string_lossy().into_owned(),
                None => path.display().to_string(),
            };
            let message = format!(
                "`{}`, which {} imports, is not a native file; a C library is made of native \
                 files only",
                imported.map_or(import.source.clone(), name),
                name(path),
            );
            return Err(at_import(message, path, &import.source));
        }
    }
    Ok(())
}

/// Why no function of a C library can have this name, if something else has it.
fn taken(name: &str) -> Option<&'static str> {
    let is_c_function = C_FUNCTIONS.contains(&name)
        || DEBUG_FUNCTIONS.contains(&name)
        || THREAD_FUNCTIONS.contains(&name);
    if is_c_function {
        Some("a function of the C library")
    } else if name == "main" {
        Some("the function a program starts with")
    } else if name.starts_with("perry_native_") {
        Some("a name the functions inside the library have")
    } else {
        None
    }
}

/// The C library with this entry file.
pub(crate) fn library_object(
    ctx: &CompilationContext,
    target: Option<&str>,
    entry: &Path,
) -> Result<Compiled> {
    only_native_files(ctx, entry)?;
    let entry = ctx.native_files.keys().position(|path| path == entry);
    let library = Library {
        entry: entry.context("the entry file of the library")?,
        taken: &taken,
    };
    compile(ctx, target, Some(&library))
}

/// Whether the output of a linker says that nothing defines `name`: GNU ld,
/// lld and mold, Apple's linker, which puts `_` before a C name, and the one of
/// MSVC, whose text is in the language of the system: only the code is fixed.
fn is_reported_missing(linker_errors: &str, name: &str) -> bool {
    let ends = |rest: &str| !rest.starts_with(|next: char| next.is_alphanumeric() || next == '_');
    let after = |start: &str| {
        let mut places = linker_errors.match_indices(start);
        places.any(|(at, _)| ends(&linker_errors[at + start.len()..]))
    };
    after(&format!("undefined reference to `{name}"))
        || after(&format!("undefined symbol: {name}"))
        || after(&format!("\"_{name}\", referenced from"))
        || linker_errors
            .lines()
            .filter(|line| line.contains("LNK2019") || line.contains("LNK2001"))
            .any(|line| {
                line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|word| word == name)
            })
}

/// Where the text of a native file has `declare function name`, counted in
/// bytes from 1 as the parser does.
fn declaration_of(text: &str, name: &str) -> Option<u32> {
    let start = "declare function ";
    let mut places = text.match_indices(start);
    let ends = |rest: &str| !rest.starts_with(|next: char| next.is_alphanumeric() || next == '_');
    places.find_map(|(at, _)| {
        let rest = text[at + start.len()..].trim_start();
        let is_it = rest.starts_with(name) && ends(&rest[name.len()..]);
        is_it.then_some(at as u32 + 1)
    })
}

/// The C functions that native files declare and that a failed link could not
/// find, each with the place of its declaration; `None` if the linker names
/// none of them.
pub(crate) fn missing_c_functions(ctx: &CompilationContext, linker_errors: &str) -> Option<String> {
    let mut missing = Vec::new();
    for (path, file) in &ctx.native_files {
        for (name, ..) in &file.module.extern_funcs {
            if !is_reported_missing(linker_errors, name) {
                continue;
            }
            let text = reads::read_to_string(path).unwrap_or_default();
            let place = match declaration_of(&text, name) {
                Some(at) => place_in(path)(at),
                None => path.display().to_string(),
            };
            missing.push(format!(
                "`{name}` is declared as a C function at {place}, and no library the \
                 program links has a function of that name"
            ));
        }
    }
    (!missing.is_empty()).then(|| missing.join("\n"))
}

/// What the C library or the compiler's own library may provide. LLVM makes
/// calls of `bzero` and `memset_pattern16` out of loops on Apple systems, and
/// Windows objects name `_fltused` when they use floating point. A loop that
/// looks for the first 0 becomes `strlen` in an array of bytes and `wcslen` in
/// one of numbers as wide as `wchar_t`: 32 bits, on Windows 16.
const C_FUNCTIONS: [&str; 21] = [
    "malloc",
    "calloc",
    "free",
    "memcpy",
    "memset",
    "memmove",
    "bzero",
    "memset_pattern16",
    "strlen",
    "wcslen",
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
const DEBUG_FUNCTIONS: [&str; 5] = ["realloc", "atexit", "exit", "dprintf", "sched_yield"];

/// What `thread` and `join` need.
const THREAD_FUNCTIONS: [&str; 2] = ["pthread_create", "pthread_join"];

/// Whether an object of native files may need this name from outside.
fn is_known_symbol(name: &str, is_debug: bool, has_threads: bool) -> bool {
    name.is_empty()
        || C_FUNCTIONS.contains(&name)
        || (is_debug && DEBUG_FUNCTIONS.contains(&name))
        || (has_threads && THREAD_FUNCTIONS.contains(&name))
}

/// Whether the library of this sanitizer has the name: the code it watches
/// calls that library, and no other code does.
fn is_of_sanitizer(name: &str, sanitizer: Option<Sanitizer>) -> bool {
    sanitizer.is_some_and(|sanitizer| sanitizer.provides(name))
}

/// Native code calls only native code: anything else an object needs would
/// bring in the runtime.
fn check_symbols(
    object: &[u8],
    is_debug: bool,
    has_threads: bool,
    sanitizer: Option<Sanitizer>,
    declared: &[&str],
) -> Result<()> {
    let object = object::File::parse(object)?;
    let is_macho = object.format() == object::BinaryFormat::MachO;
    for symbol in object.symbols().filter(|symbol| symbol.is_undefined()) {
        let name = symbol.name()?;
        let name = match is_macho {
            true => name.strip_prefix('_').unwrap_or(name),
            false => name,
        };
        // A C function is what a file declares it to be, and nothing else is.
        if !is_known_symbol(name, is_debug, has_threads)
            && !is_of_sanitizer(name, sanitizer)
            && !declared.contains(&name)
        {
            bail!("native code must not need `{name}`; this is an error in Perry");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        declaration_of, is_known_symbol, is_of_sanitizer, is_reported_missing, native_triple,
        sanitizer_refusal, taken,
    };
    use perry_codegen::native_mode::Sanitizer;

    #[test]
    fn a_linker_names_the_c_function_nothing_defines() {
        let gnu = "/usr/bin/ld: perry_native_files.o: in function `f':\n\
                   (.text+0x1c): undefined reference to `pwritee'\ncollect2: error";
        let lld = "ld.lld: error: undefined symbol: pwritee\n>>> referenced by x.o";
        let apple = "Undefined symbols for architecture arm64:\n  \"_pwritee\", referenced from:\n";
        let msvc = "a.o : error LNK2019: s\u{ed}mbolo externo pwritee sin resolver al que se \
                    hace referencia en la funci\u{f3}n perry_native_f\n";
        for errors in [gnu, lld, apple, msvc] {
            assert!(is_reported_missing(errors, "pwritee"), "{errors}");
            // Not a name that only starts or ends like the missing one.
            assert!(!is_reported_missing(errors, "pwrite"), "{errors}");
            assert!(!is_reported_missing(errors, "writee"), "{errors}");
        }
        assert!(!is_reported_missing(
            "ld: library not found for -lfoo",
            "foo"
        ));
    }

    #[test]
    fn a_declaration_is_found_by_its_name() {
        let text = "\"use native\"\ndeclare function pwrite(fd: i32): i64\n\
                    export declare function  pwritee(fd: i32): i64\n";
        assert_eq!(declaration_of(text, "pwrite"), Some(14));
        assert_eq!(declaration_of(text, "pwritee"), Some(59));
        assert_eq!(declaration_of(text, "pwrit"), None);
    }

    #[test]
    fn only_a_program_with_threads_may_need_the_functions_for_them() {
        for name in ["pthread_create", "pthread_join"] {
            assert!(is_known_symbol(name, false, true), "{name}");
            assert!(!is_known_symbol(name, false, false), "{name}");
            assert!(!is_known_symbol(name, true, false), "{name}");
            // No function of a C library can have such a name.
            assert_eq!(taken(name), Some("a function of the C library"));
        }
        for name in ["pthread_detach", "pthread_mutex_lock", "pthread_self"] {
            assert!(!is_known_symbol(name, true, true), "{name}");
        }
        assert!(is_known_symbol("malloc", false, false));
        assert!(!is_known_symbol("realloc", false, true));
    }

    #[test]
    fn a_loop_may_become_strlen_or_wcslen() {
        for name in ["strlen", "wcslen"] {
            assert!(is_known_symbol(name, false, false), "{name}");
            // Such a loop would call a function of the library instead.
            assert_eq!(taken(name), Some("a function of the C library"));
        }
    }

    #[test]
    fn only_a_debug_build_may_wait_for_its_lock() {
        // The lock of the debug memory gives the processor away while it waits.
        assert!(is_known_symbol("sched_yield", true, false));
        assert!(is_known_symbol("sched_yield", true, true));
        assert!(!is_known_symbol("sched_yield", false, true));
        assert_eq!(taken("sched_yield"), Some("a function of the C library"));
    }

    #[test]
    fn only_watched_code_may_call_the_library_of_its_sanitizer() {
        let (thread, address) = (Some(Sanitizer::Thread), Some(Sanitizer::Address));
        for name in ["__tsan_read4", "__tsan_func_entry", "__tsan_init"] {
            assert!(is_of_sanitizer(name, thread), "{name}");
            assert!(!is_of_sanitizer(name, address), "{name}");
            assert!(!is_of_sanitizer(name, None), "{name}");
            assert!(!is_known_symbol(name, true, true), "{name}");
        }
        for name in [
            "__asan_init",
            "__asan_report_load4",
            "__asan_memset",
            "__start_asan_globals",
            "__stop_asan_globals",
            "__cxa_atexit",
            "__dso_handle",
        ] {
            assert!(is_of_sanitizer(name, address), "{name}");
            assert!(!is_of_sanitizer(name, thread), "{name}");
            assert!(!is_of_sanitizer(name, None), "{name}");
            assert!(!is_known_symbol(name, true, true), "{name}");
        }
        // Nothing else comes with a sanitizer.
        for name in [
            "realloc",
            "pthread_mutex_lock",
            "__msan_init",
            "js_array_push",
        ] {
            assert!(!is_of_sanitizer(name, thread), "{name}");
            assert!(!is_of_sanitizer(name, address), "{name}");
        }
    }

    #[test]
    fn a_sanitizer_builds_a_program_for_this_system_and_nothing_else() {
        let refusal = |is_debug, output_type, target, is_windows| {
            sanitizer_refusal(is_debug, output_type, target, is_windows).unwrap_or_default()
        };
        assert_eq!(sanitizer_refusal(false, "executable", None, false), None);
        let debug = refusal(true, "executable", None, false);
        assert!(
            debug.starts_with("cannot be combined with --native-debug"),
            "{debug}"
        );
        for target in [None, Some("windows")] {
            let windows = refusal(false, "executable", target, target.is_none());
            assert_eq!(windows, "is not available for Windows yet");
        }
        for output_type in ["cdylib", "cstaticlib", "dylib", "staticlib"] {
            let library = refusal(false, output_type, None, false);
            assert!(library.starts_with("is for programs: "), "{library}");
            assert!(library.contains(output_type), "{library}");
        }
        let other = refusal(false, "executable", Some("linux-aarch64"), false);
        assert!(
            other.starts_with("builds a program for this system only"),
            "{other}"
        );
    }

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
