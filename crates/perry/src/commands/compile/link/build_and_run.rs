//! `build_and_run_link` — the executable link driver extracted from
//! `link/mod.rs` to keep that file under the file-size gate (#5400 grew the
//! Windows response-file path past the 2000-line ceiling). This is a verbatim
//! move of the single ~1770-line orchestrator; all helpers it calls remain in
//! the parent `link` module and are pulled in via `use super::*`.

use super::super::post_link::KeptSymbolTable;
use super::*;
use rayon::prelude::*;

/// One link of an executable.
#[derive(Clone, Copy)]
pub(crate) struct LinkInvocation<'a> {
    pub(crate) args_input: &'a Path,
    pub(crate) ctx: &'a CompilationContext,
    pub(crate) target: Option<&'a str>,
    pub(crate) obj_paths: &'a [PathBuf],
    pub(crate) obj_fingerprints: &'a [Option<String>],
    pub(crate) compiled_features: &'a [String],
    pub(crate) runtime_lib: &'a Path,
    pub(crate) stdlib_lib: &'a Option<PathBuf>,
    pub(crate) geisterhand_libs: Option<&'a super::super::geisterhand::GeisterhandLibs>,
    /// #466 Phase 4 step 2: well-known native binding archives. Added
    /// to the link line right after `stdlib_lib`. The matching
    /// perry-stdlib feature was already stripped during the auto-
    /// optimize rebuild, so the resulting link contains exactly one
    /// copy of each `_js_<package>_*` symbol — no duplicates.
    pub(crate) well_known_libs: &'a [PathBuf],
    /// No-auto / auto-fallback keeps the full prebuilt stdlib, so the
    /// matching perry-stdlib feature was not stripped. Put wrappers first
    /// in that shape so wrapper-only handles keep using their own surface
    /// symbols instead of the bundled stdlib copies, but only after archive
    /// preparation has removed unsafe duplicate allocator/runtime objects.
    pub(crate) prefer_well_known_before_stdlib: bool,
    /// Issue #76 — `libperry_wasm_host.a` (wasmi-backed WebAssembly host
    /// runtime). Only `Some(...)` when the user passed `--enable-wasm-runtime`
    /// and the archive was located. Appended to the link command after the
    /// stdlib block so the linker resolves `perry_wasm_host_*`
    /// symbols referenced by `js_webassembly_*` shims in `perry-runtime`.
    pub(crate) wasm_host_lib: &'a Option<PathBuf>,
    pub(crate) exe_path: &'a Path,
    pub(crate) format: OutputFormat,
    /// `--debug-symbols`: keep symbols / emit a PDB so RUST_BACKTRACE
    /// panics in the compiled app symbolize. Windows-active today.
    pub(crate) debug_symbols: bool,
    /// What stays of the symbol table in the finished executable.
    pub(in crate::commands::compile) kept_symbols: KeptSymbolTable,
    /// Something reads the symbols of this link's executable.
    pub(crate) symbols_are_read: bool,
    /// `--verbose` (#6899): print the exact linker invocation before spawning
    /// it and its exit status after. The hang reported in #6899 sits between
    /// the `[strip-dedup]` line and the `Wrote executable:` line, a window that logs
    /// nothing without `--verbose`, so a report could not tell "linker never spawned" from
    /// "linker hung" from "post-link step hung". These two lines split that window.
    pub(crate) verbose: u8,
    /// The shared-library functions the inputs reference strongly, never
    /// weakly, and do not define (`symbol_stubs::generate`): a native glibc
    /// executable binds the ones its `-l` libraries define lazily
    /// (`lazy_imports`).
    pub(crate) lazy_import_candidates: &'a std::collections::BTreeSet<String>,
}

