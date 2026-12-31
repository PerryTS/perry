use super::*;
use crate::value::JSValue;
use serde::Deserialize;
#[cfg(not(target_os = "wasi"))]
use sha2::{Digest, Sha256};
use std::cell::RefCell;
#[cfg(unix)]
use std::ffi::CStr;
#[cfg(any(unix, windows))]
use std::ffi::CString;
use std::ffi::{c_char, c_void};
#[cfg(not(target_os = "wasi"))]
use std::io::Read;
use std::path::{Path, PathBuf};

const MANIFEST_SCHEMA: u32 = 1;
/// Native: the payloads ship next to the executable and load with the
/// platform loader. WASI: the compiler links each addon into the program and
/// embeds this manifest (`js_node_api_static_addons`).
#[cfg(not(target_os = "wasi"))]
const SHIPPING_MODEL: &str = "sidecar-v1";
#[cfg(target_os = "wasi")]
const SHIPPING_MODEL: &str = "static-v1";

type VersionFn = unsafe extern "C" fn() -> i32;
type RegisterFn = unsafe extern "C" fn(NapiEnv, NapiValue) -> NapiValue;

/// The program's addon manifest and, for sidecar payloads, their root.
struct ProgramManifest {
    #[cfg_attr(target_os = "wasi", allow(dead_code))]
    // wasi has no sidecar root to resolve against
    root: PathBuf,
    data: SidecarManifest,
}

/// An addon's entry points, from the platform loader (native) or linked into
/// the program (WASI). `handle` is the loader's library handle, 0 when linked.
struct AddonEntries {
    handle: usize,
    register: RegisterFn,
    version: Option<VersionFn>,
}

#[derive(Deserialize)]
struct SidecarManifest {
    schema_version: u32,
    policy_version: u32,
    napi_version: u32,
    shipping_model: String,
    target: String,
    addons: Vec<ManifestAddon>,
    /// Requests that an addon package or a dependency of it answers with a
    /// compiled module, and the module's path from `node_modules` on.
    #[serde(default)]
    module_requests: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct ManifestAddon {
    logical_id: String,
    #[serde(default)]
    require_aliases: Vec<String>,
    package: String,
    version: String,
    entry: String,
    files: Vec<ManifestFile>,
}

#[derive(Deserialize)]
struct ManifestFile {
    path: String,
    sha256: String,
    size: u64,
}

pub(crate) struct LoadedAddon {
    logical_id: String,
    canonical_path: PathBuf,
    handle: usize,
    pub(crate) exports_bits: u64,
}

#[repr(C)]
pub struct NapiModule {
    nm_version: i32,
    nm_flags: u32,
    nm_filename: *const c_char,
    nm_register_func: Option<unsafe extern "C" fn(NapiEnv, NapiValue) -> NapiValue>,
    nm_modname: *const c_char,
    nm_priv: *mut c_void,
    reserved: [*mut c_void; 4],
}

#[derive(Default)]
struct LegacyCapture {
    active_path: Option<PathBuf>,
    descriptor: Option<usize>,
    registrations: u32,
    outside_load: bool,
}

mod legacy_storage {
    use super::*;
    type Value = RefCell<LegacyCapture>;
    type Storage = crate::tls_hot::HotCell<Value, { std::mem::needs_drop::<Value>() as usize }>;
    crate::__perry_thread_local_storage!(Storage, expr(RefCell::new(LegacyCapture::default())));
    pub(super) fn resolve(idx: u32) -> Result<*mut u8, crate::tls_hot::AccessError> {
        STORAGE.try_with(|cell| {
            cell.arm_guard(idx);
            cell.value_addr()
        })
    }
    /// This key's resolver: the hook slot the installer fills.
    pub(super) enum Resolve {}
    impl crate::tls_hot::HotResolve for Resolve {
        fn resolve(idx: u32) -> Result<*mut u8, crate::tls_hot::AccessError> {
            crate::native_finalizer_hook::resolve_legacy_storage(idx)
        }
    }
    crate::__perry_linked_slot! {
        pub(super) static KEY: crate::tls_hot::HotKey<Value, Resolve> =
            crate::tls_hot::HotKey::new(crate::tls_hot::SlotId::named(concat!(
                module_path!(),
                "::LEGACY_CAPTURE@",
                line!(),
                ":",
                column!()
            )));
    }
}
use legacy_storage::KEY as LEGACY_CAPTURE;

#[cfg(not(target_os = "wasi"))]
fn sidecar_root() -> Result<PathBuf, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("cannot locate the Perry executable: {error}"))?;
    let file_name = executable
        .file_name()
        .ok_or_else(|| "the Perry executable has no filename".to_string())?
        .to_string_lossy();
    if executable
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "MacOS")
        && let Some(contents) = executable
            .parent()
            .and_then(Path::parent)
            .filter(|path| path.file_name().is_some_and(|name| name == "Contents"))
    {
        return Ok(contents
            .join("Frameworks")
            .join(format!("{file_name}.perry-native")));
    }
    Ok(executable.with_file_name(format!("{file_name}.perry-native")))
}

