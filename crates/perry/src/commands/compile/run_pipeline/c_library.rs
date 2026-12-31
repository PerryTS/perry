//! `--output-type cdylib` and `cstaticlib`: a C library made of the
//! program's native files and nothing else, as a shared library or as an
//! archive. There is no runtime in it, so C code only has to load or link it.

use super::*;
use object::{Object, ObjectSymbol};

/// The file a C library is.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Shared,
    Static,
}

impl Kind {
    pub(super) fn of(output_type: &str) -> Option<Kind> {
        match output_type {
            "cdylib" => Some(Kind::Shared),
            "cstaticlib" => Some(Kind::Static),
            _ => None,
        }
    }
}

/// Refuses a system that a library cannot be made for, before anything is
/// compiled.
pub(super) fn check_target(output_type: &str, target: Option<&str>) -> Result<()> {
    if Kind::of(output_type).is_some() {
        native_files::library_triple(output_type, target)?;
    }
    Ok(())
}

/// Whether the C compiler of this system links a library for `triple`.
fn links_here(triple: &str) -> bool {
    if triple.contains("-apple-") {
        return cfg!(target_os = "macos");
    }
    let is_linux = triple.contains("-linux-") && !triple.contains("android");
    let is_system =
        (is_linux && cfg!(target_os = "linux")) || (triple.contains("-windows-") && cfg!(windows));
    is_system && triple.starts_with(std::env::consts::ARCH)
}

/// The linker's list of the names C code may see.
fn export_list(names: &[String], triple: &str) -> String {
    if triple.contains("-apple-") {
        return names.iter().map(|name| format!("_{name}\n")).collect();
    }
    if triple.contains("-windows-") {
        let names: String = names.iter().map(|name| format!("  {name}\n")).collect();
        return format!("EXPORTS\n{names}");
    }
    let names: String = names.iter().map(|name| format!(" {name};")).collect();
    format!("{{ global:{names} local: *; }};\n")
}

/// What a Windows program links to call the functions of a DLL: `calc.dll.lib`
/// for `calc.dll`, since `calc.lib` is the static library.
fn import_library(output: &Path) -> PathBuf {
    let mut path = output.as_os_str().to_owned();
    path.push(".lib");
    PathBuf::from(path)
}

/// The command that links a DLL. `memcpy` and the code that starts a DLL are
/// linked into it, and the rest of the C library is the one that Windows has, so
/// it runs where no Visual C++ Redistributable is installed and shares the heap
/// with the program that loads it.
fn windows_link_command(
    linker: &Path,
    object: &Path,
    list: &Path,
    output: &Path,
    imports: &Path,
) -> Command {
    let option = |name: &str, path: &Path| {
        let mut option = std::ffi::OsString::from(name);
        option.push(path);
        option
    };
    let mut command = Command::new(linker);
    command
        .args(["/NOLOGO", "/DLL", "/Brepro", "/OPT:REF"])
        .arg(object);
    command.arg(option("/DEF:", list));
    command.arg(option("/IMPLIB:", imports));
    command.args(["/NODEFAULTLIB", "libcmt.lib", "libvcruntime.lib"]);
    command.args(["ucrt.lib", "kernel32.lib"]);
    command.args(link::extra_link_args());
    command.arg(option("/OUT:", output));
    command
}

/// The command that links `object` into the library `output`. The library
/// names itself by its file name, so a program finds it wherever it is put.
/// A symbol that nothing defines fails the link.
fn link_command(
    triple: &str,
    target: Option<&str>,
    object: &Path,
    list: &Path,
    output: &Path,
    has_threads: bool,
) -> Result<Command> {
    let name = output.file_name().context("the library needs a name")?;
    let mut command = Command::new("cc");
    if triple.contains("-apple-") {
        command.arg("-dynamiclib");
        if let Some((sdk, triple)) = target.and_then(apple_dylib_cross_target) {
            let sysroot = apple_sdk_sysroot(sdk)?;
            command.arg("-target").arg(triple);
            command.arg("-isysroot").arg(sysroot);
        } else if target.is_some() {
            command.arg("-target").arg(triple);
        }
        command.arg(object);
        let mut install_name = std::ffi::OsString::from("@rpath/");
        install_name.push(name);
        command.arg("-install_name").arg(install_name);
        command.arg("-exported_symbols_list").arg(list);
    } else {
        command.arg("-shared").arg(object);
        command.args(["-Xlinker", "-soname", "-Xlinker"]).arg(name);
        let mut script = std::ffi::OsString::from("--version-script=");
        script.push(list);
        command.arg("-Xlinker").arg(script);
        // The math functions are in a library of their own, which is only
        // named when the code calls one.
        command.args(["-Wl,-z,defs", "-Wl,--as-needed", "-lm"]);
        if has_threads {
            // So were the functions for threads before glibc 2.34.
            command.arg("-lpthread");
        }
    }
    // The names of the functions inside are of no use to a caller.
    command.arg("-Wl,-x");
    command.args(link::extra_link_args());
    command.arg("-o").arg(output);
    Ok(command)
}