/// Construct the platform-specific linker command, append every required
/// argument (object files, libraries, frameworks, system libs, native libs,
/// geisterhand libs), invoke it, and bail on non-zero status.
///
/// Caller must have already handled the dylib output path; this function
/// only covers executable link. `args_input` is the user-supplied entry
/// `.ts` path (used for objcopy entry-stem matching on watchOS / visionOS /
/// iOS game-loop renames).
pub(crate) fn build_and_run_link(link: LinkInvocation<'_>) -> Result<LinkCacheStatus> {
    let LinkInvocation {
        args_input,
        ctx,
        target,
        obj_paths,
        obj_fingerprints,
        compiled_features,
        runtime_lib,
        stdlib_lib,
        geisterhand_libs,
        well_known_libs,
        prefer_well_known_before_stdlib,
        wasm_host_lib,
        exe_path,
        format,
        debug_symbols,
        kept_symbols,
        symbols_are_read,
        verbose,
        lazy_import_candidates,
    } = link;
    let mut stripped = false;
    // #498 - supply-chain gate. Before any prebuilt archive hits the
    // linker, hash it and compare against `perry.lock`. First build
    // writes the lockfile; subsequent builds verify. Mismatch fails
    // with an actionable diagnostic (`perry lock --update <pkg>`).
    // `PERRY_LOCK_FROZEN=1` upgrades the verify to CI mode (refuses
    // to extend the lock); `PERRY_LOCK_UPDATE=<pkg>` deliberately
    // bumps the named package's hashes. Wired here so every backend
    // (LLVM / WASM / ArkTS / HarmonyOS / Glance / SwiftUI / JS)
    // inherits the gate from one chokepoint.
    super::super::run_lock_verify_for_compile(ctx, target)?;
    if ctx.needs_stdlib && stdlib_lib.is_none() {
        super::super::library_search::check_missing_stdlib(target)?;
    }

    let platform = LinkPlatform::of(target);
    let LinkPlatform {
        is_ios,
        is_visionos,
        is_android,
        is_harmonyos,
        is_linux,
        is_windows,
        is_watchos,
        is_tvos,
        is_cross_ios,
        is_cross_visionos,
        is_cross_macos,
        is_cross_tvos,
        ..
    } = platform;
    // Fully-static musl Linux target (#4826) — a sub-case of is_linux. The
    // link command itself is built in select_linker_command (musl driver +
    // `-static`); here it only changes which system libs we request.
    let is_musl = matches!(
        target,
        Some("linux-musl") | Some("linux-x86_64-musl") | Some("linux-aarch64-musl")
    );

    // The musl target is meant for headless/serverless binaries (Lambda,
    // scratch, distroless). The GTK4 UI backend (perry/ui) links the system
    // GTK/glib/webkit stack, which is only shipped for glibc and cannot be
    // statically linked into a musl binary. Fail fast with an actionable
    // message rather than emitting cryptic undefined-symbol errors (#4826).
    if is_musl && ctx.needs_ui {
        anyhow::bail!(
            "perry/ui is not supported with the static musl Linux target \
             (--libc musl / [linux] libc = \"musl\"): the GTK4 UI backend \
             requires dynamic glibc. Build the GUI app with the default \
             (glibc) Linux target, or drop perry/ui for a headless musl build."
        );
    }
    // Android: the version script exports only the JNI entry points (see
    // below). Companion shared libraries bundled next to libperry_app.so
    // (native libraries whose `lib_name` is a `.so`, e.g. a Play Billing
    // bridge built on perry-ffi) resolve Perry's runtime C surface
    // (`perry_ffi_*`, `js_*`) from it at load time, so whatever they import
    // is added to the export list once those libraries are known.
    let mut android_exports_script: Option<PathBuf> = None;
    let mut android_companion_imports: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();

    let mut cmd = select_linker_command(
        args_input,
        ctx,
        target,
        obj_paths,
        compiled_features,
        platform,
    )?;

    // When ios-game-loop is enabled, rename _main to _perry_user_main in the
    // entry object file so the perry runtime's main() (from ios_game_loop.rs)
    // becomes the process entry point. It spawns _perry_user_main on a game thread.
    if (is_ios || is_tvos || is_visionos) && compiled_features.iter().any(|f| f == "ios-game-loop")
    {
        // Resolve an objcopy: rust-objcopy / llvm-objcopy from the host Rust
        // toolchain (macOS), then llvm-objcopy on Linux builders, then PATH.
        let objcopy = std::env::var("HOME").ok()
            .map(|h| PathBuf::from(h).join(".rustup/toolchains/stable-aarch64-apple-darwin/lib/rustlib/aarch64-apple-darwin/bin/rust-objcopy"))
            .filter(|p| p.exists())
            .or_else(|| std::env::var("HOME").ok()
                .map(|h| PathBuf::from(h).join(".rustup/toolchains/stable-aarch64-apple-darwin/lib/rustlib/aarch64-apple-darwin/bin/llvm-objcopy"))
                .filter(|p| p.exists()))
            .or_else(|| ["/usr/lib/llvm-18/bin/llvm-objcopy", "/usr/bin/llvm-objcopy-18", "/usr/bin/llvm-objcopy"]
                .iter().map(PathBuf::from).find(|p| p.exists()))
            .unwrap_or_else(|| PathBuf::from("rust-objcopy"));
        // Rename _main -> __perry_user_main so the perry runtime's main()
        // (ios_game_loop.rs) becomes the process entry point and spawns the
        // user's main on a game thread. The entry object can't be located by
        // filename — with the object cache on it's named by content hash, not
        // "main_ts" — so apply the rename to every user object. objcopy
        // --redefine-sym is a no-op on objects that don't define _main, so this
        // only ever rewrites the single entry object regardless of its name.
        for obj in obj_paths.iter() {
            let _ = Command::new(&objcopy)
                .args(["--redefine-sym", "_main=__perry_user_main"])
                .arg(obj)
                .status();
        }
    }

    for obj_path in obj_paths {
        cmd.arg(obj_path);
    }
    if let Some(platform) = super::super::app_intents_build::platform(target) {
        cmd.args(super::super::app_intents_build::link_inputs(
            ctx, &platform,
        )?);
    }
    cmd.args(super::link_pad_args());

    // HarmonyOS: pick up native C objects that build.rs scripts emitted
    // alongside the Rust artifacts. Rust's staticlib normally bundles these
    // into libperry_runtime.a, but on our macOS→OHOS cross-build the
    // `libmimalloc.a` wrapper ends up as a zero-member BSD-format archive
    // (BSD ar's `__.SYMDEF SORTED` layout — macOS-host `ar` creates it,
    // llvm-ar can't read it back), and rustc's "bundle native libs into
    // the staticlib" path silently skips it. Without us forwarding the
    // loose .o files to the final link, `libentry.so` ends up with
    // `mi_malloc_aligned` marked UND, and the OHOS dynamic linker rejects
    // dlopen with "symbol not found" at EntryAbility.onCreate time.
    //
    // We walk `target/<triple>/release/build/*/out/` and collect every
    // loose .o. This is coarser than Rust's per-crate link-lib directive
    // walking — it picks up .o files from any transitive C dep, not just
    // mimalloc — but that's a feature: the set is tiny in practice
    // (mimalloc is the only C dep in perry-runtime's closure today) and
    // any that turn out unreferenced are dead-stripped via --gc-sections.
    if is_harmonyos {
        super::harmonyos_objects::push_harmonyos_native_objects(&mut cmd, target, format);
    }

    // Dead code stripping — safe because compile_init() emits func_addr
    // calls for every class method/getter during vtable registration. These
    // serve as linker roots that keep dynamically-dispatched methods alive.
    // Node-API addons resolve their C ABI from the executable itself. Keep
    // this exact export set narrow and entirely absent from ordinary builds.
    add_node_api_host_link_args(
        &mut cmd,
        ctx,
        is_windows,
        is_linux,
        is_android,
        is_harmonyos,
        is_cross_macos,
    )?;

    // A debug build, or `PERRY_LINK_LLD=1`: lld instead of GNU ld for a
    // native glibc Linux executable built on Linux with the default function
    // layout (`elf_linker`).
    let lld = super::elf_linker::use_lld(
        cfg!(target_os = "linux")
            && is_linux
            && !is_musl
            && matches!(target, None | Some("linux"))
            && matches!(
                perry_codegen::program_function_layout(),
                perry_codegen::FunctionLayout::Default
            ),
    );
    if !is_windows {
        if is_android || is_linux || is_harmonyos {
            cmd.arg("-Wl,--gc-sections");
            // The runtime reads `__start_`/`__stop_perry_js_text` (the JS
            // text section's bounds, `error_stack_frames.rs`). By default a
            // reference to them retains every input section of that name,
            // which would keep every compiled JS function alive; with
            // start-stop-gc they retain nothing and unreferenced functions
            // are collected as before. GNU ld >= 2.37 and lld >= 13 accept
            // it; older linkers warn and ignore it.
            cmd.arg("-Wl,-z,start-stop-gc");
            // Native glibc Linux executables link at a fixed base (ET_EXEC),
            // as bun does. Every pointer in perry's static data (class method
            // slots, shape/key tables, string and closure headers, stack-map
            // function addresses) is then final at link time. As a PIE the
            // same pointers were relative relocations that ld.so applied at
            // every start: 1.74M of them for OpenCode, dirtying 32 MB of
            // `.data.rel.ro` copy-on-write before `main`.
            //
            // Why this is safe for the runtime: every image-address consumer
            // reads the load bias (`dl_iterate_phdr`'s `dlpi_addr`, `dladdr`)
            // instead of assuming one, and the fixed base (0x400000) sits
            // above the NaN-box handle band (`HANDLE_BAND_MAX` = 0x200000), so
            // a static object never classifies as a registry handle. Generated
            // and Rust objects stay PIC, and a PIC object links into a
            // fixed-base executable as is. Shared objects (plugins, Node-API
            // addons) are unaffected and still resolve the host's exports
            // dynamically. With no relative relocations left, DT_RELR
            // (`-z pack-relative-relocs`) has nothing to pack.
            //
            // Native glibc Linux only: not the static musl target, not a cross
            // link, not Android or HarmonyOS (those produce shared objects).
            if is_native_glibc_executable(is_linux, is_musl, is_android, is_harmonyos, target) {
                cmd.arg("-no-pie");
                // The unwinder (`_Unwind_*`, 13 imports) comes from
                // libgcc_eh.a instead of libgcc_s.so: one NEEDED object less
                // to map, version-check and relocate before `main`
                // (-28.5k instructions on a Freehand `--version`).
                cmd.arg("-static-libgcc");
            }
            if let Some(mode) = lld {
                super::elf_linker::add_link_args(&mut cmd, mode);
                if super::super::bootstrap::is_debug_build() {
                    stripped = kept_symbols == KeptSymbolTable::Nothing && !symbols_are_read;
                    super::elf_linker::add_debug_link_args(&mut cmd, stripped);
                }
            }
            // An Android program is a shared object, and a shared object
            // exports every default-visibility symbol: each one is a
            // --gc-sections root, so nothing in the runtime or stdlib is ever
            // collected, and references from adapters that only a linked
            // wrapper archive installs (perry-ext-http's `js_ext_http_*`,
            // `common::wrapper_imports`) stay as undefined symbols that make
            // `System.loadLibrary` fail. The Java side reaches the library
            // only through JNI, so it exports exactly that and everything
            // else is local, as in an executable. Patterns, not names: lld
            // rejects a named global the program doesn't define.
            if is_android {
                let script = ctx.cache_dir.join("android-exports.map");
                super::super::cache_files::create_dir_all(&ctx.cache_dir)?;
                super::super::cache_files::write_atomic(
                    &script,
                    android_exports_map(&android_companion_imports),
                )?;
                cmd.arg(format!("-Wl,--version-script={}", script.display()));
                // Only `dlsym` refers to the hook, so nothing else extracts its archive
                // member. Without a definition, lld ignores the option.
                cmd.arg(format!("-Wl,-u,{ANDROID_DEVICE_CHECK_HOOK}"));
                android_exports_script = Some(script);
            }
        } else if is_cross_ios || is_cross_visionos || is_cross_macos || is_cross_tvos {
            // ld64.lld called directly — no -Wl, prefix needed
            cmd.arg("-dead_strip");
        } else if is_watchos || is_visionos {
            cmd.arg("-Xlinker").arg("-dead_strip");
        } else {
            // Native macOS/iOS via clang driver
            cmd.arg("-Wl,-dead_strip");
            // A perry executable exports every external Rust/codegen symbol by
            // default — a large app binary carries a 300k-entry export trie
            // with WEAK_DEFINES set, and dyld spends ~0.9s of EVERY launch on
            // weak-def coalescing + bind resolution against it (profiled:
            // `--version` was ~80% dyld). Nothing consumes those exports —
            // plugins dlopen their own dylibs and resolve from their own
            // handle (never `dlsym(RTLD_DEFAULT/SELF)` into the host) — except
            // the plugin-host mode and a program with `@tool` methods, which
            // force-export their API via `-u` and must keep the trie. A link whose PERRY_EXTRA_LINK_ARGS names its
            // exports (the agent framework's `-exported_symbols_list`) keeps
            // exactly those; ld64 rejects both flags together.
            let names_exports = super::extra_link_args()
                .iter()
                .any(|arg| arg.contains("-exported_symbol"));
            if !ctx.needs_plugins
                && ctx.native_addons.is_empty()
                && ctx.tool_host_exports().is_empty()
                && !names_exports
            {
                cmd.arg("-Wl,-no_exported_symbols");
            }
        }
        // The runtime archives this link may pull from, for the default
        // hot-text order (`hot_text_order`).
        let stdlib_archive = stdlib_lib.as_deref().filter(|_| ctx.needs_stdlib);
        let runtime_archives: Vec<&Path> =
            std::iter::once(runtime_lib).chain(stdlib_archive).collect();
        // The script must fit the linker that runs: the native lld switch,
        // or a link line that picks lld itself (the cross links to Linux,
        // `PERRY_EXTRA_LINK_ARGS`, appended last below).
        let extra_args = super::extra_link_args();
        let runs_lld = lld.is_some()
            || super::elf_linker::driver_runs_lld(
                cmd.get_args()
                    .chain(extra_args.iter().map(std::ffi::OsStr::new)),
            );
        super::function_layout::add_link_args(
            &mut cmd,
            &ctx.cache_dir,
            platform,
            super::function_layout::DefaultOrders {
                runtime_archives: &runtime_archives,
                lld: runs_lld, // The default hot-data order: native glibc Linux executables,
                // where it was recorded and measured (`hot_data_order`).
                data_order: cfg!(target_os = "linux")
                    && is_linux
                    && !is_musl
                    && matches!(target, None | Some("linux")), // Layout only, and the shortest link is lld's without them.
                enabled: !(runs_lld && super::super::bootstrap::is_debug_build()),
            },
            verbose,
        )?;
        // PERRY_LINK_MAP=<path> — emit a linker map (which archive each symbol
        // resolves from) for diagnosing dup-symbol / shadowing bugs. Honor it on
        // every non-Windows linker, not just native macOS. GNU ld (ELF) spells
        // it `-Map=<file>`; ld64 (Apple) spells it `-map <file>`. The
        // cross-Apple linkers are driven directly (no `-Wl,` prefix).
        if let Some(map) = std::env::var_os("PERRY_LINK_MAP") {
            let map = map.to_string_lossy();
            if is_android || is_linux || is_harmonyos {
                cmd.arg(format!("-Wl,-Map,{map}"));
            } else if is_cross_ios || is_cross_visionos || is_cross_macos || is_cross_tvos {
                cmd.arg("-map").arg(map.as_ref());
            } else if is_watchos || is_visionos {
                cmd.arg("-Xlinker")
                    .arg("-map")
                    .arg("-Xlinker")
                    .arg(map.as_ref());
            } else {
                cmd.arg(format!("-Wl,-map,{map}"));
            }
        }
    } else {
        // MSVC link.exe / lld-link equivalents:
        //   /OPT:REF — drop unreferenced functions/data (= --gc-sections)
        //   /OPT:NOICF — keep every COMDAT. The table of a function's landing pads is
        //     its own `.xdata` section, found only because it follows the unwind info.
        //     Folding two equal unwind infos gives both functions one table, and a
        //     `catch` then resumes in the middle of an instruction.
        // /OPT:REF is documented as a default under /RELEASE, but Perry does not
        // pass /RELEASE so the linker falls back to /OPT:NOREF, pulling in the
        // entire perry-stdlib archive even when only a fraction is used.
        cmd.args(["/OPT:REF", "/OPT:NOICF"]);
        // A hash of the content instead of the time of the link: two builds of
        // one program are the same file.
        cmd.arg("/Brepro");
        if debug_symbols {
            // `/DEBUG` makes lld-link emit a PDB next to the .exe from the
            // debug info already present in the input objects/libs. Without
            // it, perry binaries have no symbol table and a RUST_BACKTRACE
            // panic is an unreadable list of `<unknown>` — there is no other
            // way to diagnose a runtime crash in a compiled Windows app.
            cmd.arg("/DEBUG");
        }
    }

    // Link libraries - stdlib bundles perry-runtime; runtime provides base FFI symbols.
    // Note: libperry_stdlib.a may omit some runtime symbols (js_register_class_declaration,
    // js_register_class_name, etc.) due to Rust DCE on rlib dependencies. We always
    // link libperry_runtime.a as a fallback to fill these gaps. On macOS/Linux/ELF the
    // linker uses first-definition-wins for archives, so no duplicate symbol errors arise.
    // When UI lib is also linked, it bundles its own copy of perry-runtime.
    // For Android (ELF), skip the extra runtime when UI provides it.
    // On Windows (MSVC), always link the runtime — the UI lib's rlib dependency on
    // perry-runtime may not include all symbols (e.g., perry_init_guard_check_and_set).
    // watchOS: swiftc treats duplicate symbols as errors (not warnings like clang),
    // so skip the standalone runtime when the UI lib already bundles it.
    let skip_runtime = ui_lib_provides_runtime(ctx.needs_ui, target);
    let mut source_well_known_libs = well_known_libs.to_vec();
    let mut seen_well_known = std::collections::HashSet::new();
    source_well_known_libs.retain(|path| seen_well_known.insert(path.clone()));
    // #9276: replacement evidence includes final-link reachability, not just
    // archive-index membership. ELF links are grouped to a fixed point
    // (#8930), Mach-O's linker already revisits archives, and COFF registers
    // lazy archive symbols globally. An unknown future linker stays
    // conservative and keeps the wrapper-local provider.
    let is_macos =
        matches!(target, Some("macos")) || (target.is_none() && cfg!(target_os = "macos"));
    let stdlib_resolves_retained_wrapper_refs = (ctx.needs_stdlib || is_windows)
        && (is_linux
            || is_android
            || is_harmonyos
            || is_macos
            || is_ios
            || is_visionos
            || is_watchos
            || is_tvos
            || is_windows);
    let prepare_well_known = || {
        let cacheable = std::sync::atomic::AtomicBool::new(true);
        let failed = || cacheable.store(false, std::sync::atomic::Ordering::Relaxed);
        let paths = source_well_known_libs
            .par_iter()
            .map(|wk| {
                // Wrappers precede stdlib here, so a wrapper's bundled
                // perry-runtime copy would win first-definition over stdlib's
                // and split the runtime's mutable globals in two (stdlib code
                // keeps its own copy via LTO-internal refs) — spawned async
                // tasks then starve because the event pump's wait-driver slot
                // is registered in one copy and read from the other. Drop the
                // bundled runtime members so stdlib's copy is the single
                // provider; the standalone runtime archive linked after
                // stdlib still fills any DCE gaps.
                let wk = match stdlib_lib {
                    Some(stdlib) => strip_bundled_runtime_from_well_known_lib(wk, stdlib)
                        .unwrap_or_else(|e| {
                            failed();
                            eprintln!(
                                "[strip-dedup] bundled-runtime drop skipped for {} (non-fatal): {e}",
                                wk.display()
                            );
                            // #5779: skipping this leaves two copies of perry-runtime's
                            // mutable globals; an in-process HTTP server + fetch program
                            // can then deadlock. It fails when no LLVM tool new enough to
                            // read the archives' bitcode is found — install the toolchain's
                            // llvm-tools (`rustup component add llvm-tools`) or a current LLVM.
                            eprintln!(
                                "[strip-dedup] warning: could not de-duplicate the bundled \
                                 perry-runtime — an in-process server+fetch program may \
                                 deadlock (#5779). Install `rustup component add llvm-tools` \
                                 or a current LLVM (e.g. `brew install llvm`)."
                            );
                            wk.clone()
                        }),
                    None => wk.clone(),
                };
                // Issue #5928: the runtime-specific drop above only targets
                // `perry_runtime-*` codegen units. Programs linking multiple
                // well-known libraries that each bundle a full "shared
                // tokio" HTTP stack (e.g. both `http` and `fastify`) still
                // collide on every OTHER shared transitive dependency
                // (tokio, hyper_util, h2, rustls, reqwest, ring, std, core,
                // …) — apply the general, fixed-point-safe dedup for those.
                let wk = match stdlib_lib {
                    Some(stdlib) => strip_bundled_shared_deps_from_well_known_lib(
                        &wk,
                        stdlib,
                        stdlib_resolves_retained_wrapper_refs,
                    )
                    .unwrap_or_else(|e| {
                        failed();
                        eprintln!(
                            "[strip-dedup] shared-deps drop skipped for {} (non-fatal): {e}",
                            wk.display()
                        );
                        wk.clone()
                    }),
                    None => wk.clone(),
                };
                strip_duplicate_objects_from_well_known_lib(&wk).unwrap_or_else(|error| {
                    failed();
                    eprintln!(
                        "[strip-dedup] wrapper symbol rewrite skipped for {} (non-fatal): {error}",
                        wk.display()
                    );
                    wk
                })
            })
            .collect();
        (paths, cacheable.into_inner())
    };
    let (well_known_libs, wrappers_may_precede_stdlib): (Vec<PathBuf>, bool) =
        if prefer_well_known_before_stdlib && !source_well_known_libs.is_empty() {
            let prepared = prepare_well_known_archives(
                PreparedArchiveInputs {
                    cache_dir: &ctx.cache_dir,
                    target,
                    target_triple: rust_target_triple(target),
                    compiled_features,
                    runtime_lib,
                    stdlib_lib: stdlib_lib.as_deref(),
                    well_known_libs: &source_well_known_libs,
                },
                prepare_well_known,
            );
            // ld64 can satisfy js_sqlite_prepare from the full stdlib even
            // with the chosen wrapper first. Root a wrapper-exclusive entry so
            // those handles and their registered property getter have one owner.
            if is_macos
                && prepared.safe_to_precede_stdlib
                && super::super::optimized_libs::links_better_sqlite3(
                    &source_well_known_libs,
                    target,
                )
            {
                if is_cross_macos {
                    cmd.args(["-u", "_js_better_sqlite3_open"]);
                } else {
                    cmd.arg("-Wl,-u,_js_better_sqlite3_open");
                }
            }
            (prepared.paths, prepared.safe_to_precede_stdlib)
        } else {
            (source_well_known_libs, true)
        };
    let wrappers_precede_stdlib = prefer_well_known_before_stdlib && wrappers_may_precede_stdlib;
    if prefer_well_known_before_stdlib && !wrappers_may_precede_stdlib {
        eprintln!(
            "[strip-dedup] warning: archive preparation was incomplete; linking the full stdlib before wrappers to keep its allocator and runtime authoritative"
        );
    }
    // Multiple specifiers can route to the same native archive (`http` and
    // `https` both select perry_ext_http). They were de-duplicated before the
    // archive-preparation pass so the expensive transform also runs once.
    // #8930: the archives below reference each other in BOTH directions and
    // ELF `ld` scans each once — bracket them (see `ElfArchiveGroup`).
    let archive_group = ElfArchiveGroup::open(
        &mut cmd,
        !is_windows && (is_linux || is_android || is_harmonyos),
        !skip_runtime || ctx.needs_stdlib || !well_known_libs.is_empty(),
    );
    if !skip_runtime {
        if ctx.needs_stdlib || is_windows {
            // On Windows/MSVC, always try to link stdlib because codegen unconditionally
            // declares all stdlib extern functions, creating import references that MSVC
            // won't dead-strip. On macOS/Linux, the linker ignores unreferenced archives.
            if let Some(stdlib) = stdlib_lib {
                // COFF archives must have one authoritative Rust dependency
                // graph. Put selected wrappers first, then let stdlib fill the
                // unresolved surface. The stdlib staticlib already bundles
                // perry-runtime, so Windows must not add it again.
                if wrappers_precede_stdlib {
                    for wk in &well_known_libs {
                        cmd.arg(wk);
                    }
                }
                // Tier-3 (tvOS/watchOS) std-duplication dedup; no-op elsewhere.
                cmd.arg(dedup_stdlib_for_tier3(target, stdlib));
                // #466 Phase 4 step 2: well-known bindings normally join the
                // link line right after perry-stdlib so they cover the exact
                // `_js_*` symbol gap that was just opened by stripping the
                // corresponding feature from the perry-stdlib rebuild.
                //
                // Non-Windows archive linkers retain the historical repeat for
                // stdlib bridge references. On Windows each wrapper appears
                // exactly once; if there was no wrapper-first pass, put it here.
                if !is_windows || !wrappers_precede_stdlib {
                    for wk in &well_known_libs {
                        cmd.arg(wk);
                    }
                }
                // Also link runtime for symbols DCE'd from stdlib's bundled
                // perry-runtime; on tier-3 it's first stripped of stdlib's objects.
                if !is_android && !is_windows {
                    // #5000 (macOS/Linux): the standalone runtime archive is built
                    // WITHOUT the `stdlib` feature, so it also defines the no-op
                    // stdlib_stubs (js_fetch_with_options, js_headers_new,
                    // js_request_new, js_ws_*, js_readline_*). With ELF/Mach-O
                    // first-definition-wins those stubs can satisfy the user's
                    // fetch ref before perry-stdlib's real impls, so `fetch()`
                    // no-ops and a program awaiting it hangs. When this build
                    // actually uses stdlib (fetch / ws / readline), localize those
                    // stub symbols in a copy of the runtime so perry-stdlib wins.
                    let runtime_for_link = if ctx.uses_fetch || ctx.needs_stdlib {
                        localize_stdlib_stub_symbols(runtime_lib, stdlib)
                    } else {
                        runtime_lib.to_path_buf()
                    };
                    cmd.arg(dedup_runtime_for_tier3(target, &runtime_for_link, stdlib));
                }
            } else {
                if ctx.needs_stdlib {
                    perry_parser::say!(
                        "Warning: stdlib required but {} not found, using runtime-only",
                        if is_windows {
                            "perry_stdlib.lib"
                        } else {
                            "libperry_stdlib.a"
                        }
                    );
                }
                cmd.arg(runtime_lib);
            }
        } else {
            // Runtime-only linking — no stdlib needed.
            //
            // #5000 (Linux GTK4 UI): a bare UI program has
            // `ctx.needs_stdlib == false`, so perry-stdlib isn't linked above —
            // but the GTK4 UI branch below force-links it with
            // `--whole-archive --allow-multiple-definition` to satisfy glib
            // trampolines that call js_stdlib_process_pending /
            // js_promise_run_microtasks. With first-definition-wins, the
            // unlocalized runtime stubs linked here would shadow stdlib's real
            // impls, leaving those pumps as no-ops. Localize the runtime's stub
            // symbols first so stdlib wins, mirroring the needs_stdlib path.
            let force_stdlib_for_linux_ui =
                is_linux && ctx.needs_ui && find_ui_library(target).is_some();
            let runtime_for_link = if force_stdlib_for_linux_ui {
                match stdlib_lib.clone().or_else(|| find_stdlib_library(target)) {
                    Some(stdlib) => localize_stdlib_stub_symbols(runtime_lib, &stdlib),
                    None => runtime_lib.to_path_buf(),
                }
            } else {
                runtime_lib.to_path_buf()
            };
            cmd.arg(&runtime_for_link);
        }
    } else if ctx.needs_stdlib {
        // Android + UI: runtime is provided by UI lib, but stdlib must still be linked
        // separately (UI lib does not bundle perry-stdlib).
        if let Some(stdlib) = stdlib_lib {
            if wrappers_precede_stdlib {
                for wk in &well_known_libs {
                    cmd.arg(wk);
                }
            }
            // The stdlib (linked first) bundles its own `jni` crate copy; left
            // global, its AttachGuard functions shadow perry-ui-android's and
            // the jni frame-level check aborts in PerryBridge.nativeInit.
            let ndk_bin = std::env::var_os("ANDROID_NDK_HOME").and_then(|ndk| {
                std::path::Path::new(&ndk_clang_path(&ndk.to_string_lossy()))
                    .parent()
                    .map(|p| p.to_path_buf())
            });
            let stdlib = if is_android {
                localize_bundled_jni_in_stdlib(stdlib, ndk_bin.as_deref())
            } else {
                stdlib.clone()
            };
            cmd.arg(&stdlib);
            // #466 Phase 4 step 2: see the parallel comment in the
            // non-Android branch above.
            for wk in &well_known_libs {
                cmd.arg(wk);
            }
        } else {
            perry_parser::say!("Warning: stdlib required but libperry_stdlib.a not found");
        }
    }
    // Optional archives can provide runtime-level services (for example the
    // component engine) without requiring perry-stdlib. The branches above
    // append them only when a stdlib archive is actually linked.
    let wrappers_linked_with_stdlib =
        (ctx.needs_stdlib || (!skip_runtime && is_windows)) && stdlib_lib.is_some();
    if !wrappers_linked_with_stdlib {
        for library in &well_known_libs {
            cmd.arg(library);
        }
    }
    archive_group.close(&mut cmd);

    // Issue #76 — wasmi host runtime, opt-in via `--enable-wasm-runtime`.
    // Append after stdlib so the linker can resolve `perry_wasm_host_*`
    // symbols referenced by the always-present `js_webassembly_*` FFIs in
    // perry-runtime.
    if let Some(wasm_host) = wasm_host_lib {
        cmd.arg(wasm_host);
    }

    if is_windows {
        cmd.arg(format!("/OUT:{}", exe_path.display()));
    } else {
        cmd.arg("-o").arg(exe_path).arg("-lc");
    }

    // For plugin hosts, export symbols so dlopen'd plugins can resolve them.
    // Plugins are dylibs loaded via dlopen — they need to resolve:
    //   1. hone_host_api_* (plugin→host calls)
    //   2. js_*/perry_* (Perry runtime used by compiled plugin code)
    // We use -u to prevent dead_strip from removing these, keeping binary size small.
    if ctx.needs_plugins {
        if is_windows {
            // Windows: write a per-build `.def` file listing the runtime +
            // plugin-manager exports and pass `/DEF:<path>` to link.exe. This
            // is the MSVC equivalent of `-rdynamic` / `-Wl,-u,_<sym>` —
            // symbols listed in EXPORTS survive dead-strip and become visible
            // to `LoadLibraryW`'d plugin DLLs via `GetProcAddress`.
            //
            // Use `NAME <exe>` rather than `LIBRARY <dll>`: this code path
            // links a host .exe, and `LIBRARY` tells link.exe the output is
            // a DLL named `<stem>.dll`. link.exe would then emit a
            // `<stem>.exp` carrying `/OUT:<stem>.dll` and reject the
            // resulting .exe as a non-Win32 application (LNK4070 is
            // emitted and ignored, but the EXE itself is broken). `NAME`
            // declares the output file name without that side effect.
            let def_path =
                std::env::temp_dir().join(format!("perry_plugin_host_{}.def", std::process::id()));
            if let Ok(mut def_file) = fs::File::create(&def_path) {
                let _ = writeln!(
                    def_file,
                    "NAME {}",
                    exe_path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("perry_host")
                );
                let _ = writeln!(def_file, "EXPORTS");
                for sym in PLUGIN_HOST_SYMBOLS {
                    let _ = writeln!(def_file, "    {}", sym);
                }
                // Enumerate every `js_*` / `perry_*` symbol from the auto-built
                // runtime + stdlib .lib archives. Plugins reference these via
                // `GetProcAddress` after `LoadLibraryW`, so the host must
                // export them — listing only the static PLUGIN_HOST_SYMBOLS
                // subset leaves hundreds of `js_gc_*`, `js_array_*`,
                // `js_string_*` etc. unresolved at LoadLibrary time and the
                // DLL fails to initialize (Win32 error 1114 =
                // ERROR_DLL_INIT_FAILED). The `llvm-nm` enumeration
                // guarantees the full surface; it costs ~5000 .def lines and
                // a few hundred ms of `nm` time per link.
                let mut libs: Vec<std::path::PathBuf> = vec![runtime_lib.to_path_buf()];
                if let Some(s) = stdlib_lib {
                    libs.push(s.clone());
                }
                if let Some(nm_path) = find_llvm_tool("llvm-nm") {
                    let mut all_syms: std::collections::BTreeSet<String> =
                        std::collections::BTreeSet::new();
                    for lib in &libs {
                        if !std::path::Path::new(lib).exists() {
                            continue;
                        }
                        if let Ok(out) = std::process::Command::new(&nm_path)
                            .args(["--extern-only", "--defined-only"])
                            .arg(lib)
                            .output()
                            && out.status.success()
                        {
                            let text = String::from_utf8_lossy(&out.stdout);
                            for line in text.lines() {
                                // llvm-nm format: "<addr> <type> <name>" e.g.
                                //   "00000000 T _js_array_alloc"
                                //   "00000000 B PERRY_CLASS_FIELD_INLINE_GUARD_DISABLED"
                                //   "00000000 D __imp_PERRY_CLASS_FIELD_INLINE_GUARD_DISABLED"
                                // We capture T (text), B (BSS), D (data), R (rodata) and
                                // skip the __imp_ PE-import stubs (the leading-underscore
                                // non-prefixed name is the actual export).
                                let mut parts = line.split_whitespace();
                                let _addr = parts.next();
                                let ty = parts.next();
                                let name_field = parts.next();
                                if let (Some(ty), Some(rest)) = (ty, name_field) {
                                    if !matches!(ty, "T" | "B" | "D" | "R") {
                                        continue;
                                    }
                                    let bare = rest.strip_prefix('_').unwrap_or(rest);
                                    let export_name =
                                        if let Some(stripped) = bare.strip_prefix("__imp_") {
                                            stripped
                                        } else {
                                            bare
                                        };
                                    if export_name.starts_with("js_")
                                        || export_name.starts_with("perry_")
                                        || export_name.starts_with("PERRY_")
                                    {
                                        all_syms.insert(export_name.to_string());
                                    }
                                }
                            }
                        }
                    }
                    for s in &all_syms {
                        let _ = writeln!(def_file, "    {}", s);
                    }
                    eprintln!(
                        "[perry] plugin-host .def: {} symbols ({} base + enumerated)",
                        all_syms.len() + PLUGIN_HOST_SYMBOLS.len(),
                        PLUGIN_HOST_SYMBOLS.len()
                    );
                }
            }
            cmd.arg(format!("/DEF:{}", def_path.display()));
        } else {
            #[cfg(target_os = "macos")]
            {
                // Force-keep all functions from plugin-related native libraries
                for native_lib in &ctx.native_libraries {
                    if native_lib.module.contains("plugin") {
                        for func in &native_lib.functions {
                            cmd.arg(format!("-Wl,-u,_{}", func.name));
                        }
                    }
                }
                // Force-keep Perry runtime symbols that plugin dylibs reference.
                // These are collected from the Perry runtime's public API.
                // Using -u tells the linker "treat as referenced" so dead_strip keeps them.
                for sym in PLUGIN_HOST_SYMBOLS {
                    cmd.arg(format!("-Wl,-u,_{}", sym));
                }
            }
            #[cfg(target_os = "linux")]
            {
                cmd.arg("-rdynamic");
            }
        }
    }

    if is_watchos {
        watchos_frameworks::append_watchos_frameworks(&mut cmd, compiled_features);
    } else if is_ios {
        mobile_system_libs::ios(&mut cmd, ctx);
    } else if is_visionos {
        mobile_system_libs::visionos(&mut cmd);
    } else if is_tvos {
        mobile_system_libs::tvos(&mut cmd);
    } else if is_harmonyos {
        mobile_system_libs::harmonyos(&mut cmd);
    } else if is_android {
        mobile_system_libs::android(&mut cmd);
        // Stub for JNI_GetCreatedJavaVMs: the jni-sys crate declares this extern
        // symbol, but Android has no libjvm.so and libnativehelper.so is only
        // available at API 31+. Perry gets the JavaVM from JNI_OnLoad and never
        // calls this function, so compile a no-op C stub to satisfy the linker.
        let stub_dir = std::env::temp_dir().join(format!("perry_jni_stub_{}", std::process::id()));
        std::fs::create_dir_all(&stub_dir).ok();
        let stub_c = stub_dir.join("jni_stub.c");
        let stub_o = stub_dir.join("jni_stub.o");
        std::fs::write(
            &stub_c,
            concat!(
                "typedef int jint;\n",
                "typedef jint jsize;\n",
                "jint JNI_GetCreatedJavaVMs(void **vm_buf, jsize buf_len, jsize *n_vms) {\n",
                "    if (n_vms) *n_vms = 0;\n",
                "    return 0;\n",
                "}\n",
            ),
        )
        .ok();
        let ndk_home = std::env::var("ANDROID_NDK_HOME").unwrap_or_default();
        // #1508 (host toolchain tag) + #5740 (no `.cmd` wrapper on Windows —
        // this stub compile hit the same defect as the link driver, and a failed
        // spawn here is silent: `stub_ok` goes false and the link then dies on an
        // undefined `JNI_GetCreatedJavaVMs`). `-target` is passed below.
        let ndk_clang = ndk_clang_path(&ndk_home);
        let clang_target = android_target(target)
            .expect("Android JNI stub branch requires a recognized Android target")
            .clang_target;
        let stub_ok = Command::new(&ndk_clang)
            .args(["-c", "-fPIC", "-target", clang_target])
            .arg("-o")
            .arg(&stub_o)
            .arg(&stub_c)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if stub_ok {
            cmd.arg(&stub_o);
        }
    } else if is_linux {
        // Linux system libraries (cross-compile target)
        // Allow multiple definitions: stdlib bundles perry-runtime symbols,
        // and we also link perry-runtime directly for symbols DCE'd from stdlib.
        // macOS Mach-O uses first-definition-wins natively; ELF linkers need this flag.
        cmd.arg("-Wl,--allow-multiple-definition")
            // perry-runtime defines the C math names on glibc (perry-math
            // `c-abi`): libm.so stays NEEDED only if a user or native object
            // still calls a libm function perry does not provide. Ubuntu's gcc
            // links as needed by default, Fedora's and Arch's do not.
            .arg("-Wl,--push-state,--as-needed")
            .arg("-lm")
            .arg("-Wl,--pop-state")
            .arg("-lpthread")
            .arg("-ldl");
        // No -lssl/-lcrypto: perry-stdlib bundles its own OpenSSL
        // (openssl-sys `vendored`) and TLS is rustls, so nothing links the
        // system libraries and users need no OpenSSL dev package.
    } else if is_windows {
        windows_link::add_system_libs(&mut cmd, target);
        windows_link::embed_app_manifest(&mut cmd, ctx.needs_ui);
    } else {
        // macOS frameworks for the stdlib (rustls platform verifier /
        // keychain, DNS, iconv), UI, plugins, and geisterhand.
        // Gate on `!is_harmonyos` so the macOS host doesn't leak its
        // frameworks into ELF cross-compile targets that fall through this
        // `else` branch — `cfg!(target_os = "macos")` is true whenever we're
        // running ON macOS, regardless of the actual target.
        //
        if (cfg!(target_os = "macos") || is_cross_macos) && !is_harmonyos {
            super::macos_libs::add_system_libs(&mut cmd, ctx);
        }

        // On Linux (native, not cross-compiling to macOS), link against system libraries
        if cfg!(target_os = "linux") && !is_cross_macos {
            cmd.args(super::linux_dylib_libs::LINUX_DYLIB_SYSTEM_LIBS);
        }
    }

    // Issue #607 — watchOS targets always link the UI lib regardless of
    // `ctx.needs_ui`. The watchOS Swift template (`PerryWatchApp.swift`)
    // unconditionally references four `@_silgen_name`'d Rust symbols
    // (`perry_watchos_tree_version` / `perry_watchos_toggle_changed` /
    // `perry_watchos_toast_seq` / `perry_watchos_toast_dismiss`) that
    // live in `libperry_ui_watchos.a`. A console-only TS program has
    // `needs_ui = false`, so the UI lib would not be added to the
    // link line, leaving those four symbols undefined and the link
    // failing. Forcing the UI lib for watchOS adds ~MBs but unblocks
    // `console.log("ok")`-only programs from compiling.
    let force_ui = is_watchos;
    if ctx.needs_ui || force_ui {
        // When geisterhand is enabled, prefer the geisterhand-enabled UI lib
        // (it contains widget registration calls that the normal lib doesn't have)
        let ui_lib_option = if let Some(libs) = geisterhand_libs {
            Some(libs.ui.clone())
        } else {
            find_ui_library(target)
        };
        if let Some(ui_lib) = ui_lib_option {
            let winui_import_library = if matches!(target, Some("windows-winui")) {
                Some(winui_assets::winui_bootstrap_import_library(&ui_lib)?)
            } else {
                None
            };
            // The UI staticlib bundles perry_runtime + Rust std. When perry-stdlib
            // is also linked (which bundles the same), duplicate symbols cause
            // crashes (conflicting static state initialization). Strip fully
            // duplicated members by symbol-set evidence on Apple and Windows;
            // members with UI-specific monomorphizations are retained. Android
            // remains untouched because skip_runtime=true makes the UI lib the
            // sole provider of perry-runtime symbols.
            let ui_lib = if is_android && ctx.needs_stdlib && stdlib_lib.is_some() {
                // The Android UI archive bundles perry-runtime WITHOUT the
                // `stdlib` feature, so it also carries the no-op
                // `stdlib_stubs` (js_stdlib_init_dispatch,
                // js_stdlib_process_pending, js_fetch_with_options, …). Linked
                // before perry-stdlib they win, and fetch never runs (#5000's
                // shadowing, on Android). Localize them so stdlib's real
                // bodies bind.
                localize_stdlib_stub_symbols(&ui_lib, stdlib_lib.as_ref().unwrap())
            } else if is_android || is_visionos {
                ui_lib
            } else {
                // #8455: the trim's evidence set must equal the archives that
                // will actually be on this link line. stdlib joins it when
                // `ctx.needs_stdlib || is_windows` (the arm above), and on
                // Linux unconditionally (appended after the UI lib below). A
                // pure-UI ld64 program links neither — counting stdlib's
                // symbols anyway dropped the UI lib's bundled-std members that
                // the thin-LTO runtime archive does not export (e.g.
                // `<Stdout as Write>::flush` from `PerryTestExitTarget::
                // test_exit`), failing every UI doc-test at link.
                let stdlib_on_link_line: Option<PathBuf> = if is_linux {
                    stdlib_lib.clone().or_else(|| find_stdlib_library(target))
                } else if ctx.needs_stdlib || is_windows {
                    stdlib_lib.clone()
                } else {
                    None
                };
                let stdlib_evidence = match stdlib_on_link_line {
                    Some(ref path) => StdlibEvidence::Linked(path.as_path()),
                    None => StdlibEvidence::NotLinked,
                };
                let trimmed = match strip_duplicate_objects_from_lib_with_evidence(
                    &ui_lib,
                    stdlib_evidence,
                ) {
                    Ok(trimmed) => trimmed,
                    Err(e) => {
                        eprintln!("[strip-dedup] skipped for UI lib (non-fatal): {e}");
                        ui_lib
                    }
                };
                // #5920 follow-up: the prebuilt UI lib bundles dependency
                // copies (perry-runtime, std, itoa, …) from a foreign crate
                // graph, so the member-name trim above can never drop them
                // against a locally rebuilt (auto-optimized) stdlib. On Mach-O
                // both copies then load and ld64.lld fails with duplicate
                // `_js_*` / std externs. Localize every bundled global that
                // the actually-linked stdlib/runtime provide, so UI references
                // rebind to the single linked copy. Linux tolerates the
                // duplicates via --allow-multiple-definition, so restrict to
                // the ld64 shapes.
                if is_linux || is_windows {
                    trimmed
                } else {
                    // #8455: same evidence rule for the localize pass — only
                    // rebind UI globals to archives actually on the link line.
                    // Localizing against an unlinked stdlib turns the UI lib's
                    // own definition local while the external reference stays
                    // unresolved.
                    let mut linked_refs: Vec<&Path> = vec![runtime_lib];
                    if let Some(ref s) = stdlib_on_link_line {
                        linked_refs.push(s.as_path());
                    }
                    match dedup_ui_lib_against_linked_libs(&trimmed, &linked_refs) {
                        Ok(deduped) => deduped,
                        Err(e) => {
                            eprintln!("[strip-dedup] UI linked-lib dedup skipped (non-fatal): {e}");
                            trimmed
                        }
                    }
                }
            };
            if is_windows {
                // lld-link scans archives left-to-right once. The UI lib is
                // linked before user code objects, so UI symbols aren't yet
                // undefined when the lib is scanned. /WHOLEARCHIVE forces all
                // objects from the archive to be included unconditionally.
                cmd.arg(format!("/WHOLEARCHIVE:{}", ui_lib.display()));
                if let Some(import_library) = winui_import_library {
                    cmd.arg(import_library);
                }
            } else {
                cmd.arg(&ui_lib);
            }

            if is_watchos {
                // SwiftUI/WatchKit already linked above
            } else if is_ios || is_visionos || is_tvos {
                // UIKit already linked above
            } else if is_android {
                // Allow multiple definitions from perry-runtime in both UI lib and native libs
                cmd.arg("-Wl,--allow-multiple-definition");
            } else if is_linux {
                // Allow multiple definitions from perry-runtime in both stdlib and UI lib
                cmd.arg("-Wl,--allow-multiple-definition");
                // libperry_ui_gtk4.a's glib::source::trampoline_local
                // closures call perry-stdlib's js_stdlib_process_pending /
                // js_promise_run_microtasks. When ctx.needs_stdlib is false
                // (bare UI program), stdlib isn't linked via the earlier
                // path — add it here, AFTER the UI lib, so ld pulls the
                // real pump implementations for exactly those references.
                // --allow-multiple-definition above lets its bundled
                // perry-runtime copy coexist with libperry_runtime.a. The
                // async-bridge feature is force-enabled for UI builds (see
                // build_optimized_libs), so the real js_stdlib_process_pending
                // is guaranteed present in libperry_stdlib.a. (When
                // ctx.needs_stdlib is true, stdlib already sits BEFORE the
                // UI lib on the link line; this second occurrence resolves
                // the UI trampoline references that weren't yet undefined
                // during the first left-to-right archive scan.)
                //
                // Demand-driven (plain archive) linking, NOT
                // `--whole-archive` (#6029): the prebuilt full stdlib
                // bundles its Rust deps' native C archives (aws-lc via
                // reqwest/rustls, sqlite, brotli, …), and force-including
                // every member also pulls objects nothing references.
                // aws-lc's `hrss.o` calls `poly_Rq_mul`, whose defining
                // assembly object (`hrss/asm/poly_rq_mul.S`) is missing
                // from aws-lc-sys's cc-builder file list on linux x86_64,
                // so `--whole-archive` would turn that latent upstream gap into
                // a hard `undefined reference to aws_lc_0_41_0_poly_Rq_mul`
                // for every GUI app linked against the prebuilt stdlib —
                // and would drag in the stdlib's `js_ext_http_*` references with
                // perry-ext-http nowhere on the link line. Demand-driven pulling never loads those
                // members. It is sound for the pumps because the runtime
                // archive linked earlier had its no-op stdlib stubs
                // localized (see force_stdlib_for_linux_ui / #5000): the
                // UI lib's pump references stay undefined until this
                // archive is scanned, so ld takes them from perry-stdlib.
                let linux_stdlib_for_ui =
                    stdlib_lib.clone().or_else(|| find_stdlib_library(target));
                if let Some(ref stdlib) = linux_stdlib_for_ui {
                    cmd.arg(stdlib);
                }
                // GTK4 / PulseAudio / GStreamer / libshumate / WebKitGTK
                // system libs, each via pkg-config with a hardcoded fallback
                // (#181, #423, #517, #658) — see linux_ui_libs.rs.
                linux_ui_libs::add_linux_ui_system_libs(&mut cmd);
            } else if is_windows {
                // Win32 system libs already linked above
            } else {
                if cfg!(target_os = "macos") || is_cross_macos {
                    super::macos_libs::add_ui_frameworks(&mut cmd);
                }
            }

            match format {
                OutputFormat::Text => {
                    println!("Linking perry/ui (native UI) from {}", ui_lib.display())
                }
                OutputFormat::Json => {}
            }
        } else {
            let windows_rust_triple = windows_target_arch(target)
                .map(WindowsTargetArch::rust_triple)
                .unwrap_or("x86_64-pc-windows-msvc");
            let windows_ui_build_cmd =
                format!("cargo build --release -p perry-ui-windows --target {windows_rust_triple}");
            let windows_winui_build_cmd = format!(
                "cargo build --release -p perry-ui-windows-winui --target {windows_rust_triple}"
            );
            let (lib_name, build_cmd) = if is_watchos {
                (
                    "libperry_ui_watchos.a",
                    "cargo +nightly build -Z build-std=std,panic_abort --release -p perry-ui-watchos --target aarch64-apple-watchos (or --target aarch64-apple-watchos-sim for the simulator)",
                )
            } else if is_tvos {
                (
                    "libperry_ui_tvos.a",
                    "cargo build --release -p perry-ui-tvos --target aarch64-apple-tvos",
                )
            } else if is_visionos {
                (
                    "libperry_ui_visionos.a",
                    "cargo build --release -p perry-ui-visionos --target aarch64-apple-visionos-sim",
                )
            } else if is_ios {
                (
                    "libperry_ui_ios.a",
                    "cargo build --release -p perry-ui-ios --target aarch64-apple-ios-sim",
                )
            } else if is_android {
                let triple = android_target(target)
                    .expect("Android library diagnostic requires a recognized target")
                    .rust_triple;
                (
                    "libperry_ui_android.a",
                    // Two audiences here: a binary-install user (WinGet/Scoop/npm,
                    // no source tree) can't run cargo, so point them at the
                    // prebuilt cross bundle first; the from-source build follows
                    // for workspace users. #1529 — the dlopen'd cdylib needs the
                    // global-dynamic TLS model, and `tls-model` is `-Z`-gated, so
                    // RUSTC_BOOTSTRAP=1 lets it through on a stable rustc.
                    if triple == "x86_64-linux-android" {
                        "from a perry checkout: RUSTC_BOOTSTRAP=1 RUSTFLAGS=\"-Z tls-model=global-dynamic\" cargo build --release -p perry-ui-android --target x86_64-linux-android"
                    } else {
                        "either (a) drop libperry_ui_android.a next to perry under aarch64-linux-android/release/ from the prebuilt perry-cross-aarch64-linux-android.tar.gz release asset, or (b) from a perry checkout: RUSTC_BOOTSTRAP=1 RUSTFLAGS=\"-Z tls-model=global-dynamic\" cargo build --release -p perry-ui-android --target aarch64-linux-android"
                    },
                )
            } else if is_linux {
                (
                    "libperry_ui_gtk4.a",
                    "cargo build --release -p perry-ui-gtk4 --target x86_64-unknown-linux-gnu",
                )
            } else if matches!(target, Some("windows-winui")) {
                (
                    "perry_ui_windows_winui.lib",
                    windows_winui_build_cmd.as_str(),
                )
            } else if is_windows {
                ("perry_ui_windows.lib", windows_ui_build_cmd.as_str())
            } else {
                (
                    "libperry_ui_macos.a",
                    "cargo build --release -p perry-ui-macos",
                )
            };
            return Err(anyhow!(
                "perry/ui imported but {} not found. Build with: {}",
                lib_name,
                build_cmd
            ));
        }
    }

    // Reuse the prepared set; rediscovery can select a different runtime.
    if let Some(libs) = geisterhand_libs {
        cmd.arg(&libs.server);
        cmd.arg(runtime_lib);
        if is_linux || is_android {
            cmd.arg("-Wl,--allow-multiple-definition");
        }
        // On Windows, force-include geisterhand registry symbols from stdlib.
        // lld-link scans archives left-to-right once, so the stdlib's
        // geisterhand objects are skipped on first scan (no references yet).
        // /INCLUDE forces the linker to pull in the specific symbols.
        if is_windows {
            cmd.arg("/INCLUDE:perry_geisterhand_queue_action");
            cmd.arg("/INCLUDE:perry_geisterhand_queue_action1");
            cmd.arg("/INCLUDE:perry_geisterhand_queue_state_set");
            cmd.arg("/INCLUDE:perry_geisterhand_request_screenshot");
            cmd.arg("/INCLUDE:perry_geisterhand_register");
            cmd.arg("/INCLUDE:perry_geisterhand_pump");
            cmd.arg("/INCLUDE:perry_geisterhand_start");
            cmd.arg("/INCLUDE:perry_geisterhand_free_string");
            cmd.arg("/INCLUDE:perry_geisterhand_get_closure");
            cmd.arg("/INCLUDE:perry_geisterhand_get_registry_json");
            // Allow duplicate symbols from re-linked stdlib objects
            cmd.arg("/FORCE:MULTIPLE");
        }
        match format {
            OutputFormat::Text => println!("Linking geisterhand (in-process fuzzer)"),
            OutputFormat::Json => {}
        }
    }

    // Build and link external native libraries from perry.nativeLibrary manifests.
    // Swift sources are deduplicated across the loop — modules sharing the same
    // package.json all see the same swift_sources entries, but each file should
    // be compiled + linked once. Without this, swift's mangled symbols for
    // structs/classes duplicate N times.
    let mut seen_swift_sources: std::collections::HashSet<PathBuf> =
        std::collections::HashSet::new();
    for native_lib in &ctx.native_libraries {
        if let Some(ref target_config) = native_lib.target_config {
            if !target_config.available {
                if let (OutputFormat::Text, Some(reason)) =
                    (format, target_config.unavailable_reason.as_deref())
                {
                    println!(
                        "Skipping native library {} for this target: {}",
                        native_lib.module, reason
                    );
                }
                continue;
            }

            match format {
                OutputFormat::Text => {
                    println!("Building native library: {} ...", native_lib.module)
                }
                OutputFormat::Json => {}
            }

            // Issue #860 — prebuilt-distribution shortcut. When the
            // wrapper's manifest specified a `prebuilt:` path that
            // resolved to an on-disk static library, skip the cargo
            // build entirely and link the prebuilt archive directly.
            // `frameworks` / `libs` / `pkgConfig` / `lib_dirs` are
            // still honored below — those are linker flags the host
            // toolchain needs regardless of where the `.a` came from.
            if let Some(prebuilt) = target_config.prebuilt.as_ref() {
                if !prebuilt.exists() {
                    return Err(anyhow!(
                        "Prebuilt native library declared by {} not found at {}. \
                         If this package is distributed via npm `optionalDependencies` \
                         (esbuild/sharp pattern), make sure the per-platform subpackage \
                         is installed for the current host/target.",
                        native_lib.module,
                        prebuilt.display()
                    ));
                }
                if native_lib.handed_only {
                    let stdlib = stdlib_lib.clone().or_else(|| find_stdlib_library(target));
                    let runtime: Vec<&Path> = std::iter::once(runtime_lib)
                        .chain(stdlib.as_deref())
                        .collect();
                    handed_imports::verify(&native_lib.module, prebuilt, &runtime)
                        .map_err(|e| anyhow!(e))?;
                }
                cmd.arg(prebuilt);
                match format {
                    OutputFormat::Text => {
                        println!("Linking prebuilt native library: {}", prebuilt.display())
                    }
                    OutputFormat::Json => {}
                }
            } else {
                // Build the Rust crate
                let cargo_toml = target_config.crate_path.join("Cargo.toml");
                if cargo_toml.exists() {
                    // Tier 3 targets (tvOS, watchOS) need nightly + build-std
                    let is_tier3 = matches!(
                        target,
                        Some("tvos")
                            | Some("tvos-simulator")
                            | Some("watchos")
                            | Some("watchos-simulator")
                    );

                    // #505: optionally wrap the cargo invocation in
                    // `sandbox-exec` on macOS to deny network and
                    // restrict FS writes during `build.rs` execution.
                    // Off by default for backwards compat; opted into
                    // via `PERRY_SANDBOX_BUILDRS=1`. Packages listed
                    // in `perry.allowUnsandboxedBuild` are exempt.
                    let mut cargo_cmd =
                        super::super::sandbox_buildrs::wrap_cargo_command(ctx, &native_lib.module);
                    if is_tier3 {
                        cargo_cmd.arg("+nightly");
                    }
                    cargo_cmd
                        .arg("build")
                        .arg("--release")
                        .arg("--manifest-path")
                        .arg(&cargo_toml);

                    // perry.toml `[native-library."<pkg>"]` feature
                    // forwarding — see native_features.rs.
                    native_features::apply_native_library_override(
                        &mut cargo_cmd,
                        args_input,
                        &ctx.project_root,
                        &native_lib.module,
                        matches!(format, OutputFormat::Text),
                    );

                    if let Some(triple) = rust_target_triple(target) {
                        cargo_cmd.arg("--target").arg(triple);
                    }

                    if is_tier3 {
                        // Match perry-runtime's std build flags exactly so the std
                        // rlibs are bit-identical and dedupe at link time. Without
                        // this, native libs pull in a parallel std with different
                        // metadata hashes and the final Swift-driven link fails
                        // with hundreds of duplicate-symbol errors. The flags are
                        // the workspace's own `[unstable]` build-std settings.
                        cargo_cmd.args(workspace_build_std_args());
                    }

                    // For Android, ensure 16 KB page size alignment (required by Google Play),
                    // and force the global-dynamic TLS model (#1529): the native lib's TLS
                    // relocations are baked into the dlopen'd `libperry_app.so`, so an
                    // Initial-Executable model (rustc's android default) crashes at load.
                    if is_android {
                        let tls_flag =
                            super::super::optimized_libs::android_global_dynamic_tls_rustflag(
                                &mut cargo_cmd,
                            );
                        let rustflags_env = format!(
                            "CARGO_TARGET_{}_RUSTFLAGS",
                            android_target(target)
                                .expect("Android native build requires a recognized target")
                                .rust_triple
                                .to_uppercase()
                                .replace('-', "_")
                        );
                        cargo_cmd.env(
                            rustflags_env,
                            format!("-C link-arg=-Wl,-z,max-page-size=16384 {tls_flag}"),
                        );
                    }

                    // For HarmonyOS, point cargo at the OHOS SDK's clang + sysroot
                    // so cc-rs and rustc's linker invocation actually use the
                    // cross-toolchain instead of falling back to the host `cc`.
                    if is_harmonyos
                        && let Some(sdk) = super::super::library_search::find_harmonyos_sdk()
                    {
                        for (k, v) in
                            super::super::library_search::harmonyos_cross_env(&sdk, target)
                        {
                            cargo_cmd.env(k, v);
                        }
                    }
                    // #1508: For Android, do the same with the NDK so cc-rs can
                    // compile native C deps (libsqlite3-sys / libmimalloc-sys
                    // / etc.) using the NDK clang. Without this, cc-rs falls
                    // back to the host `cc` and fails with
                    // `failed to find tool "clang.exe"` on Windows (and
                    // architecturally-mismatched objects on Unix).
                    if is_android && let Some(ndk) = std::env::var_os("ANDROID_NDK_HOME") {
                        for (k, v) in super::super::library_search::android_cross_env(
                            std::path::Path::new(&ndk),
                            target,
                        ) {
                            cargo_cmd.env(k, v);
                        }
                    }

                    // #1303 — when the wrapper crate's `build.rs` gates an
                    // optional vendored SDK on an env var (`frameworks_env`)
                    // and the dev declared a project-relative `framework_dir`
                    // in `perry.toml [google_auth]`, export the resolved
                    // absolute path so `build.rs` opts the real SDK in. This
                    // fires on the local machine AND on the `perry publish`
                    // worker (where the dev's shell env doesn't transfer, but
                    // the uploaded perry.toml + dir do). If the env var is
                    // already set we re-export the same value — idempotent.
                    if let Some(env_name) = target_config.frameworks_env.as_deref()
                        && let Some(dir) = resolve_optional_framework_dir(env_name, args_input)
                        && dir.is_dir()
                    {
                        cargo_cmd.env(env_name, &dir);
                    }

                    crate::commands::cargo_paths::remap_paths(
                        &mut cargo_cmd,
                        rust_target_triple(target),
                    );
                    let cargo_status =
                        super::super::tool_output::run_internal_tool(&mut cargo_cmd, verbose)?;
                    if !cargo_status.success() {
                        return Err(anyhow!(
                            "Failed to build native library crate for {}: {}",
                            native_lib.module,
                            target_config.crate_path.display()
                        ));
                    }
                }

                // Find and link the static library
                let lib_name = &target_config.lib_name;
                if !lib_name.is_empty() {
                    // Search in the crate's target directory first, then standard paths.
                    // Refs #564: probe both `target/release/` and
                    // `target/<host-triple>/release/` for native builds — cargo
                    // writes to the triple-prefixed dir when a default target is
                    // pinned via `[build] target` / `CARGO_BUILD_TARGET` /
                    // `rust-toolchain.toml`.
                    let crate_target_dir = target_config.crate_path.join("target");
                    let lib_path = super::super::library_search::locate_native_lib_artifact(
                        &crate_target_dir,
                        target,
                        lib_name,
                    );

                    if let Some(lib) = lib_path {
                        let lib = dedup_native_lib_for_tier3(target, lib_name, lib);
                        if native_lib.handed_only {
                            let stdlib = stdlib_lib.clone().or_else(|| find_stdlib_library(target));
                            let runtime: Vec<&Path> = std::iter::once(runtime_lib)
                                .chain(stdlib.as_deref())
                                .collect();
                            handed_imports::verify(&native_lib.module, &lib, &runtime)
                                .map_err(|e| anyhow!(e))?;
                        }
                        // For shared libraries (.so) on Android, use -L/-l so the linker
                        // records just the soname (not the full build path) in DT_NEEDED.
                        if is_android && lib_name.ends_with(".so") {
                            if let Some(dir) = lib.parent() {
                                cmd.arg(format!("-L{}", dir.display()));
                            }
                            // Strip "lib" prefix and ".so" suffix for -l flag
                            let stem = lib_name.strip_prefix("lib").unwrap_or(lib_name);
                            let stem = stem.strip_suffix(".so").unwrap_or(stem);
                            cmd.arg(format!("-l{}", stem));
                            for symbol in perry_imports_of_shared_lib(&lib) {
                                cmd.arg(format!("-Wl,-u,{symbol}"));
                                android_companion_imports.insert(symbol);
                            }
                        } else {
                            // When building a plugin host on macOS, force-load plugin-related native
                            // libraries so their symbols are available for dlopen'd plugin dylibs.
                            let force_load = cfg!(target_os = "macos")
                                && ctx.needs_plugins
                                && native_lib.module.contains("plugin");
                            if force_load {
                                cmd.arg(format!("-Wl,-force_load,{}", lib.display()));
                            } else if is_windows && lib.extension().is_some_and(|e| e == "lib") {
                                // On Windows, link native staticlibs directly —
                                // /FORCE:MULTIPLE handles duplicate symbols.
                                cmd.arg(&lib);
                            } else {
                                cmd.arg(&lib);
                            }
                        }
                        match format {
                            OutputFormat::Text => {
                                println!("Linking native library: {}", lib.display())
                            }
                            OutputFormat::Json => {}
                        }
                    } else {
                        return Err(anyhow!(
                            "Native library {} not found after building {} crate",
                            lib_name,
                            native_lib.module
                        ));
                    }
                }
            } // closes else of `if let Some(prebuilt) = ...` (issue #860)

            // Add platform frameworks
            for framework in &target_config.frameworks {
                cmd.arg("-framework").arg(framework);
            }

            // Issue #1304 — vendored-SDK frameworks (e.g. GoogleSignIn
            // for `@perryts/google-auth`). These live in a directory the
            // app dev built/downloaded locally, named by the wrapper's
            // `frameworks_env` env var. When that var is set and resolves
            // to an existing directory, add it as a framework search path
            // (`-F <dir>`) and emit one `-framework <name>` per declared
            // `optional_frameworks` entry. When it's unset (or points at
            // something that isn't a directory) we skip silently: the
            // wrapper's `#if canImport(...)` Swift bridge already compiles
            // a no-SDK fallback path, so the binary still links and
            // returns a runtime "framework not linked" result rather than
            // failing with undefined `GID*` symbols.
            //
            // Contract is static frameworks only — `-framework` links the
            // archive directly with no `.app/Frameworks/` embed + rpath.
            //
            // #1303 — the search dir resolves from the `frameworks_env` env
            // var (local) or, when unset, the project-relative
            // `perry.toml [google_auth].framework_dir` (so a `perry publish`
            // worker build links the real SDK instead of the stub).
            if let Some(env_name) = target_config.frameworks_env.as_deref()
                && !target_config.optional_frameworks.is_empty()
            {
                match resolve_optional_framework_dir(env_name, args_input) {
                    Some(dir) if dir.is_dir() => {
                        cmd.arg("-F").arg(&dir);
                        for framework in &target_config.optional_frameworks {
                            cmd.arg("-framework").arg(framework);
                        }
                        if let OutputFormat::Text = format {
                            println!(
                                "Linking {} optional framework(s) for {} ({})",
                                target_config.optional_frameworks.len(),
                                native_lib.module,
                                dir.display()
                            );
                        }
                    }
                    Some(dir) => {
                        if let OutputFormat::Text = format {
                            println!(
                                "Skipping optional frameworks for {}: {:?} is not a directory",
                                native_lib.module,
                                dir.display()
                            );
                        }
                    }
                    None => {
                        // Neither env var nor framework_dir → silent skip
                        // (the wrapper's canImport fallback keeps linking).
                    }
                }
            }

            // Add library search paths. MSVC link.exe takes `/LIBPATH:`;
            // every other linker we drive (clang/ld on Apple, gcc/ld on
            // Linux/Android/HarmonyOS) understands `-L`. Mirror the
            // `target_config.libs` branch immediately below so a
            // `targets.windows.libDirs` entry actually resolves the
            // `{lib}.lib` lookups instead of being a silent no-op.
            for lib_dir in &target_config.lib_dirs {
                if is_windows {
                    cmd.arg(format!("/LIBPATH:{}", lib_dir.display()));
                } else {
                    cmd.arg(format!("-L{}", lib_dir.display()));
                }
            }

            // Add platform libraries
            for lib in &target_config.libs {
                if is_windows {
                    cmd.arg(format!("{}.lib", lib));
                } else {
                    cmd.arg(format!("-l{}", lib));
                }
            }

            // Add pkg-config libraries
            for pkg in &target_config.pkg_config {
                pkg_config::validate_pkg_config_name(pkg)?;
                if let Ok(output) = Command::new("pkg-config").args(["--libs", pkg]).output()
                    && output.status.success()
                {
                    let libs = String::from_utf8_lossy(&output.stdout);
                    for flag in libs.split_whitespace() {
                        cmd.arg(flag);
                    }
                }
            }

            for backend in &target_config.backends {
                if !backend.available
                    && let (OutputFormat::Text, Some(reason)) =
                        (format, backend.unavailable_reason.as_deref())
                {
                    println!(
                        "Skipping {} backend for {}: {}",
                        backend.backend.as_str(),
                        native_lib.module,
                        reason
                    );
                }
            }

            for backend in select_available_backend_link_metadata(target_config) {
                if let Some(prebuilt) = backend.prebuilt.as_ref() {
                    if !prebuilt.exists() {
                        return Err(anyhow!(
                            "Prebuilt {} backend library declared by {} not found at {}. \
                             Install the matching optional dependency or update \
                             perry.nativeLibrary.targets.<target>.backends.{}.prebuilt.",
                            backend.backend.as_str(),
                            native_lib.module,
                            prebuilt.display(),
                            backend.backend.as_str()
                        ));
                    }
                    cmd.arg(prebuilt);
                    match format {
                        OutputFormat::Text => println!(
                            "Linking prebuilt {} backend library: {}",
                            backend.backend.as_str(),
                            prebuilt.display()
                        ),
                        OutputFormat::Json => {}
                    }
                }

                for framework in &backend.frameworks {
                    cmd.arg("-framework").arg(framework);
                }
                for lib_dir in &backend.lib_dirs {
                    if is_windows {
                        cmd.arg(format!("/LIBPATH:{}", lib_dir.display()));
                    } else {
                        cmd.arg(format!("-L{}", lib_dir.display()));
                    }
                }
                for lib in &backend.libs {
                    if is_windows {
                        cmd.arg(format!("{}.lib", lib));
                    } else {
                        cmd.arg(format!("-l{}", lib));
                    }
                }
                for pkg in &backend.pkg_config {
                    pkg_config::validate_pkg_config_name(pkg)?;
                    if let Ok(output) = Command::new("pkg-config").args(["--libs", pkg]).output()
                        && output.status.success()
                    {
                        let libs = String::from_utf8_lossy(&output.stdout);
                        for flag in libs.split_whitespace() {
                            cmd.arg(flag);
                        }
                    }
                }
            }

            // Issue #5812 item 2 — auto-append the Windows system libs that
            // wgpu's graphics backends reference but cargo's `#[link]` attrs
            // on the wgpu crate don't cover (d3dcompiler / opengl32). Without
            // them a Windows app linking a wgpu-backed native ext failed with
            // LNK2019 unresolved externals (the reporter patched the link
            // line by hand). See `windows_wgpu_backend_syslibs`.
            if is_windows {
                for syslib in super::windows_wgpu_backend_syslibs(target_config) {
                    cmd.arg(syslib);
                }
            }

            // Compile manifest-declared Swift sources to object files and
            // append them to the link line. Used by `--features watchos-swift-app`
            // so a native lib can ship its own `@main struct App: App`.
            if !target_config.swift_sources.is_empty() {
                if !is_watchos {
                    return Err(anyhow!(
                        "perry.nativeLibrary.targets.<target>.swift_sources is only supported on watchos/watchos-simulator"
                    ));
                }
                let swift_sdk = if target == Some("watchos-simulator") {
                    "watchsimulator"
                } else {
                    "watchos"
                };
                // arm64_32 watchOS (Series 4-8 / SE): opt-in, matches the app
                // binary's triple in platform_cmd.rs so the native @main lib
                // links against the same arch.
                let swift_arm64_32 =
                    target == Some("watchos") && std::env::var("PERRY_WATCHOS_ARM64_32").is_ok();
                let swift_watchos_min =
                    std::env::var("PERRY_WATCHOS_MIN").unwrap_or_else(|_| "11.0".to_string());
                let swift_triple_owned;
                let swift_triple = if target == Some("watchos-simulator") {
                    "arm64-apple-watchos10.0-simulator"
                } else if swift_arm64_32 {
                    swift_triple_owned = format!("arm64_32-apple-watchos{}", swift_watchos_min);
                    swift_triple_owned.as_str()
                } else {
                    "arm64-apple-watchos26.0"
                };
                let swift_sysroot = String::from_utf8(
                    Command::new("xcrun")
                        .args(["--sdk", swift_sdk, "--show-sdk-path"])
                        .output()?
                        .stdout,
                )?
                .trim()
                .to_string();
                let swiftc = String::from_utf8(
                    Command::new("xcrun")
                        .args(["--sdk", swift_sdk, "--find", "swiftc"])
                        .output()?
                        .stdout,
                )?
                .trim()
                .to_string();

                let swift_obj_dir =
                    std::env::temp_dir().join(format!("perry_swift_{}", std::process::id()));
                std::fs::create_dir_all(&swift_obj_dir).ok();

                for swift_src in &target_config.swift_sources {
                    if !swift_src.exists() {
                        return Err(anyhow!(
                            "Swift source not found: {} (declared in {}'s nativeLibrary.swift_sources)",
                            swift_src.display(),
                            native_lib.module
                        ));
                    }
                    let canonical = swift_src
                        .canonicalize()
                        .unwrap_or_else(|_| swift_src.clone());
                    if !seen_swift_sources.insert(canonical) {
                        continue;
                    }
                    let stem = swift_src
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("swift_src");
                    let obj_out = swift_obj_dir.join(format!("{}.o", stem));
                    let mut swift_cmd = Command::new(&swiftc);
                    swift_cmd
                        .arg("-target")
                        .arg(swift_triple)
                        .arg("-sdk")
                        .arg(&swift_sysroot)
                        .arg("-parse-as-library")
                        .arg("-emit-object")
                        .arg("-O")
                        .arg("-o")
                        .arg(&obj_out)
                        .arg(swift_src);
                    let status =
                        super::super::tool_output::run_internal_tool(&mut swift_cmd, verbose)?;
                    if !status.success() {
                        return Err(anyhow!(
                            "Failed to compile Swift source: {}",
                            swift_src.display()
                        ));
                    }
                    cmd.arg(&obj_out);
                    match format {
                        OutputFormat::Text => {
                            println!("Linking Swift object: {}", obj_out.display())
                        }
                        OutputFormat::Json => {}
                    }
                }
            }

            // Metal sources are compiled + packed into <app>.app/default.metallib
            // after the `.app` bundle is created below. Just validate the target
            // here so we fail early with a clear message instead of silently
            // dropping shaders on non-Apple-bundle targets.
            if !target_config.metal_sources.is_empty()
                && !matches!(
                    target,
                    Some("ios")
                        | Some("ios-simulator")
                        | Some("tvos")
                        | Some("tvos-simulator")
                        | Some("watchos")
                        | Some("watchos-simulator")
                        | Some("visionos")
                        | Some("visionos-simulator")
                )
            {
                return Err(anyhow!(
                    "perry.nativeLibrary.targets.<target>.metal_sources is only supported on ios / ios-simulator / tvos / tvos-simulator / watchos / watchos-simulator / visionos / visionos-simulator"
                ));
            }
        }
    }

    // macOS privacy APIs (including camera/microphone requests made by
    // WKWebView) consult the process Info.plist for usage-description keys.
    // Keep the linked binary's embedded metadata identical to its macOS app
    // bundle metadata; the standalone executable remains available as well.
    // Without this, WKWebView media capture can be denied by the platform even
    // when WKUIDelegate grants the web-origin permission.
    let is_macos_executable =
        (target.is_none() && cfg!(target_os = "macos")) || matches!(target, Some("macos"));
    let mut embedded_info_plist_path: Option<PathBuf> = None;
    if ctx.needs_ui && is_macos_executable {
        let exe_stem = exe_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("perry-app");
        let info_plist = super::super::bundle_macos::info_plist(ctx, args_input, exe_path);
        let plist_path = std::env::temp_dir().join(format!(
            "perry-embedded-info-{}-{}.plist",
            std::process::id(),
            exe_stem
        ));
        fs::write(&plist_path, info_plist)?;
        embedded_info_plist_path = Some(plist_path.clone());
        if is_cross_macos {
            cmd.arg("-sectcreate")
                .arg("__TEXT")
                .arg("__info_plist")
                .arg(&plist_path);
        } else {
            cmd.arg(format!(
                "-Wl,-sectcreate,__TEXT,__info_plist,{}",
                plist_path.display()
            ));
        }
    }

    if let Some(script) = &android_exports_script
        && !android_companion_imports.is_empty()
    {
        fs::write(script, android_exports_map(&android_companion_imports))?;
    }

    let mut link_cache_status = prepare_link_cache_status(
        &ctx.cache_dir,
        target,
        &cmd,
        LinkObjects {
            paths: obj_paths,
            fingerprints: obj_fingerprints,
        },
        exe_path,
        kept_symbols,
        ctx.pass_results.as_deref().map(|kept| &kept.link),
    );
    link_cache_status.stripped = stripped;
    if !link_cache_status.linked {
        if let Some(path) = embedded_info_plist_path {
            let _ = fs::remove_file(path);
        }
        winui_assets::deploy_winui_runtime_assets(target, ctx.needs_ui, exe_path)?;
        return Ok(link_cache_status);
    }

    // Windows hosts cap a spawned process's command line (`CreateProcess` ~32
    // KiB); a link with many object files — ≥~450 local modules (e.g. dense
    // barrel `export *` re-exports, or the `@earendil-works/pi-ai` module
    // graph) — overflows it and fails with `The filename or extension is too
    // long. (os error 206)` before the linker even starts. Route the whole
    // argument vector through a linker *response file* (`@file`), which
    // `link.exe` / `lld-link` (and `clang`/`cc`) read instead of the command
    // line, so the invocation no longer scales with module count. Other hosts
    // take the same path once the arguments are large: macOS caps them at
    // 1 MiB (`link_args_need_response_file`).
    // `PERRY_FORCE_LINK_RESPONSE_FILE=1` forces the path for testing.
    cmd.args(super::extra_link_args());

    // Lazy binding (`lazy_imports`): the stub object first on the line and one
    // `--wrap` per function, so each binds on its first call instead of all
    // before `main`. After the link-cache key: the stubs follow from the
    // inputs the key covers.
    let mut lazy_stubs_to_clean: Option<PathBuf> = None;
    if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) && is_native_glibc_executable(is_linux, is_musl, is_android, is_harmonyos, target)
    {
        let names = super::lazy_imports::wrapped_functions(lazy_import_candidates, cmd.get_args());
        if !names.is_empty() {
            fs::create_dir_all(&ctx.cache_dir)?;
            // per process: two compiles of one project share its cache dir
            let stubs = ctx
                .cache_dir
                .join(format!("lazy-imports-{}.o", std::process::id()));
            fs::write(&stubs, super::lazy_imports::stub_object(&names)?)?;
            cmd = super::lazy_imports::with_first_input(&cmd, &stubs);
            cmd.args(super::lazy_imports::wrap_args(&names));
            lazy_stubs_to_clean = Some(stubs);
        }
    }

    // The start tier of the default hot-text order (`hot_text_start`): the
    // runtime functions this program's start run reaches, read from the
    // inputs of this link. After the link-cache key, like the stubs above.
    // Not for the CTEVAL runner (it links the `_cteval` archives): it runs
    // once, inside the compile.
    let mut start_script_to_clean: Option<PathBuf> = None;
    let runner_link = runtime_lib
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.ends_with("_cteval"));
    if !runner_link {
        let stdlib_archive = stdlib_lib.as_deref().filter(|_| ctx.needs_stdlib);
        let runtime_archives: Vec<&Path> =
            std::iter::once(runtime_lib).chain(stdlib_archive).collect();
        if let Some((start_cmd, script)) = super::hot_text_start::apply(
            &cmd,
            obj_paths,
            &runtime_archives,
            &ctx.cache_dir,
            verbose,
        ) {
            cmd = start_cmd;
            start_script_to_clean = Some(script);
        }
    }

    // A kept link says what it read. Asked after the link-cache key too: the
    // answer is no part of the executable.
    let read_by_link = (link_cache_status.is_kept()
        && is_native_glibc_executable(is_linux, is_musl, is_android, is_harmonyos, target)
        && super::elf_linker::driver_runs_lld(cmd.get_args()))
    .then(|| {
        ctx.cache_dir
            .join(format!("link-inputs-{}.d", std::process::id()))
    });
    let library_dirs = super::link_inputs::library_dirs(cmd.get_args());
    if let Some(answer) = &read_by_link {
        fs::create_dir_all(&ctx.cache_dir)?;
        super::link_inputs::ask(&mut cmd, answer);
    }

    let mut response_file_to_clean: Option<PathBuf> = None;
    if cfg!(target_os = "windows")
        || std::env::var_os("PERRY_FORCE_LINK_RESPONSE_FILE").is_some()
        || link_args_need_response_file(cmd.get_args())
    {
        // MSVC-style quoting for the native-Windows linker (link.exe/lld-link);
        // GNU-style for a clang/cc driver (the forced-test path on macOS/Linux).
        let msvc_quoting = cfg!(target_os = "windows") && is_windows;
        if let Some((rsp_cmd, rsp_path)) = rewrite_link_with_response_file(&cmd, msvc_quoting) {
            cmd = rsp_cmd;
            response_file_to_clean = Some(rsp_path);
        }
    }

    // #6899 breadcrumbs: everything between `[strip-dedup]` and
    // `Wrote executable:` would otherwise run silently, so a hang in this window is
    // unattributable. Print the spawn and the return, on stderr like the
    // strip-dedup lines, flushed via eprintln's line buffering.
    if verbose > 0 {
        let program = cmd.get_program().to_string_lossy().into_owned();
        let rendered: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        eprintln!("[link] invoking: {} {}", program, rendered.join(" "));
    }
    let status_result = super::super::tool_output::run_internal_tool_with_errors(&mut cmd, verbose);
    if verbose > 0 {
        match &status_result {
            Ok((status, _)) => eprintln!("[link] linker exited: {status}"),
            Err(e) => eprintln!("[link] linker spawn failed: {e}"),
        }
    }
    if let Some(answer) = read_by_link {
        if matches!(&status_result, Ok((status, _)) if status.success()) {
            let tools = match well_known_libs.is_empty() {
                true => Vec::new(),
                false => super::archive_cache::archive_tools(),
            };
            let tools = tools.into_iter().flatten().collect();
            link_cache_status.inputs = super::link_inputs::answered(
                &cmd,
                &answer,
                obj_paths,
                &ctx.cache_dir,
                tools,
                library_dirs,
            );
        }
        let _ = fs::remove_file(answer);
    }
    if let Some(path) = response_file_to_clean {
        let _ = fs::remove_file(path);
    }
    if let Some(path) = lazy_stubs_to_clean {
        let _ = fs::remove_file(path);
    }
    if let Some(path) = start_script_to_clean {
        let _ = fs::remove_file(path);
    }
    if let Some(path) = embedded_info_plist_path {
        let _ = fs::remove_file(path);
    }
    let (status, linker_errors) = anyhow::Context::with_context(status_result, || {
        let linker = Path::new(cmd.get_program());
        format!("Cannot start the linker {}", linker.display())
    })?;

    if !status.success() {
        // A name a native file declares as a C function and nothing defines.
        if let Some(missing) = super::super::native_files::missing_c_functions(ctx, &linker_errors)
        {
            return Err(anyhow!("Linking failed: {missing}"));
        }
        if output_in_use(exe_path) {
            return Err(anyhow!(
                "Linking failed: the output file {} is in use. Close the program that uses it and build again",
                exe_path.display()
            ));
        }
        return Err(anyhow!("Linking failed"));
    }

    winui_assets::deploy_winui_runtime_assets(target, ctx.needs_ui, exe_path)?;

    Ok(link_cache_status)
}