#[cfg(not(target_os = "wasi"))]
fn program_manifest() -> Result<ProgramManifest, String> {
    let root = sidecar_root()?;
    let path = root.join("manifest.json");
    let bytes = std::fs::read(&path).map_err(|error| {
        format!(
            "Node-API sidecar manifest {} is unavailable: {error}",
            path.display()
        )
    })?;
    let data = parse_manifest(&bytes, &path)?;
    Ok(ProgramManifest { root, data })
}

/// The manifest and entry points the compiler linked into this program,
/// recorded at startup by the generated constructor.
#[cfg(target_os = "wasi")]
mod linked {
    use super::{RegisterFn, VersionFn};

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct Entry {
        pub(super) register: Option<RegisterFn>,
        pub(super) version: Option<VersionFn>,
    }

    pub(super) struct Linked {
        pub(super) manifest: &'static [u8],
        pub(super) entries: &'static [Entry],
    }

    pub(super) static LINKED: std::sync::OnceLock<Linked> = std::sync::OnceLock::new();
}

/// Called once, before `main`, by the registration object the compiler
/// generates for a WASI program that links Node-API addons: `manifest` is the
/// compile-time manifest (JSON) and `entries` holds each addon's
/// `{register, version}` pair in manifest order. Both live in static data.
#[cfg(target_os = "wasi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_api_static_addons(
    manifest: *const u8,
    manifest_len: usize,
    entries: *const c_void,
    count: usize,
) {
    let linked = linked::Linked {
        manifest: std::slice::from_raw_parts(manifest, manifest_len),
        entries: std::slice::from_raw_parts(entries as *const linked::Entry, count),
    };
    let _ = linked::LINKED.set(linked);
}

#[cfg(target_os = "wasi")]
fn program_manifest() -> Result<ProgramManifest, String> {
    let linked = linked::LINKED
        .get()
        .ok_or_else(|| "this program links no Node-API addons".to_string())?;
    let data = parse_manifest(linked.manifest, Path::new("<linked manifest>"))?;
    if data.addons.len() != linked.entries.len() {
        return Err("the linked Node-API manifest does not match its entry points".to_string());
    }
    Ok(ProgramManifest {
        root: PathBuf::new(),
        data,
    })
}

fn parse_manifest(bytes: &[u8], path: &Path) -> Result<SidecarManifest, String> {
    let manifest: SidecarManifest = serde_json::from_slice(bytes).map_err(|error| {
        format!(
            "Node-API sidecar manifest {} is invalid: {error}",
            path.display()
        )
    })?;
    if manifest.schema_version != MANIFEST_SCHEMA
        || manifest.policy_version != MANIFEST_SCHEMA
        || manifest.shipping_model != SHIPPING_MODEL
        || manifest.napi_version != NAPI_VERSION
    {
        return Err(format!(
            "Node-API sidecar policy is incompatible (schema {}, model {}, N-API {}; Perry requires schema {}, model {}, N-API {})",
            manifest.schema_version,
            manifest.shipping_model,
            manifest.napi_version,
            MANIFEST_SCHEMA,
            SHIPPING_MODEL,
            NAPI_VERSION
        ));
    }
    if manifest.target != env!("PERRY_RUNTIME_TARGET") {
        return Err(format!(
            "Node-API sidecar target `{}` does not match this executable's `{}` target",
            manifest.target,
            env!("PERRY_RUNTIME_TARGET")
        ));
    }
    Ok(manifest)
}

fn normalize_request(request: &str) -> String {
    let request = request.replace('\\', "/");
    let mut parts = Vec::new();
    for part in request.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|part| *part != "..") => {
                parts.pop();
            }
            ".." if !request.starts_with('/') => parts.push(part),
            ".." => {}
            part => parts.push(part),
        }
    }
    format!(
        "{}{}",
        if request.starts_with('/') { "/" } else { "" },
        parts.join("/")
    )
}

