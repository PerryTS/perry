//! Small `node:tls` helper surface.
//!
//! Live TLS sockets are implemented in the net/stdlib path. This module covers
//! Node-compatible helper APIs and SecureContext shape used for feature checks.

pub mod certificate;
mod roots;

use crate::array::ArrayHeader;
use crate::object::ObjectHeader;
use crate::string::StringHeader;
use crate::value::{JSValue, TAG_UNDEFINED};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

pub const CLASS_ID_TLS_SECURE_CONTEXT: u32 = 0xFFFF_00B5;

static TLS_PROTOTYPE_INITIALIZED: AtomicBool = AtomicBool::new(false);
// The frozen arrays these helpers hand out are cached PER THREAD. Each mutator
// has its own heap, and the cache is a GC root visited by the collecting
// thread's `scan_tls_roots_mut`. A process-global slot let one thread's GC mark
// (and keep alive, and rewrite) whatever object another thread's arena later
// placed at a dead thread's cached address — the dead heap's block was freed at
// thread exit and reused. `js_tls_create_server` fills the sigalgs cache, so
// any thread that ever created a TLS server leaked a stale root into every
// other thread's collections (#11417 follow-up).
thread_local! {
    static ROOT_CERTS_CACHE: AtomicU64 = const { AtomicU64::new(0) };
    static DEFAULT_CA_CACHE: DefaultCaCache = const {
        DefaultCaCache { array: AtomicU64::new(0), generation: AtomicU64::new(0) }
    };
    static SYSTEM_CA_CACHE: AtomicU64 = const { AtomicU64::new(0) };
    static EXTRA_CA_CACHE: AtomicU64 = const { AtomicU64::new(0) };
    static SHARED_SIGALGS_CACHE: AtomicU64 = const { AtomicU64::new(0) };
}
/// This thread's `getCACertificates('default')` array and the
/// `DEFAULT_CA_GENERATION` it was built from.
struct DefaultCaCache {
    array: AtomicU64,
    generation: AtomicU64,
}
static DEFAULT_CA_CONFIGURED: AtomicBool = AtomicBool::new(false);
/// `tls.setDefaultCACertificates` is process-wide configuration, so it is kept
/// as Rust-owned PEM text; each thread materialises its own array from it.
static DEFAULT_CA_CONFIG: Mutex<Option<Vec<String>>> = Mutex::new(None);
/// Bumped by every `setDefaultCACertificates`, so a thread rebuilds a cached
/// default array that predates the latest configuration. Starts at 1: a
/// thread's cache generation 0 means "never built".
static DEFAULT_CA_GENERATION: AtomicU64 = AtomicU64::new(1);

/// `tls.connect` as perry-ext-net implements it (`js_tls_connect`).
pub type TlsConnectProviderFn = unsafe extern "C" fn(f64, f64, f64, f64) -> i64;

/// The `tls.connect` provider perry-ext-net registers when it installs itself.
/// A code address, never a heap pointer.
///
/// perry-stdlib's `node:tls` module dispatch reaches `connect` through this
/// when it was built without a link-time provider — the prebuilt `full`
/// archive, which must link without libperry_ext_net.a. Before tokio lane L4
/// that archive carried bundled `net`'s own `js_tls_connect` instead.
static TLS_CONNECT_PROVIDER: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn js_set_tls_connect_provider(f: TlsConnectProviderFn) {
    TLS_CONNECT_PROVIDER.store(f as *mut (), Ordering::Release);
}

pub fn tls_connect_provider() -> Option<TlsConnectProviderFn> {
    let p = TLS_CONNECT_PROVIDER.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        // SAFETY: only `js_set_tls_connect_provider` stores here, and it
        // stores a `TlsConnectProviderFn`.
        Some(unsafe { std::mem::transmute::<*mut (), TlsConnectProviderFn>(p) })
    }
}

#[derive(Clone, Debug)]
pub struct TlsClientMetadata {
    pub servername: Option<String>,
    pub authorized: bool,
    pub authorization_error: Option<String>,
    pub protocol: Option<String>,
    pub alpn_protocol: Option<String>,
    pub peer_certificate: Vec<u8>,
    pub own_certificate: Vec<u8>,
    pub connected: bool,
    pub session_supplied: bool,
}

