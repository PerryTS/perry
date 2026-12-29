//! Run command - compile and launch a TypeScript file in one step

use anyhow::{Context, Result, anyhow, bail};
use clap::Args;
use console::style;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::compile::target_packages::{PackageKind, is_packaged};
use super::compile::web_target;
use super::compile::{CompileArgs, CompileResult};
use crate::{OutputFormat, Platform};

mod android;
mod android_signing;
mod android_template;
mod devices;
mod entry;
mod launch;
mod metadata;
mod remote;
mod resign;
mod static_server;
mod web_runtime;

pub use android::{build_and_run_android, build_and_run_wearos, install_and_launch_android};
pub use devices::{
    DeviceInfo, detect_android_devices, detect_booted_simulators, detect_booted_tv_simulators,
    detect_booted_visionos_simulators, detect_booted_watch_simulators, detect_ios_devices,
    is_wear_os_device, pick_device, pick_from_list,
};
pub use entry::{can_compile_locally, resolve_entry_file, resolve_target, rust_target_triple};
pub use launch::{launch, launch_ios_device, launch_ios_simulator, launch_native};
pub use metadata::{
    build_device_credentials, find_project_root, read_app_metadata, read_perry_toml_ios,
};
pub use remote::{copy_dir_recursive, remote_build_and_launch};
pub use resign::{
    create_dev_profile_via_api, read_ios_app_group_from_toml,
    read_ios_push_notifications_from_toml, resign_for_development, try_sign_existing_dev_profile,
};

#[derive(Args, Debug)]
#[command(after_help = "\
Examples:
  perry run src/main.ts
  perry run ios
  perry run -- --port 3000")]
pub struct RunArgs {
    /// Platform to run on (default: this computer), then the file to compile
    #[arg(value_name = "PLATFORM|FILE")]
    pub positional: Vec<String>,

    /// Apple simulator to use
    #[arg(long, value_name = "UDID")]
    pub simulator: Option<String>,

    /// Apple device to use
    #[arg(long, value_name = "UDID")]
    pub device: Option<String>,

    /// Include WebAssembly support even if the source never names WebAssembly
    #[arg(long, help_heading = "Build")]
    pub enable_wasm_runtime: bool,

    /// Check types with the project's own TypeScript before compiling
    #[arg(long)]
    pub type_check: bool,

    /// C library for Linux: glibc (default) or musl, which makes a fully static program
    #[arg(long, help_heading = "Build")]
    pub libc: Option<String>,

    /// Compile on this computer, and fail if it lacks the tools
    #[arg(long)]
    pub local: bool,

    /// Compile on Perry's build server
    #[arg(long)]
    pub remote: bool,

    /// Include a server that lets tests control the user interface
    #[arg(long, help_heading = "UI testing")]
    pub enable_geisterhand: bool,

    /// Port of the test server, which this flag also turns on (default: 7676)
    #[arg(long, value_name = "PORT", help_heading = "UI testing")]
    pub geisterhand_port: Option<u16>,

    /// Do not open a browser for the web platform
    #[arg(long)]
    pub no_open: bool,

    /// Arguments for the program, after --
    #[arg(last = true)]
    pub program_args: Vec<String>,
}

impl RunArgs {
    /// Parse the positional arguments into an optional platform and optional input path.
    /// If the first positional arg is a known platform name, it's used as the platform;
    /// otherwise it's treated as the input file/directory.
    pub fn parse_positional(&self) -> (Option<Platform>, Option<PathBuf>) {
        let mut iter = self.positional.iter();
        let first = match iter.next() {
            Some(v) => v,
            None => return (None, None),
        };

        // Try to parse as a platform
        if let Some(platform) = parse_platform(first) {
            let input = iter.next().map(PathBuf::from);
            (Some(platform), input)
        } else {
            // Not a platform — treat as input path
            (None, Some(PathBuf::from(first)))
        }
    }
}

pub fn parse_platform(s: &str) -> Option<Platform> {
    match s.to_lowercase().as_str() {
        "macos" => Some(Platform::Macos),
        "ios" => Some(Platform::Ios),
        "visionos" => Some(Platform::Visionos),
        "watchos" => Some(Platform::Watchos),
        "tvos" => Some(Platform::Tvos),
        "android" => Some(Platform::Android),
        "wearos" | "wear" | "wear-os" => Some(Platform::Wearos),
        "linux" => Some(Platform::Linux),
        "windows" => Some(Platform::Windows),
        "web" => Some(Platform::Web),
        "web-runtime" => Some(Platform::WebRuntime),
        "wasm" => Some(Platform::Wasm),
        "web-legacy" => Some(Platform::WebLegacy),
        _ => None,
    }
}