fn manifest_entry_for<'a>(
    manifest: &'a SidecarManifest,
    request: &str,
) -> Result<&'a ManifestAddon, String> {
    let request = normalize_request(request);
    if let Some(addon) = manifest
        .addons
        .iter()
        .find(|addon| addon.logical_id == request || addon.require_aliases.contains(&request))
    {
        return Ok(addon);
    }
    if let Some((_, package_path)) = request.rsplit_once("/node_modules/")
        && let Some(addon) = manifest
            .addons
            .iter()
            .find(|addon| addon.logical_id == package_path)
    {
        return Ok(addon);
    }
    let mut suffix_matches = manifest.addons.iter().filter(|addon| {
        request == addon.entry
            || request.ends_with(&format!("/{}", addon.entry))
            || request.ends_with(&format!("/{}", addon.logical_id))
            || addon
                .logical_id
                .strip_prefix("$project/")
                .is_some_and(|relative| {
                    request == relative || request.ends_with(&format!("/{relative}"))
                })
    });
    let first = suffix_matches.next();
    if let Some(first) = first
        && suffix_matches.next().is_none()
    {
        return Ok(first);
    }
    Err(format!(
        "Node-API addon `{request}` is not authorized by this executable's compile-time manifest"
    ))
}

/// Resolve only manifest-listed addons, including requests whose original
/// source tree no longer exists. Loading still authenticates every payload.
pub fn resolve_addon_request(request: &str) -> Result<PathBuf, String> {
    let manifest = program_manifest()?;
    let addon = manifest_entry_for(&manifest.data, request)?;
    payload_path(&manifest, addon)
}

/// What the manifest answers without loading an addon.
struct Listing {
    module_requests: std::collections::BTreeMap<String, String>,
    logical_ids: Vec<String>,
}

/// Loaders probe for packages and directories that are not there, one after
/// another, so the manifest is read once for them.
fn listing() -> &'static Listing {
    static LISTING: std::sync::OnceLock<Listing> = std::sync::OnceLock::new();
    LISTING.get_or_init(|| {
        let (module_requests, addons) = program_manifest()
            .map(|manifest| (manifest.data.module_requests, manifest.data.addons))
            .unwrap_or_default();
        Listing {
            module_requests,
            logical_ids: addons.into_iter().map(|addon| addon.logical_id).collect(),
        }
    })
}

/// The compiled module that stands for `request` in an addon's package.
pub fn module_of_request(request: &str) -> Option<String> {
    listing().module_requests.get(request).cloned()
}

/// The addons under `path`, a directory of a package that is not on disk. A
/// loader such as `node-gyp-build` lists `prebuilds/` to choose its binary; the
/// name it then requires is resolved and authenticated like any other.
pub(crate) fn read_absent_dir(
    path: &str,
    recursive: bool,
) -> Option<Vec<crate::embedded::EmbeddedDirEntry>> {
    let request = normalize_request(path);
    let (_, directory) = request.rsplit_once("/node_modules/")?;
    if crate::agent_state::fs::path_exists(path) {
        return None;
    }
    let addons = listing().logical_ids.iter().map(String::as_str);
    crate::embedded::entries_under(addons, directory, path, recursive)
}

/// The module filename of an addon: its verified sidecar file, or (linked
/// into a WASI program, where no file exists) its logical id as a path.
#[cfg(not(target_os = "wasi"))]
fn payload_path(manifest: &ProgramManifest, addon: &ManifestAddon) -> Result<PathBuf, String> {
    safe_payload_path(&manifest.root, &addon.entry)
}

#[cfg(target_os = "wasi")]
fn payload_path(_manifest: &ProgramManifest, addon: &ManifestAddon) -> Result<PathBuf, String> {
    Ok(PathBuf::from(format!("/{}", addon.logical_id)))
}

#[cfg(not(target_os = "wasi"))]
fn safe_payload_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let candidate = root.join(relative);
    let root = root.canonicalize().map_err(|error| {
        format!(
            "cannot canonicalize sidecar root {}: {error}",
            root.display()
        )
    })?;
    let canonical = candidate.canonicalize().map_err(|error| {
        format!(
            "missing Node-API sidecar payload {}: {error}",
            candidate.display()
        )
    })?;
    if !canonical.starts_with(&root) {
        return Err(format!(
            "Node-API sidecar path escapes its package root: {}",
            canonical.display()
        ));
    }
    Ok(canonical)
}