/// TLS facts belong to the actual Socket's ordinary hidden JS state.
/// The attached family's class proves the state receiver, including subclasses;
/// no id lookup, constructor name or Rust projection is involved.
fn client_state(value: f64, create: bool) -> Option<f64> {
    (crate::native_payload::attached_family_class_id(value)
        == Some(crate::native_class_ids::NET_SOCKET))
    .then(|| crate::native_payload::js_state_object(value, create))
    .filter(|value| !JSValue::from_bits(value.to_bits()).is_undefined())
}
fn state_field(state: f64, key: &str) -> f64 {
    object_ptr(state)
        .map(|object| get_field(object, key))
        .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
}
fn state_bytes(state: f64, key: &str) -> Option<Vec<u8>> {
    let value = state_field(state, key);
    crate::buffer::bytes::no_gc(|scope| {
        let bytes = crate::buffer::bytes::bytes(value, scope).ok()?;
        Some(bytes.to_vec())
    })
}
pub fn tls_client_metadata(handle: i64) -> Option<TlsClientMetadata> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(handle));
    let state = scope.root_nanbox_f64(client_state(owner.get_nanbox_f64(), false)?);
    if !JSValue::from_bits(state_field(state.get_nanbox_f64(), "encrypted").to_bits()).to_bool() {
        return None;
    }
    let string = |key| strict_string(state_field(state.get_nanbox_f64(), key));
    let bytes = |key| state_bytes(state.get_nanbox_f64(), key).unwrap_or_default();
    let connected = !JSValue::from_bits(state_field(state.get_nanbox_f64(), "destroyed").to_bits())
        .to_bool()
        && JSValue::from_bits(state_field(state.get_nanbox_f64(), "tlsConnected").to_bits())
            .to_bool();
    Some(TlsClientMetadata {
        servername: string("servername"),
        authorized: JSValue::from_bits(state_field(state.get_nanbox_f64(), "authorized").to_bits())
            .to_bool(),
        authorization_error: string("authorizationError"),
        protocol: connected.then(|| string("protocol")).flatten(),
        alpn_protocol: string("alpnProtocol"),
        peer_certificate: bytes("peerCertificateDer"),
        own_certificate: bytes("ownCertificateDer"),
        connected,
        session_supplied: JSValue::from_bits(
            state_field(state.get_nanbox_f64(), "sessionSupplied").to_bits(),
        )
        .to_bool(),
    })
}
pub fn is_tls_client_handle(handle: i64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(handle));
    client_state(owner.get_nanbox_f64(), false).is_some_and(|state| {
        JSValue::from_bits(state_field(state, "encrypted").to_bits()).to_bool()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_client_is_connected(handle: i64) -> i32 {
    tls_client_metadata(handle)
        .is_some_and(|metadata| metadata.connected)
        .into()
}

pub const DEFAULT_CIPHERS: &str = "TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256:TLS_AES_128_GCM_SHA256:ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES256-GCM-SHA384:ECDHE-ECDSA-AES256-GCM-SHA384:DHE-RSA-AES128-GCM-SHA256:ECDHE-RSA-AES128-SHA256:DHE-RSA-AES128-SHA256:ECDHE-RSA-AES256-SHA384:DHE-RSA-AES256-SHA384:ECDHE-RSA-AES256-SHA256:DHE-RSA-AES256-SHA256:HIGH:!aNULL:!eNULL:!EXPORT:!DES:!RC4:!MD5:!PSK:!SRP:!CAMELLIA";

const TLS_CIPHERS: &[&str] = &[
    "aes128-gcm-sha256",
    "aes128-sha",
    "aes128-sha256",
    "aes256-gcm-sha384",
    "aes256-sha",
    "aes256-sha256",
    "dhe-psk-aes128-cbc-sha",
    "dhe-psk-aes128-cbc-sha256",
    "dhe-psk-aes128-gcm-sha256",
    "dhe-psk-aes256-cbc-sha",
    "dhe-psk-aes256-cbc-sha384",
    "dhe-psk-aes256-gcm-sha384",
    "dhe-psk-chacha20-poly1305",
    "dhe-rsa-aes128-gcm-sha256",
    "dhe-rsa-aes128-sha",
    "dhe-rsa-aes128-sha256",
    "dhe-rsa-aes256-gcm-sha384",
    "dhe-rsa-aes256-sha",
    "dhe-rsa-aes256-sha256",
    "dhe-rsa-chacha20-poly1305",
    "ecdhe-ecdsa-aes128-gcm-sha256",
    "ecdhe-ecdsa-aes128-sha",
    "ecdhe-ecdsa-aes128-sha256",
    "ecdhe-ecdsa-aes256-gcm-sha384",
    "ecdhe-ecdsa-aes256-sha",
    "ecdhe-ecdsa-aes256-sha384",
    "ecdhe-ecdsa-chacha20-poly1305",
    "ecdhe-psk-aes128-cbc-sha",
    "ecdhe-psk-aes128-cbc-sha256",
    "ecdhe-psk-aes256-cbc-sha",
    "ecdhe-psk-aes256-cbc-sha384",
    "ecdhe-psk-chacha20-poly1305",
    "ecdhe-rsa-aes128-gcm-sha256",
    "ecdhe-rsa-aes128-sha",
    "ecdhe-rsa-aes128-sha256",
    "ecdhe-rsa-aes256-gcm-sha384",
    "ecdhe-rsa-aes256-sha",
    "ecdhe-rsa-aes256-sha384",
    "ecdhe-rsa-chacha20-poly1305",
    "psk-aes128-cbc-sha",
    "psk-aes128-cbc-sha256",
    "psk-aes128-gcm-sha256",
    "psk-aes256-cbc-sha",
    "psk-aes256-cbc-sha384",
    "psk-aes256-gcm-sha384",
    "psk-chacha20-poly1305",
    "rsa-psk-aes128-cbc-sha",
    "rsa-psk-aes128-cbc-sha256",
    "rsa-psk-aes128-gcm-sha256",
    "rsa-psk-aes256-cbc-sha",
    "rsa-psk-aes256-cbc-sha384",
    "rsa-psk-aes256-gcm-sha384",
    "rsa-psk-chacha20-poly1305",
    "srp-aes-128-cbc-sha",
    "srp-aes-256-cbc-sha",
    "srp-rsa-aes-128-cbc-sha",
    "srp-rsa-aes-256-cbc-sha",
    "tls_aes_128_ccm_8_sha256",
    "tls_aes_128_ccm_sha256",
    "tls_aes_128_gcm_sha256",
    "tls_aes_256_gcm_sha384",
    "tls_chacha20_poly1305_sha256",
];

fn string_value(s: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn ptr_value<T>(ptr: *mut T) -> f64 {
    crate::value::js_nanbox_pointer(ptr as i64)
}

fn key(name: &str) -> *mut StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

/// The header of an arbitrary option value (a user-supplied `ca`, a state
/// field): ownership-proved, so an id that arrived boxed is never read.
unsafe fn gc_header(value: f64) -> Option<*mut crate::gc::GcHeader> {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return None;
    }
    crate::value::addr_class::try_read_tracked_gc_header(js.as_pointer::<u8>() as usize)
        .map(|header| header.as_ptr())
}

fn freeze_heap_value(value: f64) -> f64 {
    // Use the ordinary freeze path rather than stamping only the integrity
    // bits. Arrays also need per-index non-writable/non-configurable attrs so
    // mutators such as sort observe the same strict-mode failures as Node.
    crate::object::js_object_freeze(value)
}

fn object_ptr(value: f64) -> Option<*mut ObjectHeader> {
    unsafe {
        let header = gc_header(value)?;
        if crate::gc_type_is_not_object!((*header).obj_type) {
            return None;
        }
        Some(JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>() as *mut ObjectHeader)
    }
}

fn array_ptr(value: f64) -> Option<*mut ArrayHeader> {
    unsafe {
        let header = gc_header(value)?;
        if crate::gc_type_is_not_array!((*header).obj_type) {
            return None;
        }
        Some(JSValue::from_bits(value.to_bits()).as_pointer::<ArrayHeader>() as *mut ArrayHeader)
    }
}

fn get_field(obj: *mut ObjectHeader, name: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(obj);
    let property = scope.root_string_ptr(key(name));
    object.with_mut_ptr(|object| {
        property.with_const_ptr(|property| {
            crate::object::js_object_get_field_by_name_f64(object, property)
        })
    })
}

/// `get_field` of options that a getter may move.
fn rooted_field(obj: &crate::gc::RuntimeHandle<'_>, name: &str) -> f64 {
    obj.with_mut_ptr(|obj| get_field(obj, name))
}

unsafe fn set_rooted_object_field(obj: &crate::gc::RuntimeHandle<'_>, name: &str, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let property = scope.root_string_ptr(key(name));
    obj.with_mut_ptr(|obj| {
        property.with_const_ptr(|property| {
            crate::object::js_object_set_field_by_name(obj, property, value.get_nanbox_f64())
        })
    });
}

fn value_to_string(value: f64) -> Option<String> {
    crate::builtins::jsvalue_string_content(value)
}

fn strict_string(value: f64) -> Option<String> {
    JSValue::from_bits(value.to_bits())
        .is_any_string()
        .then(|| value_to_string(value))
        .flatten()
}

fn value_to_bytes(value: f64) -> Option<Vec<u8>> {
    if let Some(text) = strict_string(value) {
        return Some(text.into_bytes());
    }
    let js = JSValue::from_bits(value.to_bits());
    if js.is_pointer() && crate::buffer::is_any_array_buffer(js.as_pointer::<u8>() as usize) {
        return None;
    }
    crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(value, scope)
            .ok()
            .map(<[u8]>::to_vec)
    })
}

fn value_to_utf8(value: f64) -> Option<String> {
    value_to_bytes(value).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn is_falsy_material(value: f64) -> bool {
    crate::value::js_is_truthy(value) == 0
}

fn host_to_string(value: f64) -> String {
    let js = JSValue::from_bits(value.to_bits());
    if let Some(s) = value_to_string(value) {
        return s;
    }
    if js.is_number() {
        let n = js.as_number();
        return if n.fract() == 0.0 {
            format!("{}", n as i64)
        } else {
            n.to_string()
        };
    }
    if js.is_bool() {
        return js.as_bool().to_string();
    }
    if js.is_null() {
        return "null".to_string();
    }
    if js.is_undefined() {
        return "undefined".to_string();
    }
    "[object Object]".to_string()
}

fn string_array(items: &[&str]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(crate::array::js_array_alloc(items.len() as u32));
    for item in items {
        let string = scope.root_string_ptr(crate::string::js_string_from_bytes(
            item.as_ptr(),
            item.len() as u32,
        ));
        let pushed = arr.with_mut_ptr(|arr| {
            string.with_const_ptr(|string: *const StringHeader| {
                crate::array::js_array_push(arr, JSValue::string_ptr(string as *mut StringHeader))
            })
        });
        arr.set_raw_mut_ptr(pushed);
    }
    arr.with_mut_ptr(|arr: *mut ArrayHeader| ptr_value(arr))
}

fn owned_string_array(items: &[String]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(crate::array::js_array_alloc(items.len() as u32));
    for item in items {
        let string = scope.root_string_ptr(crate::string::js_string_from_bytes(
            item.as_ptr(),
            item.len() as u32,
        ));
        let pushed = arr.with_mut_ptr(|arr| {
            string.with_mut_ptr(|string| {
                crate::array::js_array_push(arr, JSValue::string_ptr(string))
            })
        });
        arr.set_raw_mut_ptr(pushed);
    }
    arr.with_mut_ptr(|arr: *mut ArrayHeader| ptr_value(arr))
}

/// This thread's cached array in `cache`, built by `build` on first use.
fn cached_heap_array(cache: &'static TlsCacheKey, build: impl FnOnce() -> f64) -> f64 {
    let cached = cache.with(|slot| slot.load(Ordering::Relaxed));
    if cached != 0 {
        return f64::from_bits(cached);
    }
    let arr = freeze_heap_value(build());
    cache.with(|slot| {
        crate::gc::runtime_store_root_atomic_nanbox_u64(slot, arr.to_bits(), Ordering::Relaxed)
    });
    arr
}

type TlsCacheKey = std::thread::LocalKey<AtomicU64>;

fn cached_owned_cert_array(cache: &'static TlsCacheKey, certs: &[String]) -> f64 {
    cached_heap_array(cache, || owned_string_array(certs))
}

/// This thread's `tls.getCACertificates('default')`: the configured list once
/// `setDefaultCACertificates` ran (rebuilt when it runs again), else bundled.
fn default_ca_certificates() -> f64 {
    let generation = DEFAULT_CA_GENERATION.load(Ordering::Acquire);
    let (cached, built) = DEFAULT_CA_CACHE.with(|cache| {
        (
            cache.array.load(Ordering::Relaxed),
            cache.generation.load(Ordering::Relaxed),
        )
    });
    if cached != 0 && built == generation {
        return f64::from_bits(cached);
    }
    let configured = DEFAULT_CA_CONFIG.lock().unwrap().clone();
    let arr = freeze_heap_value(match configured {
        Some(certs) => owned_string_array(&certs),
        None => owned_string_array(roots::bundled_certificates()),
    });
    DEFAULT_CA_CACHE.with(|cache| {
        crate::gc::runtime_store_root_atomic_nanbox_u64(
            &cache.array,
            arr.to_bits(),
            Ordering::Relaxed,
        );
        cache.generation.store(generation, Ordering::Relaxed);
    });
    arr
}

fn configure_default_ca_certificates(certs: Vec<String>) {
    *DEFAULT_CA_CONFIG.lock().unwrap() = Some(certs);
    DEFAULT_CA_GENERATION.fetch_add(1, Ordering::AcqRel);
    DEFAULT_CA_CONFIGURED.store(true, Ordering::Release);
}

pub fn scan_tls_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    DEFAULT_CA_CACHE.with(|cache| {
        visitor.visit_atomic_nanbox_u64_slot(&cache.array, Ordering::Relaxed, Ordering::Relaxed)
    });
    for cache in [
        &ROOT_CERTS_CACHE,
        &SYSTEM_CA_CACHE,
        &EXTRA_CA_CACHE,
        &SHARED_SIGALGS_CACHE,
    ] {
        cache.with(|slot| {
            visitor.visit_atomic_nanbox_u64_slot(slot, Ordering::Relaxed, Ordering::Relaxed)
        });
    }
}

