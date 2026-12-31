//! Stubs for symbols no linked object or archive defines (unresolved imports).

use super::super::super::archive_answers;
use super::super::super::link::lazy_imports;
use super::super::super::pass_results::{PassResult, PassResults};
use super::super::*;
use super::{LinkObjects, OptionalLibs, TailContext};
use object::{Object, ObjectSymbol};
use std::sync::Arc;

/// What the scan read in each object of the program, kept by a `perry dev`
/// session under the object's fingerprint. Which functions the host's libraries
/// define is the same as long as the process lives.
pub(crate) type KeptSymbols = PassResults<ObjectScan, (), Arc<InputSymbols>>;

pub(super) fn generate(
    cx: &TailContext<'_>,
    link_plan: &super::plan::LinkPlan,
    objects: &mut LinkObjects,
    libs: &OptionalLibs<'_>,
) -> Result<std::collections::BTreeSet<String>> {
    let TailContext {
        ctx,
        format,
        object_output_dir,
        target,
        ..
    } = *cx;
    let LinkObjects {
        cleanup_paths: obj_cleanup_paths,
        fingerprints: obj_fingerprints,
        paths: obj_paths,
    } = objects;
    let OptionalLibs {
        optimized_libs,
        stdlib_lib_resolved,
        wasm_host_lib_resolved,
    } = *libs;

    // The functions a native glibc link may bind lazily (`link::lazy_imports`):
    // shared-library functions the inputs reference strongly, never weakly,
    // and do not define. This scan reads every input symbol anyway.
    let lazy_scan = lazy_imports::applies(target.as_deref());
    let found: Found;
    {
        use std::collections::{BTreeSet, HashSet};
        let mut provided: HashSet<String> = HashSet::new();
        // The symbol-stub scan and the final link see the same artifact.
        let runtime_lib_path = find_runtime_library(target.as_deref()).ok();
        let stdlib_lib_path = stdlib_lib_resolved.clone();
        // Check if stdlib will be linked - if so, it provides perry_runtime symbols (no stubs needed)
        let target_is_windows = is_windows_target(target.as_deref());
        let will_link_stdlib = (ctx.needs_stdlib || target_is_windows) && stdlib_lib_path.is_some();
        // Issue #76 — when the wasm host is
        // being linked, scan its archive so the `perry_wasm_host_*` symbols
        // are recognised as defined and we don't synthesise empty stubs that
        // would shadow the real implementations.
        let wasm_host_lib_path = wasm_host_lib_resolved.clone();
        let mut all_scan_paths: Vec<PathBuf> = obj_paths.clone();
        if let Some(ref p) = runtime_lib_path {
            all_scan_paths.push(p.clone());
        }
        if ctx.needs_stdlib
            && let Some(ref p) = stdlib_lib_path
        {
            all_scan_paths.push(p.clone());
        }
        if let Some(ref p) = wasm_host_lib_path {
            all_scan_paths.push(p.clone());
        }
        // Wrapper archives can contain more than one provider's symbols
        // through static dependencies. Count their definitions before
        // reporting a missing wrapper for an emitted FFI call.
        let ext_scan_start = all_scan_paths.len();
        all_scan_paths.extend(optimized_libs.well_known_libs.iter().cloned());
        let ext_scan_end = all_scan_paths.len();
        // Scan UI library for defined symbols so we don't generate stubs for
        // functions that exist in the platform UI library (e.g. screen detection FFI)
        if ctx.needs_ui
            && let Some(ui_lib) = find_ui_library(target.as_deref())
        {
            all_scan_paths.push(ui_lib);
        }
        // Mark native library FFI functions as defined so we don't generate stubs
        // that would shadow the real implementations in the native library .a/.so
        for native_lib in &ctx.native_libraries {
            for func in &native_lib.functions {
                provided.insert(func.name.clone());
            }
        }
        // Platform detection for nm tool and symbol prefix
        let _is_ios = matches!(target.as_deref(), Some("ios-simulator") | Some("ios"));
        let is_android = is_android_target(target.as_deref());
        let is_harmonyos = matches!(
            target.as_deref(),
            Some("harmonyos") | Some("harmonyos-simulator")
        );
        let is_linux = matches!(target.as_deref(), Some(t) if t.starts_with("linux"))
            || (!cfg!(target_os = "macos") && !cfg!(target_os = "windows") && target.is_none());
        let is_windows = is_windows_target(target.as_deref());
        // Symbol prefix depends on object format:
        // Mach-O targets (macOS, iOS, watchOS, tvOS): nm shows `_` prefix
        // COFF (Windows targets): no prefix
        // ELF (Linux/Android/HarmonyOS targets): no prefix
        // Use TARGET (what we're compiling to), not HOST (what we're running on)
        let is_macho = matches!(
            target.as_deref(),
            Some("ios")
                | Some("ios-simulator")
                | Some("ios-widget")
                | Some("ios-widget-simulator")
                | Some("visionos")
                | Some("visionos-simulator")
                | Some("macos")
                | Some("watchos")
                | Some("watchos-simulator")
                | Some("tvos")
                | Some("tvos-simulator")
        ) || (!is_windows
            && !is_linux
            && !is_android
            && !is_harmonyos
            && cfg!(target_os = "macos"));
        // Find the nm tool: use llvm-nm when cross-compiling (host nm can't read foreign object formats)
        let needs_llvm_nm = is_windows || (is_macho && !cfg!(target_os = "macos"));
        let nm_cmd = if needs_llvm_nm {
            find_llvm_tool("llvm-nm")
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "nm".to_string())
        } else {
            "nm".to_string()
        };
        let stubbed = |name: &str| is_stubbed(name, will_link_stdlib, is_windows);
        let scan = Scan {
            nm: &nm_cmd,
            is_macho,
            is_windows,
            lazy: lazy_scan,
        };
        let (objects, archives) = all_scan_paths.split_at(obj_paths.len());
        let read_all = || -> Result<Found> {
            let fingerprint = |index: usize| obj_fingerprints.get(index)?.as_deref();
            let session = ctx.pass_results.as_deref().map(|kept| &kept.symbols);
            let object_symbols: Vec<Arc<InputSymbols>> = objects
                .par_iter()
                .enumerate()
                .map(|(index, path)| scan.kept_object(path, session.zip(fingerprint(index))))
                .collect::<Result<_>>()?;
            if let Some(session) = session {
                let used: HashSet<&Path> = (0..objects.len())
                    .filter_map(|index| fingerprint(index).map(Path::new))
                    .collect();
                session.finish("symbols of the objects", |object| used.contains(object));
            }
            let mut undefined_syms: HashSet<&str> = HashSet::new();
            let mut defined_syms: HashSet<&str> = provided.iter().map(String::as_str).collect();
            let mut emitted_ext_syms: BTreeSet<String> = BTreeSet::new();
            let mut lazy_strong: BTreeSet<&str> = BTreeSet::new();
            let mut lazy_excluded: HashSet<&str> = HashSet::new();
            for found in &object_symbols {
                lazy_strong.extend(found.lazy.strong.iter().map(String::as_str));
                lazy_excluded.extend(found.lazy.excluded.iter().map(String::as_str));
                for name in &found.undefined {
                    if perry_codegen::ext_registry::well_known_owner_for_symbol(name).is_some() {
                        emitted_ext_syms.insert(name.clone());
                    }
                    if stubbed(name) {
                        undefined_syms.insert(name);
                    }
                }
                defined_syms.extend(found.defined.iter().map(String::as_str));
            }
            // The archives define about 100,000 symbols and only a name something
            // references can matter, so the rest are never stored.
            let archive_symbols: Vec<InputSymbols> = archives
                .par_iter()
                .map(|path| scan.kept_archive(path))
                .collect();
            for (index, found) in archive_symbols.iter().enumerate() {
                // Wrapper-private references do not need the app's generated
                // missing-symbol stubs.
                if !(ext_scan_start..ext_scan_end).contains(&(index + objects.len())) {
                    let undefined = found.undefined.iter().map(String::as_str);
                    undefined_syms.extend(undefined.filter(|name| stubbed(name)));
                }
                let matters = |name: &&str| stubbed(name) || emitted_ext_syms.contains(*name);
                defined_syms.extend(found.defined.iter().map(String::as_str).filter(matters));
                lazy_strong.extend(found.lazy.strong.iter().map(String::as_str));
                lazy_excluded.extend(found.lazy.excluded.iter().map(String::as_str));
            }
            let missing_ext = optimized_libs::missing_ext_archive_diagnostics(
                &emitted_ext_syms,
                &defined_syms,
                &optimized_libs.well_known_libs,
                target.as_deref(),
            );
            if !missing_ext.is_empty() {
                return Err(anyhow!(missing_ext.join("\n")));
            }
            lazy_strong.retain(|name| !lazy_excluded.contains(name));
            Ok(Found {
                missing: undefined_syms
                    .difference(&defined_syms)
                    .map(ToString::to_string)
                    .collect(),
                lazy: lazy_strong.into_iter().map(str::to_string).collect(),
            })
        };
        let bytes = link_plan.product(
            "symbols",
            |key| {
                key.debug("provided", &provided.iter().collect::<BTreeSet<_>>())
                    .debug("wrappers", &(ext_scan_start..ext_scan_end))
                    .debug("wrapper-libs", &optimized_libs.well_known_libs)
                    .debug("links-stdlib", &will_link_stdlib)
                    .field("nm", &nm_cmd);
                key.objects(objects, obj_fingerprints) && key.files("archive", archives)
            },
            || Ok(serde_json::to_vec(&read_all()?)?),
        )?;
        found = serde_json::from_slice(&bytes)?;
        let missing = &found.missing;
        if !missing.is_empty() {
            let (mut md, mut mf, mut mi) = (Vec::new(), Vec::new(), Vec::new());
            for s in missing {
                if s.starts_with("__export_") {
                    md.push(s.clone());
                } else if s == "js_await_any_promise" {
                    // Identity stub: takes f64, returns it as-is (pass-through for standalone builds)
                    mi.push(s.clone());
                } else {
                    mf.push(s.clone());
                }
            }
            if let OutputFormat::Text = format {
                eprintln!(
                    "  Generating stubs for {} missing symbols ({} data, {} functions, {} identity)",
                    missing.len(),
                    md.len(),
                    mf.len(),
                    mi.len()
                );
                for s in missing {
                    eprintln!("    - {}", s);
                }
            }
            let stub_bytes =
                perry_codegen::stubs::generate_stub_object(&md, &mf, &mi, target.as_deref())?;
            let stub_path = object_output_dir.join("_perry_stubs.o");
            fs::write(&stub_path, &stub_bytes)?;
            obj_cleanup_paths.push(stub_path.clone());
            obj_paths.push(stub_path);
            obj_fingerprints.push(None);
        }
    }
    Ok(found.lazy)
}