#[cfg(not(target_os = "wasi"))]
fn verify_addon_payload(root: &Path, addon: &ManifestAddon) -> Result<PathBuf, String> {
    if addon.files.is_empty() {
        return Err(format!(
            "Node-API addon `{}` has an empty payload",
            addon.logical_id
        ));
    }
    let entry = safe_payload_path(root, &addon.entry)?;
    let mut entry_verified = false;
    for file in &addon.files {
        let path = safe_payload_path(root, &file.path)?;
        let mut input = std::fs::File::open(&path).map_err(|error| {
            format!(
                "cannot read Node-API sidecar payload {}: {error}",
                path.display()
            )
        })?;
        let size = input.metadata().map_err(|error| error.to_string())?.len();
        if size != file.size {
            return Err(format!(
                "Node-API sidecar payload {} has size {}, expected {}",
                path.display(),
                size,
                file.size
            ));
        }
        let mut hash = Sha256::new();
        let mut bytes_read = 0u64;
        let mut buffer = vec![0u8; size.clamp(1, 256 * 1024) as usize];
        loop {
            let count = match input.read(&mut buffer) {
                Ok(count) => count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(format!(
                        "cannot read Node-API sidecar payload {}: {error}",
                        path.display()
                    ));
                }
            };
            if count == 0 {
                break;
            }
            bytes_read += count as u64;
            hash.update(&buffer[..count]);
        }
        if bytes_read != file.size {
            return Err(format!(
                "Node-API sidecar payload {} changed size during verification",
                path.display()
            ));
        }
        let actual = perry_codec::hex::encode(hash.finalize());
        if actual != file.sha256 {
            return Err(format!(
                "Node-API sidecar payload {} failed its SHA-256 check",
                path.display()
            ));
        }
        if path == entry {
            entry_verified = true;
        }
    }
    if !entry_verified {
        return Err(format!(
            "Node-API addon `{}` entry {} is not listed among its verified payload files",
            addon.logical_id,
            entry.display()
        ));
    }
    Ok(entry)
}

#[cfg(unix)]
unsafe fn open_library(path: &Path, binding: SymbolBinding) -> Result<usize, String> {
    use std::os::unix::ffi::OsStrExt;
    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| "Node-API addon path contains a NUL byte".to_string())?;
    let binding = match binding {
        SymbolBinding::Lazy => libc::RTLD_LAZY,
        SymbolBinding::Now => libc::RTLD_NOW,
    };
    libc::dlerror();
    let handle = libc::dlopen(path.as_ptr(), binding | libc::RTLD_LOCAL);
    if handle.is_null() {
        let error = libc::dlerror();
        let detail = if error.is_null() {
            "unknown dynamic loader error".to_string()
        } else {
            CStr::from_ptr(error).to_string_lossy().into_owned()
        };
        Err(detail)
    } else {
        Ok(handle as usize)
    }
}

#[cfg(unix)]
unsafe fn find_symbol(handle: usize, name: &[u8]) -> Option<usize> {
    let name = CString::new(name).ok()?;
    let symbol = libc::dlsym(handle as *mut c_void, name.as_ptr());
    (!symbol.is_null()).then_some(symbol as usize)
}

#[cfg(unix)]
unsafe fn close_library(handle: usize) {
    libc::dlclose(handle as *mut c_void);
}

#[cfg(windows)]
unsafe fn open_library(path: &Path, _binding: SymbolBinding) -> Result<usize, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let handle = LoadLibraryExW(
        wide.as_ptr(),
        std::ptr::null_mut(),
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    );
    if handle.is_null() {
        Err(format!(
            "Windows loader error {}",
            windows_sys::Win32::Foundation::GetLastError()
        ))
    } else {
        Ok(handle as usize)
    }
}

#[cfg(windows)]
unsafe fn find_symbol(handle: usize, name: &[u8]) -> Option<usize> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    let name = CString::new(name).ok()?;
    GetProcAddress(handle as *mut c_void, name.as_ptr() as *const u8).map(|symbol| symbol as usize)
}

#[cfg(windows)]
unsafe fn close_library(handle: usize) {
    windows_sys::Win32::Foundation::FreeLibrary(handle as *mut c_void);
}