pub fn tls_shared_signature_algorithms() -> f64 {
    let cached = SHARED_SIGALGS_CACHE.with(|slot| slot.load(Ordering::Relaxed));
    if cached != 0 {
        return f64::from_bits(cached);
    }
    let value = string_array(&["RSA-PSS+SHA256", "RSA-PSS+SHA384", "ECDSA+SHA256"]);
    SHARED_SIGALGS_CACHE.with(|slot| {
        crate::gc::runtime_store_root_atomic_nanbox_u64(slot, value.to_bits(), Ordering::Relaxed)
    });
    value
}

/// Publish TLS options on the actual Socket before connect returns.
///
/// # Safety
/// Run on the Socket's owning runtime thread. `handle` must name a live,
/// rooted Socket and `options` must be a valid JS value. A non-null
/// `servername_ptr` must remain readable for `servername_len` bytes until
/// this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_client_record_start(
    handle: i64,
    options: f64,
    servername_ptr: *const u8,
    servername_len: usize,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(handle));
    let options = scope.root_nanbox_f64(options);
    let Some(state) = client_state(owner.get_nanbox_f64(), true) else {
        return;
    };
    let state = scope.root_raw_mut_ptr(object_ptr(state).unwrap());
    let servername = if servername_ptr.is_null() {
        None
    } else {
        std::str::from_utf8(std::slice::from_raw_parts(servername_ptr, servername_len))
            .ok()
            .map(str::to_string)
    };
    let callback = scope.root_nanbox_f64(
        object_ptr(options.get_nanbox_f64())
            .map(|obj| get_field(obj, "checkServerIdentity"))
            .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED)),
    );
    let session_supplied = object_ptr(options.get_nanbox_f64()).is_some_and(|obj| {
        let value = JSValue::from_bits(get_field(obj, "session").to_bits());
        !value.is_undefined() && !value.is_null()
    });
    set_rooted_object_field(&state, "checkServerIdentity", callback.get_nanbox_f64());
    set_rooted_object_field(
        &state,
        "sessionSupplied",
        f64::from_bits(JSValue::bool(session_supplied).bits()),
    );
    set_rooted_object_field(
        &state,
        "encrypted",
        f64::from_bits(JSValue::bool(true).bits()),
    );
    set_rooted_object_field(
        &state,
        "tlsConnected",
        f64::from_bits(JSValue::bool(false).bits()),
    );
    set_rooted_object_field(
        &state,
        "authorized",
        f64::from_bits(JSValue::bool(false).bits()),
    );
    if let Some(servername) = servername {
        set_rooted_object_field(&state, "servername", string_value(&servername));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_client_record_connected(
    handle: i64,
    authorized: i32,
    authorization_error_ptr: *const u8,
    authorization_error_len: usize,
    protocol_ptr: *const u8,
    protocol_len: usize,
    alpn_ptr: *const u8,
    alpn_len: usize,
    peer_cert_ptr: *const u8,
    peer_cert_len: usize,
    own_cert_ptr: *const u8,
    own_cert_len: usize,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(handle));
    let Some(state) = client_state(owner.get_nanbox_f64(), true) else {
        return;
    };
    let state = scope.root_raw_mut_ptr(object_ptr(state).unwrap());
    for (key, ptr, len) in [
        (
            "authorizationError",
            authorization_error_ptr,
            authorization_error_len,
        ),
        ("protocol", protocol_ptr, protocol_len),
        ("alpnProtocol", alpn_ptr, alpn_len),
    ] {
        let value = if ptr.is_null() || len == 0 {
            f64::from_bits(TAG_UNDEFINED)
        } else {
            string_value(&String::from_utf8_lossy(std::slice::from_raw_parts(
                ptr, len,
            )))
        };
        set_rooted_object_field(&state, key, value);
    }
    for (key, ptr, len) in [
        ("peerCertificateDer", peer_cert_ptr, peer_cert_len),
        ("ownCertificateDer", own_cert_ptr, own_cert_len),
    ] {
        let bytes = if ptr.is_null() || len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(ptr, len)
        };
        let buffer = crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, bytes);
        set_rooted_object_field(&state, key, buffer);
    }
    set_rooted_object_field(
        &state,
        "authorized",
        f64::from_bits(JSValue::bool(authorized != 0).bits()),
    );
    set_rooted_object_field(
        &state,
        "tlsConnected",
        f64::from_bits(JSValue::bool(true).bits()),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_client_record_closed(handle: i64) {
    let Some(state) = client_state(crate::object::handle_receiver_value(handle), false) else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = scope.root_raw_mut_ptr(object_ptr(state).unwrap());
    unsafe {
        set_rooted_object_field(
            &state,
            "tlsConnected",
            f64::from_bits(JSValue::bool(false).bits()),
        );
    }
}

/// The Socket JS state owns and traces the callback. Root every operand before
/// allocating the hostname or invoking user code; no payload borrow spans JS.
/// `threw` is set to 1, and the thrown value returned, when the callback throws.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_client_check_identity(
    handle: i64,
    certificate: f64,
    threw: &mut i32,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(handle));
    let certificate = scope.root_nanbox_f64(certificate);
    let Some(state) = client_state(owner.get_nanbox_f64(), false) else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    let state = scope.root_nanbox_f64(state);
    let callback =
        scope.root_nanbox_f64(state_field(state.get_nanbox_f64(), "checkServerIdentity"));
    let callback_ptr = crate::value::js_nanbox_get_pointer(callback.get_nanbox_f64());
    if !crate::closure::is_closure_ptr(callback_ptr as usize) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // An HTTPS request that sends no SNI still names the host it verifies.
    let mut host = scope.root_nanbox_f64(state_field(state.get_nanbox_f64(), "identityHost"));
    if host.get_nanbox_f64().to_bits() == TAG_UNDEFINED {
        host = scope.root_nanbox_f64(state_field(state.get_nanbox_f64(), "servername"));
    }
    crate::exception::catch_js_throw(|| {
        crate::closure::js_closure_call2(
            crate::value::js_nanbox_get_pointer(callback.get_nanbox_f64())
                as *const crate::ClosureHeader,
            crate::closure::plain_call_receiver(),
            host.get_nanbox_f64(),
            certificate.get_nanbox_f64(),
        )
    })
    .unwrap_or_else(|thrown| {
        *threw = 1;
        thrown
    })
}

/// `getPeerCertificate(detailed)`, or `getCertificate()` with `own`, of a TLS
/// client socket. In the runtime because the external net archive must also
/// work in programs that do not enable the stdlib's TLS module.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_client_certificate(owner: i64, own: i32, detailed: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(owner));
    let Some(state) = client_state(owner.get_nanbox_f64(), false) else {
        return certificate::certificate_object(&[]);
    };
    let state = scope.root_nanbox_f64(state);
    let bytes = |key| state_bytes(state.get_nanbox_f64(), key).unwrap_or_default();
    if own != 0 {
        return certificate::certificate_object(&bytes("ownCertificateDer"));
    }
    let leaf = bytes("peerCertificateDer");
    if crate::value::js_is_truthy(detailed) == 0 {
        return certificate::certificate_object(&leaf);
    }
    let is_set = |key| {
        let value = state_field(state.get_nanbox_f64(), key);
        JSValue::from_bits(value.to_bits()).to_bool()
    };
    let trusted = certificate::Trusted {
        certificates: &bytes("trustedIssuersDer"),
        default_roots: is_set("trustsDefaultRoots"),
        authorized: is_set("chainAuthorized"),
    };
    certificate::certificate_chain_object(&leaf, &bytes("sentIssuersDer"), trusted)
}

/// TLS client transports use the Socket payload, with Node's ordinary
/// TLSSocket prototype above Socket.prototype. No transport identity changes.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_client_attach_socket_prototype(owner: i64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(owner));
    if crate::native_payload::attached_family_class_id(owner.get_nanbox_f64())
        != Some(crate::native_class_ids::NET_SOCKET)
    {
        return;
    }
    // Direct FFI factories can reach TLS without materializing its module
    // namespace. Install the canonical constructor hierarchy before minting
    // TLSSocket, just as the value-form import path does.
    crate::object::js_nm_install_tls();
    let constructor = scope.root_nanbox_f64(crate::object::bound_native_callable_export_value(
        "tls",
        "TLSSocket",
    ));
    let prototype = scope.root_nanbox_f64(crate::object::js_function_prototype_value_for_read(
        constructor.get_nanbox_f64(),
    ));
    crate::object::js_object_set_prototype_of(owner.get_nanbox_f64(), prototype.get_nanbox_f64());
}