/// What the scan of the link's inputs found.
#[derive(serde::Serialize, serde::Deserialize)]
struct Found {
    /// The stubs to generate, sorted: the order they get in the stub object.
    missing: std::collections::BTreeSet<String>,
    /// The functions a native glibc link may bind lazily.
    lazy: std::collections::BTreeSet<String>,
}

/// One scanned file's shared-library functions (`generate`'s lazy scan): the
/// ones it references strongly, and the ones it references weakly or defines.
#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct LazyRefs {
    strong: Vec<String>,
    excluded: Vec<String>,
}

/// Does an undefined `name` get a stub?
fn is_stubbed(name: &str, will_link_stdlib: bool, is_windows: bool) -> bool {
    name.starts_with("__export_")
        || name.starts_with("__wrapper_")
        || (!will_link_stdlib
            && matches!(
                name,
                "js_call_function"
                    | "js_load_module"
                    | "js_new_from_handle"
                    | "js_new_instance"
                    | "js_create_callback"
                    | "js_runtime_init"
                    | "js_set_property"
                    | "js_get_export"
                    | "js_await_js_promise"
            ))
        || (is_windows
            && (name.starts_with("perry_ui_")
                || name.starts_with("perry_system_")
                || name.starts_with("perry_plugin_")
                || name.starts_with("perry_get_")))
}