#[cfg(not(any(unix, windows, target_os = "wasi")))]
unsafe fn open_library(_path: &Path, _binding: SymbolBinding) -> Result<usize, String> {
    Err("Node-API addons are supported only on desktop/server targets".to_string())
}
#[cfg(not(any(unix, windows, target_os = "wasi")))]
unsafe fn find_symbol(_handle: usize, _name: &[u8]) -> Option<usize> {
    None
}
#[cfg(not(any(unix, windows)))]
unsafe fn close_library(_handle: usize) {}

/// A library that registered itself, with the descriptor it gave.
#[cfg(not(target_os = "wasi"))]
struct SelfRegistered {
    library: usize,
    descriptor: usize,
}

/// The constructor of such a library runs once per process, so an environment
/// that opens it later finds the descriptor here. Locked across the open: a
/// second thread must not see the library before its descriptor.
#[cfg(not(target_os = "wasi"))]
static SELF_REGISTERED: std::sync::Mutex<Vec<SelfRegistered>> = std::sync::Mutex::new(Vec::new());

#[cfg(not(target_os = "wasi"))]
fn self_registered() -> std::sync::MutexGuard<'static, Vec<SelfRegistered>> {
    SELF_REGISTERED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Give a library back, unless it registered itself: the platform need not run
/// its constructor again at the next open, and its descriptor lies inside it.
unsafe fn release_library(handle: usize) {
    #[cfg(not(target_os = "wasi"))]
    if self_registered().iter().any(|own| own.library == handle) {
        return;
    }
    close_library(handle);
}

#[cfg(not(target_os = "wasi"))]
fn begin_legacy_capture(path: &Path) -> Result<(), String> {
    LEGACY_CAPTURE.with(|capture| {
        let mut capture = capture.borrow_mut();
        if capture.active_path.is_some() {
            return Err("nested Node-API module loading is not supported".to_string());
        }
        capture.active_path = Some(path.to_path_buf());
        capture.descriptor = None;
        capture.registrations = 0;
        capture.outside_load = false;
        Ok(())
    })
}