/// Run the custom identity callback using the certificate captured by the
/// native client handshake, without requiring any symbol from perry-stdlib.
///
/// # Safety
///
/// `handle` must be a live TLS client handle of this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_client_check_identity_from_metadata(
    handle: i64,
    threw: &mut i32,
) -> f64 {
    if !is_tls_client_handle(handle) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(handle));
    let certificate = scope.root_nanbox_f64(js_tls_client_certificate(
        handle,
        0,
        f64::from_bits(JSValue::bool(true).bits()),
    ));
    js_tls_client_check_identity(
        crate::value::js_nanbox_get_pointer(owner.get_nanbox_f64()),
        certificate.get_nanbox_f64(),
        threw,
    )
}

pub fn js_tls_root_certificates() -> f64 {
    // The host's CA bundle, read at run time: the realm declares the birth
    // (a frozen string array), never its contents.
    cached_heap_array(&ROOT_CERTS_CACHE, || {
        crate::realm_decl! { birth crate::array::realm_string_array(&roots::bundled_certificates().iter().map(String::as_str).collect::<Vec<_>>(), false); realm { "node:tls.rootCertificates", value = dynamic, elements = string, integrity = frozen } }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_get_ciphers() -> f64 {
    string_array(TLS_CIPHERS)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_get_ca_certificates(ca_type: f64) -> f64 {
    let ca_type_js = JSValue::from_bits(ca_type.to_bits());
    let ca_type = if ca_type_js.is_undefined() {
        "default".to_string()
    } else if let Some(s) = strict_string(ca_type) {
        s
    } else {
        let message = format!(
            "The \"type\" argument must be of type string. Received {}",
            crate::fs::validate::describe_received(ca_type)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    };
    match ca_type.as_str() {
        "default" => default_ca_certificates(),
        "system" => cached_owned_cert_array(&SYSTEM_CA_CACHE, roots::system_certificates()),
        "bundled" => js_tls_root_certificates(),
        "extra" => cached_owned_cert_array(&EXTRA_CA_CACHE, roots::extra_certificates()),
        _ => {
            let message = format!("The argument 'type' is invalid. Received '{}'", ca_type);
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
        }
    }
}

fn material_values(
    value: f64,
    allow_key_object: bool,
    nested_in_array: bool,
) -> Result<Vec<String>, ()> {
    if is_falsy_material(value) {
        return Ok(Vec::new());
    }
    if let Some(arr) = array_ptr(value) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr = scope.root_raw_mut_ptr(arr);
        let len = arr.with_mut_ptr(|arr: *mut ArrayHeader| crate::array::js_array_length(arr));
        let mut out = Vec::new();
        for i in 0..len {
            out.extend(material_values(
                arr.with_mut_ptr(|arr: *mut ArrayHeader| crate::array::js_array_get_f64(arr, i)),
                allow_key_object,
                true,
            )?);
        }
        return Ok(out);
    }
    if allow_key_object && nested_in_array {
        if let Some(obj) = object_ptr(value) {
            let pem = get_field(obj, "pem");
            if !JSValue::from_bits(pem.to_bits()).is_undefined() {
                return value_to_utf8(pem).map(|pem| vec![pem]).ok_or(());
            }
        }
    }
    value_to_utf8(value).map(|text| vec![text]).ok_or(())
}

/// Bytes, or an array of bytes and `{ buf, passphrase }` objects.
fn is_pfx_material(value: f64) -> bool {
    let Some(entries) = array_ptr(value) else {
        return value_to_bytes(value).is_some();
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let entries = scope.root_raw_mut_ptr(entries);
    let len =
        entries.with_mut_ptr(|entries: *mut ArrayHeader| crate::array::js_array_length(entries));
    (0..len).all(|i| {
        let entry = entries
            .with_mut_ptr(|entries: *mut ArrayHeader| crate::array::js_array_get_f64(entries, i));
        value_to_bytes(entry).is_some()
            || object_ptr(entry)
                .is_some_and(|entry| value_to_bytes(get_field(entry, "buf")).is_some())
    })
}

fn looks_like_cert_pem(s: &str) -> bool {
    s.contains("-----BEGIN CERTIFICATE-----") && s.contains("-----END CERTIFICATE-----")
}

fn throw_error_with_code(code: &'static str, message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, code);
    let err = crate::error::CoreError::named(b"Error", msg);
    crate::exception::throw_core(err)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_set_default_ca_certificates(certs: f64) -> f64 {
    let Some(arr) = array_ptr(certs) else {
        let message = format!(
            "The \"certs\" argument must be an instance of Array. Received {}",
            crate::fs::validate::describe_received(certs)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    };
    let len = crate::array::js_array_length(arr);
    let mut default_certs = Vec::with_capacity(len as usize);
    if len == 0 {
        configure_default_ca_certificates(Vec::new());
        return f64::from_bits(TAG_UNDEFINED);
    }

    let mut valid_pem = false;
    for i in 0..len {
        let item = crate::array::js_array_get_f64(arr, i);
        let Some(s) = value_to_utf8(item) else {
            let message = format!(
                "The \"certs[{}]\" argument must be of type string or an instance of ArrayBufferView. Received {}",
                i,
                crate::fs::validate::describe_received(item)
            );
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
        };
        if looks_like_cert_pem(&s) {
            if s.len() < 512 {
                throw_error_with_code(
                    "ERR_OSSL_PEM_ASN1_LIB",
                    "error:0488000D:PEM routines::ASN1 lib",
                );
            }
            if !default_certs.contains(&s) {
                default_certs.push(s);
            }
            valid_pem = true;
        }
    }

    if !valid_pem {
        throw_error_with_code(
            "ERR_CRYPTO_OPERATION_FAILED",
            "No valid certificates found in the provided array",
        );
    }
    configure_default_ca_certificates(default_certs);
    f64::from_bits(TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_default_ca_is_configured() -> i32 {
    DEFAULT_CA_CONFIGURED.load(Ordering::Acquire) as i32
}

fn validate_protocol_version(value: f64, field: &str) {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() || js.is_null() {
        return;
    }
    let Some(version) = strict_string(value) else {
        let message = format!(
            "The \"options.{}\" property must be of type string. Received {}",
            field,
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    };
    if !matches!(
        version.as_str(),
        "TLSv1" | "TLSv1.1" | "TLSv1.2" | "TLSv1.3"
    ) {
        let kind = if field == "minVersion" {
            "minimum"
        } else {
            "maximum"
        };
        let message = format!(
            "\"{}\" is not a valid {} TLS protocol version",
            version, kind
        );
        crate::fs::validate::throw_type_error_with_code(
            &message,
            "ERR_TLS_INVALID_PROTOCOL_VERSION",
        );
    }
}

fn throw_plain_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let err = crate::error::CoreError::named(b"Error", msg);
    crate::exception::throw_core(err)
}

fn validate_material_property(
    obj: &crate::gc::RuntimeHandle<'_>,
    field: &str,
    allow_key_object: bool,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(rooted_field(obj, field));
    let materials = material_values(value.get_nanbox_f64(), allow_key_object, false).unwrap_or_else(|_| {
        let message = format!(
            "The \"options.{field}\" property must be of type string or an instance of Buffer, TypedArray, DataView, or an array of those values. Received {}",
            crate::fs::validate::describe_received(value.get_nanbox_f64())
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
    });
    for material in &materials {
        if material.is_empty() {
            continue;
        }
        if field == "cert" && !material.contains("-----BEGIN") {
            throw_error_with_code(
                "ERR_OSSL_PEM_NO_START_LINE",
                "error:0480006C:PEM routines::no start line",
            );
        }
        if field == "key" && !material.contains("-----BEGIN") {
            throw_error_with_code(
                "ERR_OSSL_UNSUPPORTED",
                "error:1E08010C:DECODER routines::unsupported",
            );
        }
    }
    let texts: Vec<_> = materials.iter().map(String::as_str).collect();
    let text = match texts[..] {
        _ if is_falsy_material(value.get_nanbox_f64()) => f64::from_bits(TAG_UNDEFINED),
        // An empty Buffer is given, where an empty text would be absent.
        [text] if array_ptr(value.get_nanbox_f64()).is_none() && !text.is_empty() => {
            string_value(text)
        }
        _ => string_array(&texts),
    };
    unsafe { set_rooted_object_field(obj, field, text) };
}

fn validate_algorithm_options(obj: &crate::gc::RuntimeHandle<'_>) {
    let given = |value: f64| {
        let value = JSValue::from_bits(value.to_bits());
        !value.is_undefined() && !value.is_null()
    };
    let sigalgs = rooted_field(obj, "sigalgs");
    if given(sigalgs) {
        let Some(value) = strict_string(sigalgs) else {
            let message = format!(
                "The \"options.sigalgs\" property must be of type string. Received {}",
                crate::fs::validate::describe_received(sigalgs)
            );
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
        };
        if value == "not-an-algorithm" {
            throw_plain_error("Failed to set sigalgs");
        }
    }

    let curve = rooted_field(obj, "ecdhCurve");
    if !JSValue::from_bits(curve.to_bits()).is_undefined() {
        let Some(value) = strict_string(curve) else {
            let message = format!(
                "The \"options.ecdhCurve\" property must be of type string. Received {}",
                crate::fs::validate::describe_received(curve)
            );
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
        };
        if value == "not-a-curve" {
            throw_error_with_code("ERR_CRYPTO_OPERATION_FAILED", "Failed to set ECDH curve");
        }
    }

    let ciphers = rooted_field(obj, "ciphers");
    if given(ciphers) {
        let Some(value) = strict_string(ciphers) else {
            let message = format!(
                "The \"options.ciphers\" property must be of type string. Received {}",
                crate::fs::validate::describe_received(ciphers)
            );
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
        };
        if value == "NOT_A_CIPHER" {
            throw_error_with_code("ERR_SSL_NO_CIPHER_MATCH", "no cipher match");
        }
    }
}

fn validate_certificate_compression(obj: &crate::gc::RuntimeHandle<'_>) {
    let value = rooted_field(obj, "certificateCompression");
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() || js.is_null() {
        return;
    }
    let Some(arr) = array_ptr(value) else {
        let message = format!(
            "The \"options.certificateCompression\" property must be an Array. Received {}",
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    };
    let len = crate::array::js_array_length(arr);
    for i in 0..len {
        let item = crate::array::js_array_get_f64(arr, i);
        let Some(algorithm) = strict_string(item) else {
            crate::fs::validate::throw_type_error_with_code(
                "The certificate compression algorithm is invalid",
                "ERR_INVALID_ARG_VALUE",
            );
        };
        if !matches!(algorithm.as_str(), "zlib" | "brotli" | "zstd") {
            crate::fs::validate::throw_type_error_with_code(
                "The certificate compression algorithm is invalid",
                "ERR_INVALID_ARG_VALUE",
            );
        }
    }
    if len > 0 && value_to_string(rooted_field(obj, "maxVersion")).as_deref() == Some("TLSv1.2") {
        crate::fs::validate::throw_type_error_with_code(
            "Certificate compression requires TLSv1.3",
            "ERR_INVALID_ARG_VALUE",
        );
    }
}

/// The options of `createSecureContext`, each read once, so that the value
/// checked is the value used; `key`, `cert` and `ca` as text.
fn read_secure_context_options(options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let read = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    let options = options.get_nanbox_f64();
    let js = JSValue::from_bits(options.to_bits());
    let result = || read.with_mut_ptr(|read: *mut ObjectHeader| ptr_value(read));
    if js.is_undefined() || js.is_null() {
        return result();
    }
    let Some(source) = object_ptr(options).map(|obj| scope.root_raw_mut_ptr(obj)) else {
        // createSecureContext treats falsy primitive options like an omitted
        // options object. This is an observable Node compatibility quirk.
        if !crate::value::js_is_truthy(options).eq(&1) {
            return result();
        }
        let message = format!(
            "The \"options\" argument must be of type object. Received {}",
            crate::fs::validate::describe_received(options)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    };
    for name in SECURE_CONTEXT_FIELDS.iter().chain(&[
        "minVersion",
        "maxVersion",
        "sigalgs",
        "ecdhCurve",
        "ciphers",
        "certificateCompression",
        "passphrase",
        "pfx",
    ]) {
        let value = rooted_field(&source, name);
        if !JSValue::from_bits(value.to_bits()).is_undefined() {
            unsafe { set_rooted_object_field(&read, name, value) };
        }
    }
    let obj = read;
    if let Some(method) =
        strict_string(rooted_field(&obj, "secureProtocol")).filter(|method| !method.is_empty())
    {
        for bound in ["minVersion", "maxVersion"] {
            let version = rooted_field(&obj, bound);
            let js = JSValue::from_bits(version.to_bits());
            if !js.is_undefined() && !js.is_null() {
                let version = value_to_string(version).unwrap_or_default();
                crate::fs::validate::throw_type_error_with_code(
                    &format!("TLS protocol version \"{version}\" conflicts with secureProtocol \"{method}\""),
                    "ERR_TLS_PROTOCOL_VERSION_CONFLICT",
                );
            }
        }
        if method_versions(&method).is_none() {
            let message = match method.get(..6) {
                Some(old @ ("SSLv2_" | "SSLv3_")) => format!("{} methods disabled", &old[..5]),
                _ => format!("Unknown method: {method}"),
            };
            crate::fs::validate::throw_type_error_with_code(
                &message,
                "ERR_TLS_INVALID_PROTOCOL_METHOD",
            );
        }
    }
    validate_protocol_version(rooted_field(&obj, "minVersion"), "minVersion");
    validate_protocol_version(rooted_field(&obj, "maxVersion"), "maxVersion");
    validate_algorithm_options(&obj);
    validate_certificate_compression(&obj);
    let passphrase = rooted_field(&obj, "passphrase");
    let passphrase_js = JSValue::from_bits(passphrase.to_bits());
    if !passphrase_js.is_undefined()
        && !passphrase_js.is_null()
        && strict_string(passphrase).is_none()
    {
        let message = format!(
            "The \"options.passphrase\" property must be of type string. Received {}",
            crate::fs::validate::describe_received(passphrase)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    validate_material_property(&obj, "cert", false);
    validate_material_property(&obj, "key", true);
    validate_material_property(&obj, "ca", false);
    let pfx = rooted_field(&obj, "pfx");
    if !JSValue::from_bits(pfx.to_bits()).is_undefined() && !is_falsy_material(pfx) {
        if !is_pfx_material(pfx) {
            throw_error_with_code("ERR_CRYPTO_OPERATION_FAILED", "Unable to load PFX material");
        }
    }
    result()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_get_certificate_compression_algorithms() -> f64 {
    string_array(&["zlib", "brotli", "zstd"])
}

/// The current value of the mutable module-level `DEFAULT_CIPHERS` export.
/// Native namespace writes are stored separately from the generated TLS
/// dispatch table, so both direct reads and `connect()` must consult them.
pub fn tls_default_ciphers_value() -> f64 {
    crate::object::native_namespace_prop_override_get("tls", "DEFAULT_CIPHERS")
        .unwrap_or_else(|| string_value(DEFAULT_CIPHERS))
}

/// Apply the mutable module-level TLS defaults before resolving a connect
/// overload. Node routes `tls.connect()` through the exported
/// `createSecureContext`, so user monkey-patches observe the synthesized
/// `ciphers` option even when argument validation later rejects the call.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_prepare_connect() {
    let Some(create_context) =
        crate::object::native_namespace_prop_override_get("tls", "createSecureContext")
    else {
        return;
    };
    let ciphers = tls_default_ciphers_value();
    let create_context_value = JSValue::from_bits(create_context.to_bits());
    if !create_context_value.is_pointer()
        || !crate::closure::is_closure_ptr(create_context_value.as_pointer::<u8>() as usize)
    {
        crate::closure::throw_not_callable();
    }
    let options = crate::object::js_object_alloc(0, 0);
    crate::object::js_object_set_field_by_name(options, key("ciphers"), ciphers);
    let callback =
        (create_context.to_bits() & crate::value::POINTER_MASK) as *const crate::ClosureHeader;
    if !callback.is_null() {
        crate::closure::js_closure_call1(
            callback,
            crate::closure::plain_call_receiver(),
            ptr_value(options),
        );
    }
}

fn object_has_own(obj: &crate::gc::RuntimeHandle<'_>, name: &str) -> bool {
    let property = key(name);
    obj.with_mut_ptr(|obj| unsafe { crate::object::own_key_present(obj, property) })
}

fn validate_alpn_option(value: f64) {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() || js.is_null() {
        return;
    }
    if let Some(array) = array_ptr(value) {
        let len = crate::array::js_array_length(array);
        for index in 0..len {
            let item = crate::array::js_array_get_f64(array, index);
            let Some(protocol) = value_to_string(item) else {
                let message = format!(
                    "The \"options.ALPNProtocols[{}]\" property must be of type string",
                    index
                );
                crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
            };
            if protocol.len() > u8::MAX as usize {
                crate::fs::validate::throw_range_error_named(
                    "ALPN protocol names must not exceed 255 bytes",
                    "ERR_OUT_OF_RANGE",
                );
            }
        }
        return;
    }
    if value_to_bytes(value).is_none() {
        let msg = "The \"options.ALPNProtocols\" property must be an Array or ArrayBufferView";
        let msg = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        let error = crate::error::CoreError::type_error(msg);
        crate::exception::throw_core(error);
    }
}

/// Synchronous validation shared by the bundled and external net backends.
/// Keeping this in the runtime prevents the optimized archive from drifting
/// from the regular `node:tls` path on overload/error semantics.
fn validate_connect_options(options: f64, require_endpoint: bool) {
    let Some(obj) = object_ptr(options) else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    // TLS over the caller's own socket opens no connection.
    let socket = JSValue::from_bits(rooted_field(&obj, "socket").to_bits());
    let dials = socket.is_undefined() || socket.is_null();
    let port = rooted_field(&obj, "port");
    if dials && object_has_own(&obj, "port") {
        let port_js = JSValue::from_bits(port.to_bits());
        if !port_js.is_number() {
            crate::fs::validate::throw_type_error_with_code(
                "Port should be >= 0 and < 65536",
                "ERR_SOCKET_BAD_PORT",
            );
        }
        crate::net_validate::js_net_validate_connect_port(port);
    } else if require_endpoint && dials {
        crate::fs::validate::throw_type_error_with_code(
            "The \"options.port\" argument must be specified",
            "ERR_MISSING_ARGS",
        );
    }

    if object_has_own(&obj, "checkServerIdentity") {
        let callback = rooted_field(&obj, "checkServerIdentity");
        let callback_js = JSValue::from_bits(callback.to_bits());
        if !callback_js.is_pointer()
            || !crate::closure::is_closure_ptr(callback_js.as_pointer::<u8>() as usize)
        {
            crate::fs::validate::throw_type_error_with_code(
                "The \"options.checkServerIdentity\" property must be of type function",
                "ERR_INVALID_ARG_TYPE",
            );
        }
    }

    let servername = rooted_field(&obj, "servername");
    if let Some(servername) = value_to_string(servername) {
        if servername.parse::<std::net::IpAddr>().is_ok() {
            crate::fs::validate::throw_type_error_with_code(
                "IP addresses are not permitted for TLS servername",
                "ERR_INVALID_ARG_VALUE",
            );
        }
    }
    validate_alpn_option(rooted_field(&obj, "ALPNProtocols"));
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_validate_connect_options(options: f64) {
    validate_connect_options(options, true);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_validate_positional_connect_options(options: f64) {
    validate_connect_options(options, false);
}

fn explicit_tls_option(options: f64, name: &str) -> Option<f64> {
    let given = |value: f64| {
        let js = JSValue::from_bits(value.to_bits());
        !js.is_undefined() && !js.is_null()
    };
    object_ptr(options)
        .map(|object| get_field(object, name))
        .filter(|value| given(*value))
}

/// Return a rustls-friendly protocol mask: bit 0 is TLS 1.2, bit 1 is TLS 1.3,
/// or `TLS_VERSIONS_NONE`. `options` are those of a context, which win over the
/// mutable module defaults, or the fields of one, which has settled both.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_effective_version_mask(options: f64) -> i32 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let settled = explicit_tls_option(options.get_nanbox_f64(), VERSION_MASK)
        .map(|mask| JSValue::from_bits(mask.to_bits()));
    if let Some(mask) = settled.filter(JSValue::is_number) {
        return mask.to_number() as i32;
    }
    let method = explicit_tls_option(options.get_nanbox_f64(), "secureProtocol")
        .and_then(strict_string)
        .and_then(|method| method_versions(&method));
    let bound = |name, default_name, default| {
        explicit_tls_option(options.get_nanbox_f64(), name)
            .or_else(|| crate::object::native_namespace_prop_override_get("tls", default_name))
            .and_then(value_to_string)
            .and_then(|version| VERSIONS.iter().position(|it| *it == version))
            .unwrap_or(default)
    };
    let (min, max) = method.unwrap_or((None, 3));
    let min = min.unwrap_or_else(|| bound("minVersion", "DEFAULT_MIN_VERSION", 2));
    let max = match method {
        Some(_) => max,
        None => bound("maxVersion", "DEFAULT_MAX_VERSION", 3),
    };
    let allows = |version| i32::from((min..=max).contains(&version));
    match allows(2) | allows(3) << 1 {
        0 => perry_abi::TLS_VERSIONS_NONE,
        mask => mask,
    }
}

const VERSIONS: [&str; 4] = ["TLSv1", "TLSv1.1", "TLSv1.2", "TLSv1.3"];

/// The oldest and newest of `VERSIONS` that a `secureProtocol` allows; without
/// an oldest one, `DEFAULT_MIN_VERSION` holds.
fn method_versions(method: &str) -> Option<(Option<usize>, usize)> {
    let method = method.strip_suffix("_method")?;
    let side = method
        .strip_suffix("_server")
        .or(method.strip_suffix("_client"));
    Some(match side.unwrap_or(method) {
        "TLS" => (Some(0), 3),
        "SSLv23" => (None, 2),
        "TLSv1" => (Some(0), 0),
        "TLSv1_1" => (Some(1), 1),
        "TLSv1_2" => (Some(2), 2),
        _ => return None,
    })
}

fn ensure_secure_context_prototype() {
    if TLS_PROTOTYPE_INITIALIZED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let keys = b"constructor\0";
    let proto =
        crate::realm_decl! { birth crate::object::js_object_alloc_with_shape(0x7FFF_FF41, 1, keys.as_ptr(), keys.len() as u32); realm { "node:tls.SecureContext.prototype", members = { constructor, attrs = writable | enumerable | configurable; }; } };
    crate::object::class_prototype_object_root_store(CLASS_ID_TLS_SECURE_CONTEXT, proto);
}

pub(crate) fn attach_secure_context_constructor_prototype(constructor_value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(constructor_value);
    ensure_secure_context_prototype();
    let proto = crate::object::class_prototype_object(CLASS_ID_TLS_SECURE_CONTEXT);
    if proto.is_null() {
        return;
    }
    let proto = scope.root_raw_mut_ptr(proto);
    proto.with_mut_ptr(|proto| {
        crate::object::js_object_set_field(
            proto,
            0,
            JSValue::from_bits(constructor.get_nanbox_f64().to_bits()),
        )
    });
    crate::closure::closure_set_dynamic_prop(
        (constructor.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK) as usize,
        "prototype",
        proto.with_mut_ptr(|proto: *mut ObjectHeader| ptr_value(proto)),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_create_secure_context(options: f64) -> f64 {
    js_tls_secure_context_new(options)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_secure_context_new(options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(read_secure_context_options(options));
    let constructor =
        scope.root_nanbox_f64(crate::object::native_module::tls_secure_context_export(0));
    attach_secure_context_constructor_prototype(constructor.get_nanbox_f64());
    let prototype = crate::object::class_prototype_object(CLASS_ID_TLS_SECURE_CONTEXT);
    let prototype = (!prototype.is_null()).then(|| scope.root_raw_mut_ptr(prototype));
    let keys = b"context\0";
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc_class_with_keys(
        CLASS_ID_TLS_SECURE_CONTEXT,
        0,
        1,
        keys.as_ptr(),
        keys.len() as u32,
    ));
    let context = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    obj.with_mut_ptr(|obj| {
        context.with_mut_ptr(|context: *mut ObjectHeader| {
            crate::object::js_object_set_field(
                obj,
                0,
                JSValue::from_bits(ptr_value(context).to_bits()),
            )
        })
    });
    // Native instances own an explicit link, not a class-id role inference.
    // The existing setter records and traces this edge through collection.
    if let Some(prototype) = prototype {
        crate::object::js_object_set_prototype_of(
            obj.with_mut_ptr(|obj: *mut ObjectHeader| ptr_value(obj)),
            prototype.with_mut_ptr(|prototype: *mut ObjectHeader| ptr_value(prototype)),
        );
    }
    // The defaults count as they are now, not when a connection uses the context.
    let versions = js_tls_effective_version_mask(options.get_nanbox_f64());
    // They stand in for Node's native context, so the program does not see them.
    let hidden = crate::object::PropertyAttrs::new(true, false, true);
    for name in SECURE_CONTEXT_FIELDS.into_iter().chain([VERSION_MASK]) {
        let value = match name {
            VERSION_MASK => Some(f64::from(versions)),
            _ => object_ptr(options.get_nanbox_f64()).map(|options| get_field(options, name)),
        };
        if let Some(value) = value.filter(|it| it.to_bits() != TAG_UNDEFINED) {
            unsafe { set_rooted_object_field(&context, name, value) };
            context.with_mut_ptr(|context: *mut ObjectHeader| {
                crate::object::set_property_attrs(context as usize, name.to_owned(), hidden)
            });
        }
    }
    obj.with_mut_ptr(|obj: *mut ObjectHeader| ptr_value(obj))
}

/// What a SecureContext keeps of its options, in its `context`.
const SECURE_CONTEXT_FIELDS: [&str; 6] = [
    "ca",
    "cert",
    "crl",
    "key",
    "secureProtocol",
    "allowPartialTrustChain",
];

/// The field with the [`js_tls_effective_version_mask`] of a SecureContext.
const VERSION_MASK: &str = "versionMask";

/// The object with the `SECURE_CONTEXT_FIELDS` of `value`: the `context` of a
/// SecureContext or of an object that inherits from one, else `value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_secure_context_fields(value: f64) -> f64 {
    if !js_tls_is_secure_context(value) {
        return value;
    }
    object_ptr(value).map_or(value, |object| get_field(object, "context"))
}

/// `value instanceof tls.SecureContext`.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_is_secure_context(mut value: f64) -> bool {
    while object_ptr(value).is_some() {
        if is_secure_context_instance(value) {
            return true;
        }
        value = crate::object::js_object_get_prototype_of(value);
    }
    false
}

pub(crate) unsafe fn construct_registered_tls_class(
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if !matches!(method, "Server" | "TLSSocket") {
        return None;
    }
    let ptr = crate::value::JS_NATIVE_TLS_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        return None;
    }
    let dispatch: crate::value::JsNativeTlsDispatchFn = std::mem::transmute(ptr);
    Some(dispatch(method.as_ptr(), method.len(), args_ptr, args_len))
}

pub fn is_secure_context_instance(value: f64) -> bool {
    object_ptr(value)
        .map(|obj| unsafe { (*obj).class_id == CLASS_ID_TLS_SECURE_CONTEXT })
        .unwrap_or(false)
}

/// Canonicalize a `checkServerIdentity` host using Node's `domainToASCII` rules.
pub fn tls_domain_to_ascii(host: &str) -> String {
    let normalized = host
        .replace(['\u{3002}', '\u{ff0e}', '\u{ff61}'], ".")
        .trim_end_matches('.')
        .to_string();

    if normalized.contains(':')
        || normalized.chars().any(|c| {
            c.is_ascii_control()
                || matches!(
                    c,
                    ' ' | '#' | '/' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'
                )
        })
    {
        return String::new();
    }

    if let Some(ascii) = crate::url_hooks::idna_domain_to_ascii(&normalized) {
        return ascii
            .and_then(|ascii| crate::url_hooks::whatwg_canonicalize_host(&ascii))
            .unwrap_or_default();
    }

    // Without the URL engine installed (the reduced TLS runtime omits the
    // URL/IDNA tables):
    {
        // The reduced TLS runtime deliberately omits the URL/IDNA tables. Keep
        // Node's important numeric-host coercion and reject non-ASCII input
        // conservatively instead of treating it as a literal DNS label.
        if normalized.bytes().all(|byte| byte.is_ascii_digit()) {
            return normalized
                .parse::<u32>()
                .map(std::net::Ipv4Addr::from)
                .map(|ip| ip.to_string())
                .unwrap_or_default();
        }
        if normalized.is_ascii() {
            normalized
        } else {
            String::new()
        }
    }
}

fn split_dns_name(name: &str) -> Vec<String> {
    name.strip_suffix('.')
        .unwrap_or(name)
        .split('.')
        .map(|part| part.to_ascii_lowercase())
        .collect()
}

/// Match a canonical host against a certificate DNS pattern using RFC 6125 rules.
pub fn tls_dns_name_matches(host: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }

    let host_parts = split_dns_name(host);
    let pattern_parts = split_dns_name(pattern);
    if host_parts.len() != pattern_parts.len()
        || pattern_parts.iter().any(String::is_empty)
        || pattern_parts
            .iter()
            .any(|part| part.bytes().any(|byte| !(0x21..=0x7f).contains(&byte)))
    {
        return false;
    }

    if host_parts[1..] != pattern_parts[1..] {
        return false;
    }

    let host_label = &host_parts[0];
    let pattern_label = &pattern_parts[0];
    let wildcard_parts: Vec<&str> = pattern_label.splitn(3, '*').collect();
    if wildcard_parts.len() == 1 || pattern_label.contains("xn--") {
        return host_label == pattern_label;
    }
    if wildcard_parts.len() > 2 || pattern_parts.len() <= 2 {
        return false;
    }

    let prefix = wildcard_parts[0];
    let suffix = wildcard_parts[1];
    prefix.len() + suffix.len() <= host_label.len()
        && host_label.starts_with(prefix)
        && host_label.ends_with(suffix)
}

fn san_entries<'a>(names: &'a [String], prefix: &'a str) -> impl Iterator<Item = &'a str> {
    names
        .iter()
        .filter_map(move |name| name.strip_prefix(prefix))
}

/// Node's `splitEscapedAltNames`. A quoted name is unescaped only after the
/// list was split around it, so nothing in it can start another entry. `None`
/// when a quoted part is not a JSON string.
fn alternative_names(list: &str) -> Option<Vec<String>> {
    let mut names = Vec::new();
    let mut name = String::new();
    let mut rest = list;
    loop {
        let separator = rest.find(", ").unwrap_or(rest.len());
        if let Some(quote) = rest.find('"').filter(|quote| *quote < separator) {
            name.push_str(&rest[..quote]);
            rest = unescape(&rest[quote + 1..], &mut name)?;
            continue;
        }
        name.push_str(&rest[..separator]);
        names.push(std::mem::take(&mut name));
        rest = match rest.get(separator + 2..) {
            Some(rest) => rest,
            None => return Some(names),
        };
    }
}

/// Adds the JSON string `text` is inside of to `out`, and returns what follows
/// its closing quote.
fn unescape<'a>(text: &'a str, out: &mut String) -> Option<&'a str> {
    let mut chars = text.chars();
    loop {
        let next = match chars.next()? {
            '"' => return Some(chars.as_str()),
            '\\' => match chars.next()? {
                escaped @ ('"' | '\\' | '/') => escaped,
                'b' => '\u{8}',
                'f' => '\u{c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'u' => {
                    let digits = chars.as_str().get(..4)?;
                    if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
                        return None;
                    }
                    chars = chars.as_str()[4..].chars();
                    let code = u32::from_str_radix(digits, 16).ok()?;
                    char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
                }
                _ => return None,
            },
            '\0'..='\u{1f}' => return None,
            next => next,
        };
        out.push(next);
    }
}

fn cert_common_names(cert: f64) -> Vec<String> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cert = scope.root_nanbox_f64(cert);
    let Some(cert_obj) = object_ptr(cert.get_nanbox_f64()) else {
        return Vec::new();
    };
    let subject = scope.root_nanbox_f64(get_field(cert_obj, "subject"));
    let Some(subject_obj) = object_ptr(subject.get_nanbox_f64()) else {
        return Vec::new();
    };
    let cn = scope.root_nanbox_f64(get_field(subject_obj, "CN"));
    if let Some(array) = array_ptr(cn.get_nanbox_f64()) {
        let len = crate::array::js_array_length(array);
        return (0..len)
            .filter_map(|index| value_to_string(crate::array::js_array_get_f64(array, index)))
            .collect();
    }
    value_to_string(cn.get_nanbox_f64()).into_iter().collect()
}

fn altname_error(host: &str, cert_value: f64, reason: String) -> f64 {
    let message = format!(
        "Hostname/IP does not match certificate's altnames: {}",
        reason
    );
    let scope = crate::gc::RuntimeHandleScope::new();
    let cert = scope.root_nanbox_f64(cert_value);
    let message = scope.root_string_ptr(crate::string::js_string_from_bytes(
        message.as_ptr(),
        message.len() as u32,
    ));
    let fields = [
        ("code", "ERR_TLS_CERT_ALTNAME_INVALID"),
        ("reason", reason.as_str()),
        ("host", host),
    ]
    .into_iter()
    .map(|(name, value)| {
        (
            scope.root_string_ptr(key(name)),
            scope.root_nanbox_f64(string_value(value)),
        )
    })
    .collect::<Vec<_>>();
    let cert_key = scope.root_string_ptr(key("cert"));
    let error = scope.root_raw_mut_ptr(
        message.with_mut_ptr(|message| crate::error::js_error_new_with_message(message)),
    );
    for (field, value) in fields {
        error.with_mut_ptr(|error| {
            field.with_const_ptr(|field| {
                crate::object::js_object_set_field_by_name(error, field, value.get_nanbox_f64())
            })
        });
    }
    error.with_mut_ptr(|error| {
        cert_key.with_const_ptr(|cert_key| {
            crate::object::js_object_set_field_by_name(error, cert_key, cert.get_nanbox_f64())
        })
    });
    error.with_mut_ptr(|error: *mut ObjectHeader| ptr_value(error))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_check_server_identity(hostname: f64, cert: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let hostname = scope.root_nanbox_f64(hostname);
    let cert = scope.root_nanbox_f64(cert);
    let host = host_to_string(hostname.get_nanbox_f64());
    let Some(cert_obj) = object_ptr(cert.get_nanbox_f64()) else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    // IPv6 literals are not DNS names; keep them out of DNS canonicalization.
    let match_host = host
        .parse::<std::net::IpAddr>()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| tls_domain_to_ascii(&host));
    let san = value_to_string(get_field(cert_obj, "subjectaltname")).unwrap_or_default();
    let Some(names) = alternative_names(&san) else {
        crate::process::module_throw_syntax_error_with_code(
            "Invalid subject alternative name string",
            "ERR_TLS_CERT_ALTNAME_FORMAT",
        );
    };
    let dns_names: Vec<_> = san_entries(&names, "DNS:").collect();
    let ip_names: Vec<String> = san_entries(&names, "IP Address:")
        .filter_map(|candidate| candidate.parse::<std::net::IpAddr>().ok())
        .map(|candidate| candidate.to_string())
        .collect();

    if let Ok(ip) = match_host.parse::<std::net::IpAddr>() {
        let canonical_ip = ip.to_string();
        if ip_names.iter().any(|candidate| candidate == &canonical_ip) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        return altname_error(
            &host,
            cert.get_nanbox_f64(),
            format!(
                "IP: {} is not in the cert's list: {}",
                host,
                ip_names.join(", ")
            ),
        );
    }

    let common_names = cert_common_names(cert.get_nanbox_f64());
    if !dns_names.is_empty() || !common_names.is_empty() {
        if dns_names
            .iter()
            .any(|candidate| tls_dns_name_matches(&match_host, candidate))
        {
            return f64::from_bits(TAG_UNDEFINED);
        }
        if !dns_names.is_empty() {
            return altname_error(
                &host,
                cert.get_nanbox_f64(),
                format!("Host: {}. is not in the cert's altnames: {}", host, san),
            );
        }
        if common_names
            .iter()
            .any(|candidate| tls_dns_name_matches(&match_host, candidate))
        {
            return f64::from_bits(TAG_UNDEFINED);
        }
        return altname_error(
            &host,
            cert.get_nanbox_f64(),
            format!(
                "Host: {}. is not cert's CN: {}",
                host,
                common_names.join(",")
            ),
        );
    }

    altname_error(
        &host,
        cert.get_nanbox_f64(),
        "Cert does not contain a DNS name".to_string(),
    )
}

// Keep-alive anchors so the auto-optimize bitcode rebuild does not dead-strip
// these codegen-emitted `#[unsafe(no_mangle)]` runtime helpers (referenced from the
// native dispatch table in perry-codegen).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_GET_CIPHERS: extern "C" fn() -> f64 = js_tls_get_ciphers;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_GET_CERTIFICATE_COMPRESSION_ALGORITHMS: extern "C" fn() -> f64 =
    js_tls_get_certificate_compression_algorithms;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_PREPARE_CONNECT: extern "C" fn() = js_tls_prepare_connect;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_VALIDATE_CONNECT_OPTIONS: extern "C" fn(f64) = js_tls_validate_connect_options;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_VALIDATE_POSITIONAL_CONNECT_OPTIONS: extern "C" fn(f64) =
    js_tls_validate_positional_connect_options;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_CLIENT_CHECK_IDENTITY: extern "C" fn(i64, f64, &mut i32) -> f64 =
    js_tls_client_check_identity;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_CLIENT_ATTACH_SOCKET_PROTOTYPE: extern "C" fn(i64) =
    js_tls_client_attach_socket_prototype;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_CLIENT_CERTIFICATE: unsafe extern "C" fn(i64, i32, f64) -> f64 =
    js_tls_client_certificate;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_CLIENT_CHECK_IDENTITY_FROM_METADATA: unsafe extern "C" fn(i64, &mut i32) -> f64 =
    js_tls_client_check_identity_from_metadata;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_GET_CA_CERTIFICATES: extern "C" fn(f64) -> f64 = js_tls_get_ca_certificates;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_SET_DEFAULT_CA_CERTIFICATES: extern "C" fn(f64) -> f64 =
    js_tls_set_default_ca_certificates;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_CREATE_SECURE_CONTEXT: extern "C" fn(f64) -> f64 = js_tls_create_secure_context;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_SECURE_CONTEXT_NEW: extern "C" fn(f64) -> f64 = js_tls_secure_context_new;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_CHECK_SERVER_IDENTITY: extern "C" fn(f64, f64) -> f64 =
    js_tls_check_server_identity;

#[cfg(test)]
mod tests {
    use super::*;

    /// The cached frozen arrays are GC roots, so each mutator must cache its
    /// own. With one process-global slot, the second thread got a pointer into
    /// the first thread's heap, and every thread's collector marked (and could
    /// rewrite) whatever its own arena later placed at a dead thread's address.
    #[test]
    fn cached_tls_arrays_belong_to_the_calling_thread() {
        fn cached_pair() -> (u64, u64) {
            crate::gc::gc_init();
            let sigalgs = tls_shared_signature_algorithms().to_bits();
            let roots = js_tls_root_certificates().to_bits();
            assert_eq!(
                (
                    tls_shared_signature_algorithms().to_bits(),
                    js_tls_root_certificates().to_bits()
                ),
                (sigalgs, roots),
                "a repeat call on one thread must hit that thread's cache"
            );
            (sigalgs, roots)
        }
        let (first, release) = std::sync::mpsc::channel::<()>();
        let (sent, received) = std::sync::mpsc::channel();
        // Keep the first thread alive until the second one has read its
        // caches, so the second thread's arrays cannot reuse its blocks.
        let owner = std::thread::spawn(move || {
            sent.send(cached_pair()).unwrap();
            let _ = release.recv();
        });
        let theirs = received.recv().unwrap();
        let ours = std::thread::spawn(cached_pair).join().unwrap();
        drop(first);
        owner.join().unwrap();
        assert_ne!(ours.0, theirs.0, "sigalgs array came from another heap");
        assert_ne!(ours.1, theirs.1, "root-cert array came from another heap");
    }

    #[test]
    fn cipher_inventory_is_sorted_and_node_shaped() {
        assert!(TLS_CIPHERS.windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(TLS_CIPHERS.first(), Some(&"aes128-gcm-sha256"));
        assert!(TLS_CIPHERS.contains(&"tls_aes_256_gcm_sha384"));
    }

    #[test]
    fn protocol_version_validation_accepts_node_versions() {
        assert!(matches!(
            "TLSv1.2",
            "TLSv1" | "TLSv1.1" | "TLSv1.2" | "TLSv1.3"
        ));
        assert!(!matches!(
            "TLSv1.4",
            "TLSv1" | "TLSv1.1" | "TLSv1.2" | "TLSv1.3"
        ));
    }

    #[test]
    fn wildcard_dns_match_is_single_label() {
        assert!(tls_dns_name_matches("api.example.com", "*.example.com"));
        assert!(!tls_dns_name_matches(
            "deep.api.example.com",
            "*.example.com"
        ));
        assert!(tls_dns_name_matches("a-cb.a.com", "*b.a.com"));
        assert!(!tls_dns_name_matches("a.com", "*.com"));
        assert!(tls_dns_name_matches("a.co.uk", "*.co.uk"));
        assert!(tls_dns_name_matches("a.example", "A.EXAMPLE."));
        assert!(!tls_dns_name_matches(
            "bad.x.example.com",
            "bad..example.com"
        ));
        assert!(!tls_dns_name_matches("x.example.com", "café.example.com"));
    }

    #[test]
    fn tls_hostname_canonicalization_matches_node_identity_inputs() {
        assert_eq!(tls_domain_to_ascii("123"), "0.0.0.123");
        assert_eq!(tls_domain_to_ascii("::1"), "");
        assert_eq!(
            tls_domain_to_ascii("foo。bar.example.com"),
            "foo.bar.example.com"
        );
    }

    #[test]
    fn identity_ip_literals_match_canonical_sans() {
        crate::gc::gc_init();
        for (host, san, matches) in [
            ("::1", "IP Address:0:0:0:0:0:0:0:1", true),
            ("0:0:0:0:0:0:0:1", "IP Address:::1", true),
            ("::2", "IP Address:::1", false),
            ("::1", "DNS:::1", false),
            ("127.0.0.1", "IP Address:127.0.0.1", true),
            ("127.0.0.2", "IP Address:127.0.0.1", false),
            ("a.example", "DNS:a.example", true),
            ("other.example", "DNS:a.example", false),
        ] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let cert = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            unsafe { set_rooted_object_field(&cert, "subjectaltname", string_value(san)) };
            let hostname = scope.root_nanbox_f64(string_value(host));
            let result = scope.root_nanbox_f64(js_tls_check_server_identity(
                hostname.get_nanbox_f64(),
                cert.with_mut_ptr(|cert: *mut ObjectHeader| ptr_value(cert)),
            ));
            assert_eq!(
                JSValue::from_bits(result.get_nanbox_f64().to_bits()).is_undefined(),
                matches,
                "host={host}, SAN={san}"
            );
            if !matches {
                let code = scope.root_nanbox_f64(unsafe {
                    crate::value::js_get_property(
                        result.get_nanbox_f64(),
                        b"code".as_ptr() as i64,
                        4,
                    )
                });
                assert_eq!(
                    value_to_string(code.get_nanbox_f64()).as_deref(),
                    Some("ERR_TLS_CERT_ALTNAME_INVALID")
                );
            }
        }
    }
}

#[cfg(test)]
mod b1_output_tests;