/// Raised when [`InputSymbols`] or what [`Scan::archive`] takes changes.
const ARCHIVE_SYMBOLS_VERSION: u32 = 1;

/// The symbols of an object, or those of an archive that can matter to a
/// program, whichever it is.
#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct InputSymbols {
    undefined: Vec<String>,
    defined: Vec<String>,
    lazy: LazyRefs,
}

/// All of a [`Scan`] that decides what it notes of an object. What `nm` finds
/// is not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ObjectScan {
    is_macho: bool,
    lazy: bool,
}

/// How the link's inputs spell their symbols, and what is looked for.
struct Scan<'a> {
    nm: &'a str,
    is_macho: bool,
    is_windows: bool,
    /// Look for shared-library functions too.
    lazy: bool,
}

impl Scan<'_> {
    /// A file's symbols for the stubs as `(name, defined)`, and the
    /// shared-library functions it references strongly / references weakly
    /// or defines (`lazy`). False unless [`global_symbols_and_weak`] read it.
    fn file(&self, path: &Path, visit: &mut dyn FnMut(&str, bool), lazy: &mut LazyRefs) -> bool {
        global_symbols_and_weak(path, self.nm, &mut |name, defined, weak| {
            let name = if self.is_macho {
                name.strip_prefix('_').unwrap_or(name)
            } else {
                name
            };
            if self.lazy && lazy_imports::is_host_function(name) {
                if weak || defined {
                    lazy.excluded.push(name.to_string());
                } else {
                    lazy.strong.push(name.to_string());
                }
            }
            if !weak {
                visit(name, defined)
            }
        })
    }

    fn object(&self, path: &Path) -> (InputSymbols, bool) {
        let mut found = InputSymbols::default();
        let InputSymbols {
            undefined,
            defined,
            lazy,
        } = &mut found;
        let whole = self.file(
            path,
            &mut |name, is_defined| {
                let names = if is_defined {
                    &mut *defined
                } else {
                    &mut *undefined
                };
                names.push(name.to_string());
            },
            lazy,
        );
        (found, whole)
    }

    /// [`Self::object`], or what an earlier build of the session read in the
    /// object of the same fingerprint.
    fn kept_object(
        &self,
        path: &Path,
        kept: Option<(&KeptSymbols, &str)>,
    ) -> Result<Arc<InputSymbols>> {
        let Some((kept, fingerprint)) = kept else {
            return Ok(Arc::new(self.object(path).0));
        };
        let question = ObjectScan {
            is_macho: self.is_macho,
            lazy: self.lazy,
        };
        let mut not_kept = None;
        let found = kept.result(
            Path::new(fingerprint),
            question,
            |()| true,
            || {
                let (symbols, whole) = self.object(path);
                if !whole {
                    not_kept = Some(symbols);
                    anyhow::bail!("not read here");
                }
                Ok(PassResult {
                    questions: (),
                    result: Arc::new(symbols),
                })
            },
        );
        not_kept.map_or(found, |symbols| Ok(Arc::new(symbols)))
    }

    fn archive(&self, path: &Path) -> (InputSymbols, bool) {
        let mut found = InputSymbols::default();
        let InputSymbols {
            undefined,
            defined,
            lazy,
        } = &mut found;
        // A program without the stdlib gets a stub for more names than one with it.
        let stubbed = |name: &str| is_stubbed(name, false, self.is_windows);
        let whole = self.file(
            path,
            &mut |name, is_defined| {
                if !is_defined {
                    if stubbed(name) {
                        undefined.push(name.to_string());
                    }
                } else if stubbed(name)
                    || perry_codegen::ext_registry::well_known_owner_for_symbol(name).is_some()
                {
                    defined.push(name.to_string());
                }
            },
            lazy,
        );
        (found, whole)
    }

    /// [`Self::archive`], or what it found in the same archive in an earlier run.
    fn kept_archive(&self, path: &Path) -> InputSymbols {
        let host = self.lazy.then(lazy_imports::host_functions_digest);
        let question = archive_answers::Question {
            name: "symbols",
            version: ARCHIVE_SYMBOLS_VERSION,
            given: format!("{} {} {host:?}", self.is_macho, self.is_windows),
            archives: &[path.to_path_buf()],
        };
        archive_answers::kept(&question, || self.archive(path))
    }
}