/// The names the finished library exports, as C spells them.
fn exported_names(library: &Path) -> Result<Vec<String>> {
    let bytes = fs::read(library).with_context(|| format!("reading {}", library.display()))?;
    let file = object::File::parse(&*bytes)?;
    let mut names = Vec::new();
    if file.format() == object::BinaryFormat::MachO {
        for export in file.exports()? {
            let export = export?;
            let object::read::NameOrOrdinal::Name(name) = export.name() else {
                bail!("the library has an export without a name; this is an error in Perry");
            };
            let name = String::from_utf8_lossy(name);
            names.push(name.strip_prefix('_').unwrap_or(&name).to_string());
        }
    } else if file.format() == object::BinaryFormat::Pe {
        for export in file.exports()? {
            let export = export?;
            let object::read::NameOrOrdinal::Name(name) = export.name() else {
                bail!("the library has an export without a name; this is an error in Perry");
            };
            names.push(String::from_utf8_lossy(name).into_owned());
        }
    } else {
        let symbols = file.dynamic_symbols();
        for symbol in symbols.filter(|symbol| symbol.is_definition() && symbol.is_global()) {
            names.push(symbol.name()?.to_string());
        }
    }
    names.sort();
    Ok(names)
}

/// The library exports the functions of its entry file and nothing else.
fn check_exports(library: &Path, functions: &[String]) -> Result<()> {
    let exported = exported_names(library)?;
    let mut functions = functions.to_vec();
    functions.sort();
    if let Some(name) = exported.iter().find(|name| !functions.contains(name)) {
        bail!(
            "the library exports `{name}`, which is no function of its entry file; this is an error in Perry"
        );
    }
    if let Some(name) = functions.iter().find(|name| !exported.contains(name)) {
        bail!("the library does not export `{name}`; this is an error in Perry");
    }
    Ok(())
}

/// The header of a library or object file lies beside it: `foo.h` for
/// `libfoo.so`, `libfoo.so.1`, `foo.dll` and `foo.o`.
fn header_path(beside: &Path) -> PathBuf {
    let name = beside.file_name().and_then(|name| name.to_str());
    let name = name.and_then(|name| name.split('.').next()).unwrap_or("");
    let name = match name.strip_prefix("lib") {
        Some(rest) if !rest.is_empty() => rest,
        _ if name.is_empty() => "library",
        _ => name,
    };
    beside.with_file_name(format!("{name}.h"))
}

/// A constant that LLVM names after its bits in an object file for Windows,
/// such as `__real@3ff0000000000000`. Every object that needs it has it, and
/// the linker keeps one of them, so it is in nobody's way.
fn is_shared_constant(name: &str) -> bool {
    let kinds = ["__real@", "__xmm@", "__ymm@", "__zmm@"];
    kinds.iter().any(|kind| name.starts_with(kind))
}

/// The names an object file defines for other files, as it spells them.
fn defined_names(object: &[u8]) -> Result<Vec<String>> {
    let file = object::File::parse(object)?;
    let mut names = Vec::new();
    for symbol in file.symbols() {
        let name = symbol.name()?;
        let is_shared = file.format() == object::BinaryFormat::Coff && is_shared_constant(name);
        if symbol.is_definition() && symbol.is_global() && !is_shared {
            names.push(name.to_string());
        }
    }
    Ok(names)
}

/// The archive of a static library. Nothing hides a name in an archive, so
/// the object must define the functions of the entry file and nothing else
/// for the program it is linked into.
fn archive(object: &[u8], functions: &[String], is_apple: bool) -> Result<Vec<u8>> {
    let defined = defined_names(object)?;
    let spelled = |name: &String| match is_apple {
        true => format!("_{name}"),
        false => name.clone(),
    };
    let mut expected: Vec<String> = functions.iter().map(spelled).collect();
    expected.sort();
    let mut sorted = defined.clone();
    sorted.sort();
    if let Some(name) = sorted.iter().find(|name| !expected.contains(name)) {
        bail!(
            "the library defines `{name}`, which is no function of its entry file; this is an error in Perry"
        );
    }
    if let Some(name) = expected.iter().find(|name| !sorted.contains(name)) {
        bail!("the library does not define `{name}`; this is an error in Perry");
    }
    Ok(c_archive::archive(object, &defined, is_apple))
}