/// `-Zbuild-std` / `-Zbuild-std-features` exactly as the workspace's
/// `.cargo/config.toml` `[unstable]` table sets them for every perry archive.
/// A native crate built outside the workspace gets them on its command line.
/// The optional device check of a native library, which `perry-ui-android`'s
/// `device_check` finds with `dlsym`.
const ANDROID_DEVICE_CHECK_HOOK: &str = "perry_device_unsupported_reason";

fn output_in_use(exe_path: &Path) -> bool {
    // ERROR_SHARING_VIOLATION. The text of the linker is in the language of the
    // system, and its LNK1104 names a missing library just as well. Windows lets
    // a running program be opened for appending, so it is opened for writing.
    cfg!(windows)
        && fs::OpenOptions::new()
            .write(true)
            .open(exe_path)
            .is_err_and(|e| e.raw_os_error() == Some(32))
}

/// The Android version script: the JNI entry points and the device check hook
/// (patterns: lld rejects a named global the program doesn't define) plus, by
/// name, the Perry symbols that bundled companion `.so` files import.
fn android_exports_map(companion_imports: &std::collections::BTreeSet<String>) -> String {
    let mut map = format!(
        "{{\n  global:\n    Java_*;\n    JNI_On*;\n    ANativeActivity_on*;\n    {ANDROID_DEVICE_CHECK_HOOK}*;\n"
    );
    for symbol in companion_imports {
        map.push_str(&format!("    {symbol};\n"));
    }
    map.push_str("  local:\n    *;\n};\n");
    map
}