/// Visit every global symbol of an object or archive as `(name, defined)`,
/// with the name as the object format spells it. A file with a member the
/// native reader does not parse (LLVM bitcode) goes to `nm` whole, which
/// reports nothing for a file it cannot read either.
#[cfg(all(test, unix))]
fn global_symbols(path: &Path, nm: &str, visit: &mut dyn FnMut(&str, bool)) {
    global_symbols_and_weak(path, nm, &mut |name, defined, weak| {
        if !weak {
            visit(name, defined)
        }
    });
}

/// [`global_symbols`] with the ELF and COFF weak symbols too, as
/// `(name, defined, weak)`. False when the file could not be read or went to
/// `nm`, which may be missing or another one in the next run.
fn global_symbols_and_weak(path: &Path, nm: &str, visit: &mut dyn FnMut(&str, bool, bool)) -> bool {
    let Ok(data) = fs::read(path) else {
        return false;
    };
    match parse_members(&data) {
        Some(members) => {
            for member in &members {
                // ELF and COFF weak symbols resolve nothing: a weak reference may stay
                // undefined, and a weak definition is the no-op an extension
                // archive replaces, so its absence must still be reported.
                let macho = member.format() == object::BinaryFormat::MachO;
                for symbol in member.symbols().filter(|s| s.is_global()) {
                    match symbol.name() {
                        Ok(name) if !name.is_empty() => {
                            visit(name, !symbol.is_undefined(), !macho && symbol.is_weak())
                        }
                        _ => {}
                    }
                }
            }
            true
        }
        None => {
            nm_symbols(path, nm, &mut |name, defined| visit(name, defined, false));
            false
        }
    }
}