pub(super) fn build(
    kind: Kind,
    args: &CompileArgs,
    ctx: &CompilationContext,
    format: OutputFormat,
    verbose: u8,
) -> Result<CompileResult> {
    let target = args.target.as_deref();
    let triple = native_files::library_triple(&args.output_type, target)?;
    let entry = args.input.canonicalize()?;
    let library = native_files::library_object(ctx, target, &entry)?;
    let (object, functions) = (library.object, library.functions);
    let header = library.header.context("the header of the library")?;
    let write_header = |beside: &Path| -> Result<()> {
        let path = header_path(beside);
        fs::write(&path, &header).with_context(|| format!("writing {}", path.display()))?;
        if let OutputFormat::Text = format {
            println!("Wrote header: {}", path.display());
        }
        Ok(())
    };
    let stem = args.input.file_stem().and_then(|stem| stem.to_str());
    let stem = crate::commands::sanitize::sanitize_for_linker_argv(stem.unwrap_or("output"));
    let result = |output_path: PathBuf| CompileResult {
        output_path,
        target: target.unwrap_or("native").to_string(),
        bundle_id: None,
        codegen_cache_stats: None,
    };
    if args.no_link {
        let output = args.output.clone();
        let output = output.unwrap_or_else(|| PathBuf::from(format!("{stem}.o")));
        fs::write(&output, object).with_context(|| format!("writing {}", output.display()))?;
        if let OutputFormat::Text = format {
            println!("Wrote object file: {}", output.display());
        }
        write_header(&output)?;
        return Ok(result(output));
    }
    if kind == Kind::Static {
        let output = args.output.clone();
        let output = output.unwrap_or_else(|| output_path::c_archive_path(target, &stem));
        let archive = archive(&object, &functions, triple.contains("-apple-"))?;
        fs::write(&output, archive).with_context(|| format!("writing {}", output.display()))?;
        write_header(&output)?;
        match format {
            OutputFormat::Text => println!("Wrote static library: {}", output.display()),
            OutputFormat::Json => println!("{{\"output\": \"{}\"}}", output.display()),
        }
        return Ok(result(output));
    }
    if !links_here(&triple) {
        bail!(
            "--output-type cdylib cannot link a library for {} on this system; with --no-link \
             it writes the object file",
            target.unwrap_or(&triple)
        );
    }
    let output = args.output.clone();
    let output = output.unwrap_or_else(|| output_path::c_library_path(target, &stem));
    let directory = tempfile::tempdir().context("a directory for the object file")?;
    let object_path = directory.path().join("perry_native_files.o");
    fs::write(&object_path, object).context("writing the object file")?;
    let list = directory.path().join("exports");
    fs::write(&list, export_list(&functions, &triple)).context("writing the list of exports")?;
    let has_threads = library.has_threads;
    // Beside it the linker leaves a file nobody needs.
    let imports = directory.path().join("imports.lib");
    let is_windows = triple.contains("-windows-");
    let mut command = if is_windows {
        let linker = link::windows_link::find_linker(target, false)?;
        let mut command = windows_link_command(&linker, &object_path, &list, &output, &imports);
        link::windows_link::set_library_paths(&mut command, target, false);
        command
    } else {
        link_command(&triple, target, &object_path, &list, &output, has_threads)?
    };
    let (status, errors) = tool_output::run_internal_tool_with_errors(&mut command, verbose)?;
    if !status.success() {
        if let Some(missing) = native_files::missing_c_functions(ctx, &errors) {
            bail!("Linking the library failed: {missing}");
        }
        bail!("Linking the library failed");
    }
    check_exports(&output, &functions)?;
    if is_windows {
        let path = import_library(&output);
        fs::copy(&imports, &path).with_context(|| format!("writing {}", path.display()))?;
    }
    write_header(&output)?;
    if args.keep_intermediates {
        let kept = directory.keep();
        eprintln!("Kept the object file in {}", kept.display());
    }
    match format {
        OutputFormat::Text => println!("Wrote shared library: {}", output.display()),
        OutputFormat::Json => println!("{{\"output\": \"{}\"}}", output.display()),
    }
    Ok(result(output))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(command: &Command) -> Vec<String> {
        let arguments = command.get_args();
        arguments
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn an_elf_library_names_itself_and_allows_no_missing_symbol() {
        let (object, list) = (Path::new("a.o"), Path::new("list"));
        let output = Path::new("out/libcalc.so");
        let triple = "x86_64-unknown-linux-gnu";
        let command = link_command(triple, None, object, list, output, false).expect("a command");
        let arguments = arguments(&command).join(" ");
        assert!(arguments.starts_with("-shared a.o -Xlinker -soname -Xlinker libcalc.so "));
        assert!(arguments.contains(" -Xlinker --version-script=list "));
        assert!(arguments.contains(" -Wl,-z,defs "));
        assert!(arguments.ends_with(" -o out/libcalc.so"));
        // The library for math comes after the object that needs it.
        assert!(arguments.find("a.o") < arguments.find("-lm"));
        assert!(!arguments.contains("perry"));
    }

    #[test]
    fn only_an_elf_library_with_threads_names_the_library_for_them() {
        let (object, list) = (Path::new("a.o"), Path::new("list"));
        let output = Path::new("out/libcalc.so");
        let link = |has_threads| {
            let triple = "x86_64-unknown-linux-gnu";
            let command = link_command(triple, None, object, list, output, has_threads);
            arguments(&command.expect("a command")).join(" ")
        };
        assert!(!link(false).contains("pthread"));
        let arguments = link(true);
        assert!(arguments.contains(" -lpthread "), "{arguments}");
        // After the object that needs it, and only kept if it does.
        assert!(arguments.find("--as-needed") < arguments.find("-lpthread"));
    }

    #[test]
    fn an_apple_library_names_itself_and_allows_no_missing_symbol() {
        let (object, list) = (Path::new("a.o"), Path::new("list"));
        let output = Path::new("out/libcalc.dylib");
        let triple = "arm64-apple-macosx";
        let command = link_command(triple, None, object, list, output, true).expect("a command");
        let arguments = arguments(&command).join(" ");
        assert!(arguments.starts_with("-dynamiclib a.o -install_name @rpath/libcalc.dylib "));
        assert!(arguments.contains(" -exported_symbols_list list "));
        assert!(!arguments.contains("dynamic_lookup"));
        assert!(!arguments.contains("pthread"));
        assert!(!arguments.contains("perry"));
    }

    #[test]
    fn the_export_list_names_each_function() {
        let names = ["add".to_string(), "sub".to_string()];
        let list = |triple| export_list(&names, triple);
        assert_eq!(list("arm64-apple-macosx"), "_add\n_sub\n");
        assert_eq!(
            list("x86_64-unknown-linux-gnu"),
            "{ global: add; sub; local: *; };\n"
        );
        assert_eq!(list("x86_64-pc-windows-msvc"), "EXPORTS\n  add\n  sub\n");
    }

    #[test]
    fn a_dll_needs_no_redistributable_and_has_a_library_for_its_callers() {
        let path = Path::new;
        let output = path("out/calc.dll");
        let command = windows_link_command(
            path("link.exe"),
            path("a.o"),
            path("list"),
            output,
            path("i"),
        );
        let arguments = arguments(&command).join(" ");
        assert!(arguments.starts_with("/NOLOGO /DLL "), "{arguments}");
        assert!(arguments.contains(" /DEF:list /IMPLIB:i /NODEFAULTLIB "));
        assert!(arguments.ends_with(" /OUT:out/calc.dll"), "{arguments}");
        // These two would make it load `VCRUNTIME140.dll`.
        for name in [" msvcrt.lib", " vcruntime.lib"] {
            assert!(!arguments.contains(name), "{arguments}");
        }
        assert_eq!(import_library(output), path("out/calc.dll.lib"));
    }

    #[test]
    fn a_library_links_for_its_own_system_only() {
        assert!(links_here(&perry_codegen::linker::host_triple()));
        assert!(!links_here("aarch64-linux-android"));
        let is_x86_64_windows = cfg!(all(windows, target_arch = "x86_64"));
        assert_eq!(links_here("x86_64-pc-windows-msvc"), is_x86_64_windows);
        assert!(!links_here("riscv64-unknown-linux-gnu"));
    }

    #[test]
    fn a_web_page_has_no_library() {
        for output_type in ["cdylib", "cstaticlib"] {
            assert!(check_target(output_type, None).is_ok());
            assert!(check_target(output_type, Some("windows")).is_ok());
            let error = check_target(output_type, Some("web")).expect_err("web");
            let error = error.to_string();
            assert!(error.contains("needs native mode"), "{error}");
            assert!(error.contains(&format!("--output-type {output_type} ")));
            assert!(check_target("executable", Some("web")).is_ok());
        }
        assert!(Kind::of("staticlib").is_none());
        assert!(Kind::of("dylib").is_none());
    }

    #[test]
    fn the_header_has_the_name_of_the_library() {
        let header = |library: &str| header_path(Path::new(library));
        assert_eq!(header("out/libcalc.dylib"), Path::new("out/calc.h"));
        assert_eq!(header("libcalc.so.1.2"), Path::new("calc.h"));
        assert_eq!(header("calc.dll"), Path::new("calc.h"));
        assert_eq!(header("build/calc.o"), Path::new("build/calc.h"));
        assert_eq!(header("lib.so"), Path::new("lib.h"));
    }
}