/// The undefined dynamic symbols of a shared library that Perry's runtime
/// or stdlib provide (`perry_*` / `js_*`). Empty if llvm-nm is unavailable.
fn perry_imports_of_shared_lib(lib: &Path) -> Vec<String> {
    let Some(nm) = find_llvm_tool("llvm-nm") else {
        return Vec::new();
    };
    let Ok(out) = Command::new(nm)
        .args(["-D", "--undefined-only", "--format=just-symbols"])
        .arg(lib)
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().split('@').next().unwrap_or("").to_string())
        .filter(|s| s.starts_with("perry_") || s.starts_with("js_"))
        .collect()
}

fn workspace_build_std_args() -> Vec<String> {
    const CONFIG: &str = include_str!("../../../../../../.cargo/config.toml");
    let config: toml::Table = CONFIG.parse().expect("workspace .cargo/config.toml parses");
    let list = |key: &str| -> String {
        config
            .get("unstable")
            .and_then(|unstable| unstable.get(key))
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_else(|| panic!("workspace .cargo/config.toml lacks [unstable] {key}"))
    };
    vec![
        format!("-Zbuild-std={}", list("build-std")),
        format!("-Zbuild-std-features={}", list("build-std-features")),
    ]
}

/// A native glibc Linux executable: not the static musl target, not a cross
/// link, not Android or HarmonyOS (those produce shared objects).
fn is_native_glibc_executable(
    is_linux: bool,
    is_musl: bool,
    is_android: bool,
    is_harmonyos: bool,
    target: Option<&str>,
) -> bool {
    is_linux && !is_musl && !is_android && !is_harmonyos && matches!(target, None | Some("linux"))
}