#[cfg(not(target_os = "wasi"))]
fn end_legacy_capture() -> Result<Option<usize>, String> {
    LEGACY_CAPTURE.with(|capture| {
        let mut capture = capture.borrow_mut();
        capture.active_path = None;
        if capture.outside_load {
            return Err("napi_module_register was called outside an active addon load".to_string());
        }
        if capture.registrations > 1 {
            return Err(
                "a Node-API addon registered more than one legacy module descriptor".to_string(),
            );
        }
        Ok(capture.descriptor.take())
    })
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_module_register(module: *mut NapiModule) {
    LEGACY_CAPTURE.with(|capture| {
        let mut capture = capture.borrow_mut();
        if capture.active_path.is_none() || module.is_null() {
            capture.outside_load = true;
            return;
        }
        capture.registrations = capture.registrations.saturating_add(1);
        if capture.descriptor.is_none() {
            capture.descriptor = Some(module as usize);
        }
    });
}

/// Open a verified sidecar payload and find its entry points: the
/// `napi_register_module_v1` export, or the descriptor a legacy addon hands to
/// `napi_module_register` while it loads.
#[cfg(not(target_os = "wasi"))]
unsafe fn open_addon(
    _manifest: &ProgramManifest,
    _addon: &ManifestAddon,
    path: &Path,
    binding: SymbolBinding,
) -> Result<AddonEntries, String> {
    begin_legacy_capture(path)?;
    // Platform dynamic loaders accept a pathname, not the bytes or a
    // portable file handle retained by verification. A local writer can
    // therefore race this open after hashing; the accepted trust boundary
    // and deployment mitigation are documented in node-api-host.md.
    let mut known = self_registered();
    let handle = match open_library(path, binding) {
        Ok(handle) => handle,
        Err(error) => {
            let _ = end_legacy_capture();
            return Err(format!(
                "failed to load Node-API addon {}: {error}",
                path.display()
            ));
        }
    };
    let registered = end_legacy_capture();
    if let Ok(Some(descriptor)) = registered {
        known.push(SelfRegistered {
            library: handle,
            descriptor,
        });
    }
    let known_descriptor = known
        .iter()
        .find(|own| own.library == handle)
        .map(|own| own.descriptor);
    if known_descriptor.is_some() && matches!(registered, Ok(None)) {
        // The reference of the first open keeps the library for good.
        close_library(handle);
    }
    drop(known);
    let entries = (|| {
        let legacy = registered?.or(known_descriptor);
        let version = find_symbol(handle, b"node_api_module_get_api_version_v1")
            .map(|version| std::mem::transmute::<usize, VersionFn>(version));
        let register: RegisterFn =
            if let Some(register) = find_symbol(handle, b"napi_register_module_v1") {
                std::mem::transmute::<
                    usize,
                    unsafe extern "C" fn(*mut libc::c_void, *mut libc::c_void) -> *mut libc::c_void,
                >(register)
            } else if let Some(legacy) = legacy {
                let descriptor = &*(legacy as *const NapiModule);
                if descriptor.nm_version != 1 {
                    return Err(format!(
                        "unsupported legacy Node module ABI version {}",
                        descriptor.nm_version
                    ));
                }
                descriptor
                    .nm_register_func
                    .ok_or_else(|| "legacy Node-API descriptor has no initializer".to_string())?
            } else {
                return Err(
                "addon exports neither napi_register_module_v1 nor a legacy napi_module descriptor"
                    .to_string(),
            );
            };
        Ok(AddonEntries {
            handle,
            register,
            version,
        })
    })();
    if entries.is_err() {
        release_library(handle);
    }
    entries.map_err(|error| {
        format!(
            "failed to initialize Node-API addon {}: {error}",
            path.display()
        )
    })
}

/// The entry points the compiler linked in for `addon`: the generated
/// registration object lists them in manifest order.
#[cfg(target_os = "wasi")]
unsafe fn open_addon(
    manifest: &ProgramManifest,
    addon: &ManifestAddon,
    _path: &Path,
    _binding: SymbolBinding,
) -> Result<AddonEntries, String> {
    let index = manifest
        .data
        .addons
        .iter()
        .position(|candidate| std::ptr::eq(candidate, addon))
        .ok_or_else(|| "Node-API addon is not in the linked manifest".to_string())?;
    let entry = linked::LINKED
        .get()
        .and_then(|linked| linked.entries.get(index).copied())
        .ok_or_else(|| "this program links no Node-API addons".to_string())?;
    let register = entry.register.ok_or_else(|| {
        format!(
            "Node-API addon `{}` was linked without napi_register_wasm_v1",
            addon.logical_id
        )
    })?;
    Ok(AddonEntries {
        handle: 0,
        register,
        version: entry.version,
    })
}

/// Run an addon's initializer, the same for loaded and linked addons.
unsafe fn initialize_addon(
    env: NapiEnv,
    path: &Path,
    entries: &AddonEntries,
) -> Result<u64, String> {
    let declared = entries.version.map(|version| version());
    let api_version = effective_module_version(declared)?;
    let mut exports = std::ptr::null_mut();
    let status = napi_create_object(env, &mut exports);
    if status != NapiStatus::Ok {
        return Err("could not create the addon exports object".to_string());
    }
    let register = entries.register;
    let module = register_module(env, path, api_version);
    let returned = with_active_module(env, module, || register(env, exports));
    if pending_exception(env).is_some() {
        return Err("addon initializer left a pending JavaScript exception".to_string());
    }
    let selected = if returned.is_null() {
        exports
    } else {
        returned
    };
    value_bits(env, selected)
        .map_err(|_| "addon initializer returned an invalid napi_value".to_string())
}

/// When the dynamic loader resolves an addon's undefined symbols. Node's
/// `process.dlopen` (and so `require` of a `.node` file) defaults to
/// `RTLD_LAZY`: a prebuilt addon may reference symbols the host does not
/// export (for example a different ICU major) on paths it never calls, and
/// it loads as long as those paths stay unused. An explicit
/// `os.constants.dlopen.RTLD_NOW` resolves everything at load, as under Node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SymbolBinding {
    Lazy,
    #[cfg(unix)]
    Now,
}

impl SymbolBinding {
    /// The binding `os.constants.dlopen` flags ask for; without `RTLD_NOW`
    /// the loader binds lazily, as Node does.
    fn from_dlopen_flags(flags: i64) -> Self {
        #[cfg(unix)]
        if flags & libc::RTLD_NOW as i64 != 0 {
            return Self::Now;
        }
        let _ = flags;
        Self::Lazy
    }
}

#[cfg(not(target_os = "wasi"))]
fn verified_payload(manifest: &ProgramManifest, addon: &ManifestAddon) -> Result<PathBuf, String> {
    verify_addon_payload(&manifest.root, addon)
}