pub fn run(
    args: RunArgs,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
    quiet: bool,
) -> Result<()> {
    // 0. Parse positional args into platform + input
    let (platform, input_path) = args.parse_positional();

    // 1. Resolve entry file
    let input = resolve_entry_file(input_path.as_deref())?;

    // 2. Resolve target and device
    let (target, device_udid) = resolve_target(platform, &args)?;

    let web_runtime = target.as_deref() == Some(web_runtime::TARGET);
    web_runtime::check_args(&args, target.as_deref())?;

    // 3. Decide local vs remote compilation
    let needs_cross = matches!(
        target.as_deref(),
        Some("ios-simulator")
            | Some("ios")
            | Some("visionos-simulator")
            | Some("visionos")
            | Some("android")
            | Some("wearos")
            | Some("watchos-simulator")
            | Some("watchos")
            | Some("tvos-simulator")
            | Some("tvos")
    );
    let can_local = !needs_cross || can_compile_locally(target.as_deref());

    let use_remote = if args.remote {
        true
    } else if args.local {
        if !can_local {
            let name = target.as_deref().unwrap_or("native");
            let triple = rust_target_triple(target.as_deref()).unwrap_or("unknown");
            if verbose > 0 {
                eprintln!(
                    "To build the libraries from Perry's source: \
                     cargo build --release -p perry-runtime -p perry-stdlib --target {triple}"
                );
            }
            // Perry publishes no libraries for some platforms.
            let install = if is_packaged(PackageKind::Target, triple) {
                format!("run `perry target add {name}`, or ")
            } else {
                String::new()
            };
            bail!(
                "the libraries to build for {name} are not installed; \
                 {install}use --remote to build on Perry Hub"
            );
        }
        false
    } else {
        // Auto-detect: use remote when local isn't possible
        needs_cross && !can_local
    };

    if use_remote {
        let target_str = target.as_deref().unwrap_or("native");
        return remote_build_and_launch(
            &input,
            target_str,
            device_udid.as_deref(),
            &args.program_args,
            args.enable_geisterhand || args.geisterhand_port.is_some(),
            args.geisterhand_port,
            format,
        );
    }

    // Read app metadata from perry.toml / package.json
    let project_dir = input
        .parent()
        .unwrap_or(Path::new("."))
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("."));
    let project_root = find_project_root(&project_dir);
    let (app_name, bundle_id) = read_app_metadata(&project_root, &input);

    // A page is a directory that only exists to be served, so it lives in a
    // scratch directory that goes away with the command.
    let page_dir = if web_runtime {
        Some(
            tempfile::Builder::new()
                .prefix("perry-run-web-runtime-")
                .tempdir()?,
        )
    } else {
        None
    };
    // From here until the compile returns, an interrupt removes the directory.
    let compiling = page_dir
        .as_ref()
        .map(|dir| web_runtime::guard_compile(dir.path()));

    // Local compile path
    let compile_args = CompileArgs {
        define: Vec::new(),
        source_root: None,
        source_root_target: None,
        macro_import_stack: Vec::new(),
        quiet,
        input: input.clone(),
        output: Some(match &page_dir {
            Some(dir) => dir.path().to_path_buf(),
            None => PathBuf::from(&app_name),
        }),
        keep_intermediates: false,
        print_hir: false,
        emit_intents: None,
        emit_types: None,
        intents_format: Default::default(),
        no_link: false,
        no_codegen: false,
        enable_wasm_runtime: args.enable_wasm_runtime,
        target: target.clone(),
        platform: super::compile::JavaScriptPlatform::Node,
        libc: args.libc.clone(),
        march: None,
        app_bundle_id: Some(bundle_id),
        output_type: "executable".to_string(),
        unloadable_image: false,
        native_class_id_start: None,
        native_browser_code_type: None,
        host_surface: Vec::new(),
        native_class_id_limit: None,
        native_class_id_receipt: None,
        native_dynamic_layouts: false,
        native_layout_worker_rows: 0,
        native_layout_worker_families: 0,
        native_layout_bands: None,
        native_worker_image: false,
        bundle_extensions: None,
        embed: Vec::new(),
        sea: false,
        bunfs_root: None,
        asset_module: Vec::new(),
        module_alias: Vec::new(),
        type_check: args.type_check,
        minify: target.as_deref() == Some(web_target::WEB_LEGACY),
        brotli: false,
        wasi_preview: None,
        features: None,
        enable_geisterhand: args.enable_geisterhand || args.geisterhand_port.is_some(),
        geisterhand_port: args.geisterhand_port,
        minimal_stdlib: false,
        no_auto_optimize: false,
        debug_symbols: false,
        native_debug: false,
        native_sanitize: None,
        debug: false,
        report_size: false,
        record_function_order: false,
        function_order: None,
        function_source: None,
        no_cache: false,
        // `perry run` has no `--cache-dir` flag; the resolver still honors
        // `PERRY_CACHE_DIR` / perry.toml `[perry] cacheDir` / package.json
        // `perry.cacheDir`.
        cache_dir: None,
        fast_math: false,
        facts: None,
        facts_budget: None,
        facts_memory: None,
        facts_stop_at: None,
        facts_list_unknown: false,
        allow_computed_proto_writes: false,
        allow_computed_builtin_writes: false,
        fp_contract: None,
        verify_native_regions: false,
        disable_buffer_fast_path: false,
        explain_lowering: false,
        typed_feedback_profile: None,
        typed_feedback_sites: None,
        opt_report: None,
        statepoint_report: None,
        emit_attest: false,
        emit_sandbox: false,
        lockdown: false,
        strict_dynamic_import: false,
        strict_unimplemented: false,
        min_windows_version: "10".to_string(),
        windows_subsystem: "auto".to_string(),
        // Phase 2 v7: harmonyos signing flags. `perry run` is for local
        // iteration where unsigned HAPs are fine, so fall through to env
        // var / saved config without exposing CLI overrides here.
        p12_keystore: None,
        p12_password: None,
        harmonyos_cert: None,
        harmonyos_profile: None,
        harmonyos_key_alias: None,
        skip_swift_build: false,
        trace: None,
        focus: None,
    };

    let result = super::compile::run(compile_args, format, use_color, verbose)?;
    drop(compiling);

    // Local iOS device builds need code signing before install
    if matches!(target.as_deref(), Some("ios") | Some("visionos")) {
        if let Some(udid) = device_udid.as_deref() {
            let config = super::publish::load_config();
            resign_for_development(&result.output_path, &config, udid, format)?;
        }
    }

    if web_runtime {
        return web_runtime::serve(&result.output_path, args.no_open, format);
    }

    launch(&result, device_udid.as_deref(), &args.program_args, format)
}