#[cfg(test)]
mod native_glibc_link_tests {
    use super::is_native_glibc_executable as native;

    #[test]
    fn only_native_glibc_executables_qualify() {
        assert!(native(true, false, false, false, None));
        assert!(native(true, false, false, false, Some("linux")));
        assert!(!native(true, true, false, false, None));
        assert!(!native(true, false, true, false, None));
        assert!(!native(true, false, false, true, None));
        assert!(!native(false, false, false, false, None));
        assert!(!native(
            true,
            false,
            false,
            false,
            Some("aarch64-linux-android")
        ));
    }
}

#[cfg(test)]
mod android_exports_tests {
    /// A pattern, because most apps have no hook and lld rejects an undefined exact name.
    #[test]
    fn the_optional_device_check_hook_is_exported() {
        let map = super::android_exports_map(&Default::default());
        let (global, local) = map.split_once("local:").expect("a local section");
        assert!(global.contains("perry_device_unsupported_reason*;"));
        assert!(local.contains("*;"));
    }
}

#[cfg(test)]
mod workspace_build_std_tests {
    #[test]
    fn native_crates_get_the_workspace_std() {
        assert_eq!(
            super::workspace_build_std_args(),
            vec![
                "-Zbuild-std=std,panic_abort".to_string(),
                "-Zbuild-std-features=".to_string(),
            ]
        );
    }
}

#[cfg(all(test, windows))]
mod output_in_use_tests {
    use super::output_in_use;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn only_a_held_output_is_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("app.exe");
        assert!(!output_in_use(&exe), "a missing output");
        std::fs::write(&exe, b"MZ").unwrap();
        assert!(!output_in_use(&exe), "a free output");
        let running = dir.path().join("running.exe");
        std::fs::copy(std::env::var_os("ComSpec").unwrap(), &running).unwrap();
        let mut child = std::process::Command::new(&running)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let in_use = output_in_use(&running);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(in_use, "a running output");
        let _held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&exe)
            .unwrap();
        assert!(output_in_use(&exe), "an output held for reading only");
    }
}