/// A linked addon has no file to verify: it is part of the program.
#[cfg(target_os = "wasi")]
fn verified_payload(manifest: &ProgramManifest, addon: &ManifestAddon) -> Result<PathBuf, String> {
    payload_path(manifest, addon)
}

pub fn load_addon(request: &str) -> Result<f64, String> {
    load_addon_with_binding(request, SymbolBinding::Lazy)
}

fn load_addon_with_binding(request: &str, binding: SymbolBinding) -> Result<f64, String> {
    let env = current_env();
    let manifest = program_manifest()?;
    let addon = manifest_entry_for(&manifest.data, request)?;
    let _identity = (&addon.package, &addon.version);
    if let Some(bits) = with_env(env, |env| {
        env.loaded_addons
            .iter()
            .find(|loaded| loaded.logical_id == addon.logical_id)
            .map(|loaded| loaded.exports_bits)
    })
    .flatten()
    {
        return Ok(f64::from_bits(bits));
    }
    let path = verified_payload(&manifest, addon)?;
    let entered = with_env_mut(env, |env| {
        if env.currently_loading_filename.is_some() {
            return false;
        }
        env.currently_loading_filename = Some(addon.logical_id.clone());
        true
    }) == Some(true);
    if !entered {
        return Err("nested Node-API addon initialization is not supported".to_string());
    }
    // An addon that is linked in (WASI) can write the environment too.
    crate::process::note_foreign_code();
    let load_result = (|| {
        let entries = unsafe { open_addon(&manifest, addon, &path, binding) }?;
        match unsafe { initialize_addon(env, &path, &entries) } {
            Ok(bits) => Ok((entries.handle, bits)),
            Err(error) => {
                unsafe { release_library(entries.handle) };
                Err(format!(
                    "failed to initialize Node-API addon {}: {error}",
                    path.display()
                ))
            }
        }
    })();
    with_env_mut(env, |env| env.currently_loading_filename = None);
    let (handle, exports_bits) = load_result?;
    let loaded = LoadedAddon {
        logical_id: addon.logical_id.clone(),
        canonical_path: path,
        handle,
        exports_bits,
    };
    with_env_mut(env, |env| env.loaded_addons.push(loaded))
        .ok_or_else(|| "Node-API environment is unavailable".to_string())?;
    Ok(f64::from_bits(exports_bits))
}

pub(crate) fn close_loaded_addons(env: NapiEnv) {
    let addons =
        with_env_mut(env, |env| std::mem::take(&mut env.loaded_addons)).unwrap_or_default();
    for addon in addons.into_iter().rev() {
        let _ = addon.canonical_path;
        unsafe { release_library(addon.handle) };
    }
}

pub fn load_addon_or_throw(request: &str) -> f64 {
    load_addon_with_binding_or_throw(request, SymbolBinding::Lazy)
}

fn load_addon_with_binding_or_throw(request: &str, binding: SymbolBinding) -> f64 {
    match load_addon_with_binding(request, binding) {
        Ok(exports) => exports,
        Err(error) => crate::fs::validate::throw_error_with_code(&error, "ERR_DLOPEN_FAILED"),
    }
}

pub(crate) unsafe fn js_string_value(value: f64) -> Option<String> {
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_any_string() {
        return None;
    }
    let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    crate::string::js_string_key_bytes(value, &mut short)
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
}