/// The native objects of a file. A COFF short import member is left out: it
/// defines a DLL's function, never a Perry symbol.
fn parse_members(data: &[u8]) -> Option<Vec<object::File<'_>>> {
    let Ok(archive) = object::read::archive::ArchiveFile::parse(data) else {
        return Some(vec![object::File::parse(data).ok()?]);
    };
    archive
        .members()
        .filter_map(|member| {
            let member = member.ok().and_then(|member| member.data(data).ok());
            match member {
                Some(bytes) if object::read::coff::ImportFile::parse(bytes).is_ok() => None,
                member => Some(member.and_then(|bytes| object::File::parse(bytes).ok())),
            }
        })
        .collect()
}

fn nm_symbols(path: &Path, nm: &str, visit: &mut dyn FnMut(&str, bool)) {
    let Ok(output) = std::process::Command::new(nm).arg("-g").arg(path).output() else {
        return;
    };
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts[..] {
            [_, kind, name] | [kind, name] if kind == "U" => visit(name, false),
            [_, kind, name] | [kind, name]
                if matches!(kind, "T" | "t" | "D" | "d" | "S" | "s" | "B" | "b") =>
            {
                visit(name, true)
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn an_archive_reads_as_nm_lists_it() {
        use std::collections::BTreeSet;
        use std::process::Command;

        type Symbols = BTreeSet<(String, bool)>;

        fn collect(read: impl FnOnce(&mut dyn FnMut(&str, bool))) -> Symbols {
            let mut symbols = Symbols::new();
            read(&mut |name, defined| {
                symbols.insert((name.trim_start_matches('_').to_string(), defined));
            });
            symbols
        }

        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let run = |tool: &str, args: &[PathBuf]| {
            let status = Command::new(tool).args(args).status().unwrap();
            assert!(status.success(), "{tool} {args:?}");
        };
        let sources = [
            (
                "one",
                "extern int export_a; int wrapper_b(void);\n\
                 static int hidden(void) { return export_a; }\n\
                 int user(void) { return hidden() + wrapper_b(); }\n",
            ),
            (
                "two",
                "int export_a = 3; int zeroed[4]; int other(void) { return 1; }\n\
                 __attribute__((weak)) int soft(void) { return 0; }\n",
            ),
        ];
        let mut members = vec![path("lib.a")];
        for (name, source) in sources {
            let (c, o) = (path(&format!("{name}.c")), path(&format!("{name}.o")));
            fs::write(&c, source).unwrap();
            run(
                "cc",
                &["-c".into(), "-fno-common".into(), c, "-o".into(), o.clone()],
            );
            members.push(o);
        }
        members.insert(0, "crs".into());
        run("ar", &members);

        for file in ["lib.a", "one.o"] {
            let data = fs::read(path(file)).unwrap();
            assert!(parse_members(&data).is_some(), "{file} is read natively");
            let native = collect(|visit| global_symbols(&path(file), "nm", visit));
            let nm = collect(|visit| nm_symbols(&path(file), "nm", visit));
            assert_eq!(native, nm, "{file}");
            let has = |name: &str, defined| native.contains(&(name.to_string(), defined));
            assert!(has("user", true) && has("export_a", false) && has("wrapper_b", false));
            assert!(!has("hidden", true), "a local symbol resolves nothing");
            let weak_counts = cfg!(target_vendor = "apple") && file == "lib.a";
            assert_eq!(has("soft", true), weak_counts);
            assert_eq!(has("export_a", true), file == "lib.a");
        }
    }

    /// The kept answer serves programs with and without the stdlib and with
    /// any extension call.
    #[cfg(unix)]
    #[test]
    fn an_archive_answer_holds_what_any_program_may_ask() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let source = "extern int __export_a, js_get_export, unrelated;\n\
                      int js_call_function(void) { return __export_a + js_get_export; }\n\
                      int js_bun_build(void) { return unrelated; }\n\
                      int other(void) { return 1; }\n";
        fs::write(path("one.c"), source).unwrap();
        let status = std::process::Command::new("cc")
            .arg("-c")
            .args([path("one.c"), "-o".into(), path("one.o")])
            .status();
        assert!(status.unwrap().success());
        let scan = Scan {
            nm: "nm",
            is_macho: cfg!(target_vendor = "apple"),
            is_windows: false,
            lazy: false,
        };
        let (mut found, whole) = scan.archive(&path("one.o"));
        found.undefined.sort();
        found.defined.sort();
        assert_eq!(found.undefined, ["__export_a", "js_get_export"]);
        assert_eq!(found.defined, ["js_bun_build", "js_call_function"]);
        assert!(whole);
        // Left to `nm`, and not there: nothing to keep.
        fs::write(path("lto.o"), b"BC\xC0\xDE\x35\x14\x00\x00").unwrap();
        assert!(!scan.archive(&path("lto.o")).1);
        assert!(!scan.archive(&path("gone.o")).1);
    }

    /// A session reads an object again when its fingerprint or what is asked
    /// of it is another, and keeps nothing it could not read.
    #[test]
    fn the_symbols_of_an_object_are_kept_by_its_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let object = |name: &str, symbol: &str| {
            let bytes = perry_codegen::linker::compile_ll_to_object(
                &format!(
                    "@{symbol} = global i32 0\n@__export_x = external global i32\n@used = global ptr @__export_x\n"
                ),
                Some("x86_64-unknown-linux-gnu"),
            );
            let path = dir.path().join(name);
            fs::write(&path, bytes.unwrap()).unwrap();
            path
        };
        let (a, b, gone) = (
            object("a.o", "_one"),
            object("b.o", "_two"),
            dir.path().join("gone.o"),
        );
        let kept = KeptSymbols::default();
        let elf = Scan {
            nm: "nm",
            is_macho: false,
            is_windows: false,
            lazy: false,
        };
        let read = |scan: &Scan<'_>, path: &Path, fingerprint: &str| {
            let found = scan.kept_object(path, Some((&kept, fingerprint))).unwrap();
            assert!(
                found.undefined.is_empty() || found.undefined[0].trim_matches('_') == "export_x"
            );
            found.defined.clone()
        };
        assert_eq!(read(&elf, &a, "1"), ["_one", "used"]);
        assert_eq!(read(&elf, &b, "1"), ["_one", "used"], "the same object");
        assert_eq!(read(&elf, &b, "2"), ["_two", "used"]);
        let macho = Scan {
            is_macho: true,
            ..elf
        };
        assert_eq!(read(&macho, &b, "2"), ["two", "used"]);
        assert!(read(&macho, &gone, "3").is_empty());
        assert!(!kept.keeps(Path::new("3")));
        kept.finish("symbols", |object| object == Path::new("2"));
        assert!(kept.keeps(Path::new("2")) && !kept.keeps(Path::new("1")));
    }

    #[test]
    fn a_short_import_member_does_not_send_an_archive_to_nm() {
        let mut import = vec![0, 0, 0xff, 0xff, 0, 0, 0x64, 0x86, 0, 0, 0, 0];
        let names = b"GetTickCount\0KERNEL32.dll\0";
        import.extend((names.len() as u32).to_le_bytes());
        import.extend([0, 0, 1 << 2, 0]);
        import.extend(names);
        let mut archive = b"!<arch>\n".to_vec();
        archive.extend(format!("{:<48}{:<10}`\n", "KERNEL32.dll/", import.len()).bytes());
        archive.extend(import);
        assert_eq!(
            parse_members(&archive).map(|members| members.len()),
            Some(0)
        );
    }

    /// One unreadable member must not hide the definitions of the others.
    #[test]
    fn a_file_with_an_unparsed_member_is_left_to_nm() {
        let mut archive = b"!<arch>\n".to_vec();
        let bitcode = b"BC\xC0\xDE\x35\x14\x00\x00";
        archive.extend(format!("{:<48}{:<10}`\n", "lto.o/", bitcode.len()).bytes());
        archive.extend(bitcode);
        assert!(parse_members(&archive).is_none());
        assert!(parse_members(bitcode).is_none());
    }
}