/// `process.dlopen(module, filename, flags)`: load an approved addon into
/// `module.exports` (`js_process_dlopen` reaches it through `hooks`).
pub(crate) fn process_dlopen(module: f64, filename: f64, flags: f64) -> f64 {
    use crate::string::js_string_from_bytes;
    use crate::value::JSValue;
    unsafe {
        let Some(filename) = js_string_value(filename) else {
            crate::fs::validate::throw_type_error_with_code(
                "process.dlopen(module, filename) expects filename to be a string",
                "ERR_INVALID_ARG_TYPE",
            );
        };
        let flags_value = JSValue::from_bits(flags.to_bits());
        let mut binding = SymbolBinding::Lazy;
        if !flags_value.is_undefined() && !flags_value.is_null() {
            if !flags_value.is_number() || !matches!(flags_value.as_number() as i64, 0..=2) {
                crate::fs::validate::throw_error_with_code(
                    "process.dlopen only supports RTLD_LAZY or RTLD_NOW with local symbol scope",
                    "ERR_DLOPEN_FAILED",
                );
            }
            binding = SymbolBinding::from_dlopen_flags(flags_value.as_number() as i64);
        }
        let module_value = JSValue::from_bits(module.to_bits());
        if !crate::object::object_ops::value_is_object_like(module) {
            crate::fs::validate::throw_type_error_with_code(
                "process.dlopen(module, filename) expects module to be an object",
                "ERR_INVALID_ARG_TYPE",
            );
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let module = scope
            .root_raw_mut_ptr(module_value.as_pointer::<crate::object::ObjectHeader>()
                as *mut crate::object::ObjectHeader);
        let exports = scope.root_nanbox_f64(load_addon_with_binding_or_throw(&filename, binding));
        let key = scope.root_string_ptr(js_string_from_bytes(b"exports".as_ptr(), 7));
        module.with_mut_ptr(|module| {
            key.with_const_ptr(|key| {
                crate::object::js_object_set_field_by_name(module, key, exports.get_nanbox_f64())
            })
        });
        exports.get_nanbox_f64()
    }
}

pub(super) fn install_legacy_storage() {
    crate::native_finalizer_hook::set_legacy_storage(legacy_storage::resolve);
}

#[cfg(test)]
mod request_tests {
    use super::*;

    fn manifest(ids: &[&str]) -> SidecarManifest {
        SidecarManifest {
            module_requests: Default::default(),
            schema_version: 1,
            policy_version: 1,
            napi_version: 10,
            shipping_model: SHIPPING_MODEL.into(),
            target: String::new(),
            addons: ids
                .iter()
                .enumerate()
                .map(|(i, id)| ManifestAddon {
                    logical_id: (*id).into(),
                    require_aliases: vec![],
                    package: String::new(),
                    version: String::new(),
                    entry: format!("{i}/addon.node"),
                    files: vec![],
                })
                .collect(),
        }
    }

    #[test]
    fn computed_requests_match_only_declared_path_components() {
        let manifest = manifest(&[
            "demo/build/Release/addon.node",
            "$project/native/addon.node",
        ]);
        for request in [
            "demo/build/Release/addon.node",
            "/gone/node_modules/demo/build/../build/Release/addon.node",
            r"C:\gone\node_modules\demo\build\Release\addon.node",
        ] {
            assert_eq!(
                manifest_entry_for(&manifest, request).unwrap().logical_id,
                "demo/build/Release/addon.node"
            );
        }
        for request in [
            "./native/addon.node",
            "/gone/native/addon.node",
            "$project/native/addon.node",
        ] {
            assert_eq!(
                manifest_entry_for(&manifest, request).unwrap().logical_id,
                "$project/native/addon.node"
            );
        }
        for request in [
            "/gone/notnative/addon.node",
            "/gone/node_modules/notdemo/build/Release/addon.node",
            "unlisted.node",
            "/gone/native/../unlisted.node",
        ] {
            assert!(manifest_entry_for(&manifest, request).is_err(), "{request}");
        }
    }

    #[cfg(not(target_os = "wasi"))]
    #[test]
    fn streaming_verification_checks_complete_payload_and_size() {
        let root = std::env::temp_dir().join(format!(
            "perry-napi-payload-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("addon.node");
        let bytes = (0..(3 * 256 * 1024 + 17))
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        std::fs::write(&path, &bytes).unwrap();
        let mut addon = ManifestAddon {
            logical_id: "demo/addon.node".into(),
            require_aliases: vec![],
            package: "demo".into(),
            version: "1".into(),
            entry: "addon.node".into(),
            files: vec![ManifestFile {
                path: "addon.node".into(),
                sha256: perry_codec::hex::encode(Sha256::digest(&bytes)),
                size: bytes.len() as u64,
            }],
        };
        assert_eq!(
            verify_addon_payload(&root, &addon).unwrap(),
            path.canonicalize().unwrap()
        );
        let mut tampered = bytes.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        std::fs::write(&path, tampered).unwrap();
        assert!(
            verify_addon_payload(&root, &addon)
                .unwrap_err()
                .contains("SHA-256")
        );
        addon.files[0].size += 1;
        assert!(
            verify_addon_payload(&root, &addon)
                .unwrap_err()
                .contains("has size")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ambiguous_project_suffixes_are_rejected() {
        let manifest = manifest(&[
            "$project/native/addon.node",
            "$project/sub/native/addon.node",
        ]);
        assert!(manifest_entry_for(&manifest, "/gone/sub/native/addon.node").is_err());
        assert!(manifest_entry_for(&manifest, "$project/sub/native/addon.node").is_ok());
    }
}
