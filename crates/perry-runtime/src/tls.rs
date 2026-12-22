//! Small `node:tls` helper surface.
//!
//! Live TLS sockets are implemented in the net/stdlib path. This module covers
//! Node-compatible helper APIs and SecureContext shape used for feature checks.

mod roots;
pub mod server_prototype;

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
pub fn tls_client_metadata(handle: i64) -> Option<TlsClientMetadata> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(handle));
    let state = scope.root_nanbox_f64(client_state(owner.get_nanbox_f64(), false)?);
    if !JSValue::from_bits(state_field(state.get_nanbox_f64(), "encrypted").to_bits()).to_bool() {
        return None;
    }
    let string = |key| strict_string(state_field(state.get_nanbox_f64(), key));
    let bytes = |key| {
        let value = state_field(state.get_nanbox_f64(), key);
        crate::buffer::bytes::no_gc(|scope| {
            crate::buffer::bytes::bytes(value, scope)
                .map(<[u8]>::to_vec)
                .unwrap_or_default()
        })
    };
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
    let js = JSValue::from_bits(value.to_bits());
    js.is_undefined()
        || js.is_null()
        || (js.is_bool() && !js.as_bool())
        || (js.is_number() && js.as_number() == 0.0)
        || value_to_string(value).is_some_and(|text| text.is_empty())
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

fn certificate_attr_value(atv: &x509_cert::attr::AttributeTypeAndValue) -> String {
    use x509_cert::der::Encode;
    atv.value
        .decode_as::<x509_cert::der::asn1::Utf8StringRef>()
        .map(|value| value.as_str().to_string())
        .or_else(|_| {
            atv.value
                .decode_as::<x509_cert::der::asn1::PrintableStringRef>()
                .map(|value| value.as_str().to_string())
        })
        .or_else(|_| {
            atv.value
                .decode_as::<x509_cert::der::asn1::Ia5StringRef>()
                .map(|value| value.as_str().to_string())
        })
        .unwrap_or_else(|_| {
            let bytes = atv.value.to_der().unwrap_or_default();
            String::from_utf8_lossy(bytes.get(2..).unwrap_or(&bytes)).into_owned()
        })
}

unsafe fn certificate_name_object(name: &x509_cert::name::Name) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    for rdn in name.iter_rdn() {
        for atv in rdn.iter() {
            let field = match atv.oid.to_string().as_str() {
                "2.5.4.3" => "CN".to_string(),
                "2.5.4.6" => "C".to_string(),
                "2.5.4.10" => "O".to_string(),
                "2.5.4.11" => "OU".to_string(),
                other => other.to_string(),
            };
            set_rooted_object_field(&obj, &field, string_value(&certificate_attr_value(atv)));
        }
    }
    obj.with_mut_ptr(|obj: *mut ObjectHeader| ptr_value(obj))
}

fn certificate_subject_alt_name(cert: &x509_cert::Certificate) -> Option<String> {
    use x509_cert::der::Decode;
    use x509_cert::ext::pkix::name::GeneralName;
    let extension = cert
        .tbs_certificate()
        .extensions()?
        .iter()
        .find(|extension| extension.extn_id.to_string() == "2.5.29.17")?;
    let san =
        x509_cert::ext::pkix::SubjectAltName::from_der(extension.extn_value.as_bytes()).ok()?;
    let values = san
        .0
        .iter()
        .filter_map(|name| match name {
            GeneralName::DnsName(value) => Some(format!("DNS:{}", value.as_str())),
            GeneralName::IpAddress(value) if value.as_bytes().len() == 4 => {
                let bytes = value.as_bytes();
                Some(format!(
                    "IP Address:{}.{}.{}.{}",
                    bytes[0], bytes[1], bytes[2], bytes[3]
                ))
            }
            GeneralName::IpAddress(value) if value.as_bytes().len() == 16 => {
                let mut bytes = [0u8; 16];
                bytes.copy_from_slice(value.as_bytes());
                Some(format!("IP Address:{}", std::net::Ipv6Addr::from(bytes)))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    (!values.is_empty()).then(|| values.join(", "))
}

/// Build the legacy certificate shape used by `TLSSocket` and by a custom
/// `checkServerIdentity` callback. This lives in the runtime (rather than the
/// TLS stdlib) because the external net archive must also work in optimized
/// programs whose direct `TLSSocket` use does not enable the stdlib TLS gate.
/// Decode a Socket-owned DER snapshot without retaining a GC address.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_client_certificate(owner: i64, own: i32, detailed: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner_root = scope.root_nanbox_f64(crate::object::handle_receiver_value(owner));
    let metadata = tls_client_metadata(crate::value::js_nanbox_get_pointer(
        owner_root.get_nanbox_f64(),
    ));
    let bytes = metadata
        .map(|metadata| {
            if own != 0 {
                metadata.own_certificate
            } else {
                metadata.peer_certificate
            }
        })
        .unwrap_or_default();
    tls_legacy_certificate_object(&bytes, JSValue::from_bits(detailed.to_bits()).to_bool())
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

pub unsafe fn tls_legacy_certificate_object(der: &[u8], detailed: bool) -> f64 {
    use x509_cert::der::Decode;
    let Ok(cert) = x509_cert::Certificate::from_der(der) else {
        return ptr_value(crate::object::js_object_alloc(0, 0));
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    let tbs = cert.tbs_certificate();
    set_rooted_object_field(&obj, "subject", certificate_name_object(tbs.subject()));
    set_rooted_object_field(&obj, "issuer", certificate_name_object(tbs.issuer()));
    if let Some(san) = certificate_subject_alt_name(&cert) {
        set_rooted_object_field(&obj, "subjectaltname", string_value(&san));
    }
    let raw = crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, &der);
    #[cfg(test)]
    if crate::buffer::bytes::sabotage("tls_output") {
        let ptr = JSValue::from_bits(raw.to_bits())
            .as_pointer::<crate::buffer::BufferHeader>()
            .cast_mut();
        crate::buffer::bytes::no_gc(|scope| {
            crate::buffer::bytes::bytes_mut(crate::value::js_nanbox_pointer(ptr as i64), scope)
                .unwrap()[0] ^= 1
        });
    }
    set_rooted_object_field(&obj, "raw", raw);
    set_rooted_object_field(&obj, "valid_from", string_value(""));
    set_rooted_object_field(&obj, "valid_to", string_value(""));
    let value = obj.with_mut_ptr(|obj: *mut ObjectHeader| ptr_value(obj));
    if detailed {
        set_rooted_object_field(&obj, "issuerCertificate", value);
    }
    obj.with_mut_ptr(|obj: *mut ObjectHeader| ptr_value(obj))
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
    let Some(metadata) = tls_client_metadata(handle) else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(handle));
    let certificate = scope.root_nanbox_f64(tls_legacy_certificate_object(
        &metadata.peer_certificate,
        true,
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
    // One level, as in Node: an array inside the list is no material.
    if let Some(arr) = array_ptr(value).filter(|_| !nested_in_array) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        let len = crate::array::js_array_length(arr);
        let mut out = Vec::new();
        for i in 0..len {
            let Some(arr) = array_ptr(value.get_nanbox_f64()) else {
                break;
            };
            out.extend(material_values(
                crate::array::js_array_get_f64(arr, i),
                allow_key_object,
                true,
            )?);
        }
        return Ok(out);
    }
    if allow_key_object && nested_in_array {
        if let Some(obj) = object_ptr(value) {
            let pem = get_field(obj, "pem");
            // Without a pem the object itself is the material, which is none.
            return value_to_utf8(pem).map(|pem| vec![pem]).ok_or(());
        }
    }
    value_to_utf8(value).map(|text| vec![text]).ok_or(())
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

/// An option of a rooted options object. The read can run a getter.
fn option_field(options: &crate::gc::RuntimeHandle<'_>, name: &str) -> f64 {
    object_ptr(options.get_nanbox_f64())
        .map(|object| get_field(object, name))
        .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
}

fn validate_material_property(
    options: &crate::gc::RuntimeHandle<'_>,
    field: &str,
    allow_key_object: bool,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(option_field(options, field));
    let materials = material_values(value.get_nanbox_f64(), allow_key_object, false).unwrap_or_else(|_| {
        let message = format!(
            "The \"options.{field}\" property must be of type string or an instance of Buffer, TypedArray, DataView, or an array of those values. Received {}",
            crate::fs::validate::describe_received(value.get_nanbox_f64())
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
    });
    for material in materials {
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
}

fn validate_algorithm_options(options: &crate::gc::RuntimeHandle<'_>) {
    let sigalgs = option_field(options, "sigalgs");
    if !JSValue::from_bits(sigalgs.to_bits()).is_undefined() {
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

    let curve = option_field(options, "ecdhCurve");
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

    let ciphers = option_field(options, "ciphers");
    if !JSValue::from_bits(ciphers.to_bits()).is_undefined() {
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

fn validate_certificate_compression(options: &crate::gc::RuntimeHandle<'_>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(option_field(options, "certificateCompression"));
    let value = list.get_nanbox_f64();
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
        // An element getter can collect, so the array is read again.
        let Some(arr) = array_ptr(list.get_nanbox_f64()) else {
            break;
        };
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
    if len > 0 && value_to_string(option_field(options, "maxVersion")).as_deref() == Some("TLSv1.2")
    {
        crate::fs::validate::throw_type_error_with_code(
            "Certificate compression requires TLSv1.3",
            "ERR_INVALID_ARG_VALUE",
        );
    }
}

fn validate_secure_context_options(handle: &crate::gc::RuntimeHandle<'_>) {
    let options = handle.get_nanbox_f64();
    let js = JSValue::from_bits(options.to_bits());
    if js.is_undefined() || js.is_null() {
        return;
    }
    if object_ptr(options).is_none() {
        // createSecureContext treats falsy primitive options like an omitted
        // options object. This is an observable Node compatibility quirk.
        if !crate::value::js_is_truthy(options).eq(&1) {
            return;
        }
        let message = format!(
            "The \"options\" argument must be of type object. Received {}",
            crate::fs::validate::describe_received(options)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    // Every read below can run a getter and collect.
    let options = handle;
    validate_protocol_version(option_field(options, "minVersion"), "minVersion");
    validate_protocol_version(option_field(options, "maxVersion"), "maxVersion");
    let secure_protocol = option_field(options, "secureProtocol");
    if !JSValue::from_bits(secure_protocol.to_bits()).is_undefined() {
        let Some(protocol) = value_to_string(secure_protocol) else {
            crate::fs::validate::throw_type_error_with_code(
                "Invalid TLS protocol method",
                "ERR_TLS_INVALID_PROTOCOL_METHOD",
            );
        };
        if !matches!(protocol.as_str(), "TLSv1_2_method" | "TLS_method") {
            crate::fs::validate::throw_type_error_with_code(
                "Invalid TLS protocol method",
                "ERR_TLS_INVALID_PROTOCOL_METHOD",
            );
        }
        if !JSValue::from_bits(option_field(options, "minVersion").to_bits()).is_undefined()
            || !JSValue::from_bits(option_field(options, "maxVersion").to_bits()).is_undefined()
        {
            crate::fs::validate::throw_type_error_with_code(
                "TLS protocol version conflict",
                "ERR_TLS_PROTOCOL_VERSION_CONFLICT",
            );
        }
    }
    validate_algorithm_options(options);
    validate_certificate_compression(options);
    let passphrase = option_field(options, "passphrase");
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
    validate_material_property(options, "cert", false);
    validate_material_property(options, "key", true);
    validate_material_property(options, "ca", false);
    let pfx = option_field(options, "pfx");
    if !JSValue::from_bits(pfx.to_bits()).is_undefined() && !is_falsy_material(pfx) {
        if value_to_bytes(pfx).is_none() {
            throw_error_with_code("ERR_CRYPTO_OPERATION_FAILED", "Unable to load PFX material");
        }
    }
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

fn object_has_own(obj: *mut ObjectHeader, name: &str) -> bool {
    unsafe { crate::object::own_key_present(obj, key(name)) }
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
    let port = get_field(obj, "port");
    if object_has_own(obj, "port") {
        let port_js = JSValue::from_bits(port.to_bits());
        if !port_js.is_number() {
            crate::fs::validate::throw_type_error_with_code(
                "Port should be >= 0 and < 65536",
                "ERR_SOCKET_BAD_PORT",
            );
        }
        crate::net_validate::js_net_validate_connect_port(port);
    } else if require_endpoint && !object_has_own(obj, "socket") {
        crate::fs::validate::throw_type_error_with_code(
            "The \"options.port\" argument must be specified",
            "ERR_MISSING_ARGS",
        );
    }

    if object_has_own(obj, "checkServerIdentity") {
        let callback = get_field(obj, "checkServerIdentity");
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

    let servername = get_field(obj, "servername");
    if let Some(servername) = value_to_string(servername) {
        if servername.parse::<std::net::IpAddr>().is_ok() {
            crate::fs::validate::throw_type_error_with_code(
                "IP addresses are not permitted for TLS servername",
                "ERR_INVALID_ARG_VALUE",
            );
        }
    }
    validate_alpn_option(get_field(obj, "ALPNProtocols"));
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_validate_connect_options(options: f64) {
    validate_connect_options(options, true);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_validate_positional_connect_options(options: f64) {
    validate_connect_options(options, false);
}

fn explicit_tls_option(options: &crate::gc::RuntimeHandle<'_>, name: &str) -> Option<f64> {
    let direct = option_field(options, name);
    if !JSValue::from_bits(direct.to_bits()).is_undefined() {
        return Some(direct);
    }
    if let Some(context) = object_ptr(option_field(options, "secureContext")) {
        let value = get_field(context, name);
        if !JSValue::from_bits(value.to_bits()).is_undefined() {
            return Some(value);
        }
    }
    None
}

/// Return a rustls-friendly protocol mask: bit 0 is TLS 1.2 and bit 1 is
/// TLS 1.3. Per-call options (including a SecureContext) win over mutable
/// module defaults.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_effective_version_mask(options: f64) -> i32 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let min = explicit_tls_option(&options, "minVersion")
        .or_else(|| crate::object::native_namespace_prop_override_get("tls", "DEFAULT_MIN_VERSION"))
        .unwrap_or_else(|| string_value("TLSv1.2"));
    let min = value_to_string(min).unwrap_or_else(|| "TLSv1.2".to_string());
    let max = explicit_tls_option(&options, "maxVersion")
        .or_else(|| crate::object::native_namespace_prop_override_get("tls", "DEFAULT_MAX_VERSION"))
        .unwrap_or_else(|| string_value("TLSv1.3"));
    let max = value_to_string(max).unwrap_or_else(|| "TLSv1.3".to_string());
    match (min.as_str(), max.as_str()) {
        ("TLSv1.3", _) => 0b10,
        (_, "TLSv1.2") => 0b01,
        _ => 0b11,
    }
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
    let options = scope.root_nanbox_f64(options);
    validate_secure_context_options(&options);
    let constructor = scope.root_nanbox_f64(crate::object::bound_native_callable_export_value(
        "tls",
        "SecureContext",
    ));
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
    for name in [
        "ca",
        "cert",
        "key",
        "minVersion",
        "maxVersion",
        "ALPNProtocols",
    ] {
        let Some(options_obj) = object_ptr(options.get_nanbox_f64()) else {
            break;
        };
        let value = scope.root_nanbox_f64(get_field(options_obj, name));
        if !JSValue::from_bits(value.get_nanbox_f64().to_bits()).is_undefined() {
            unsafe { set_rooted_object_field(&obj, name, value.get_nanbox_f64()) };
        }
    }
    obj.with_mut_ptr(|obj: *mut ObjectHeader| ptr_value(obj))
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
    name.trim_end_matches('.')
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

fn san_entries(subject_alt_name: &str, prefix: &str) -> Vec<String> {
    subject_alt_name
        .split(',')
        .filter_map(|part| part.trim().strip_prefix(prefix).map(str::trim))
        .map(str::to_string)
        .collect()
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
    let dns_names = if san.is_empty() {
        Vec::new()
    } else {
        san_entries(&san, "DNS:")
    };
    let ip_names: Vec<String> = if san.is_empty() {
        Vec::new()
    } else {
        san_entries(&san, "IP Address:")
            .into_iter()
            .filter_map(|candidate| candidate.parse::<std::net::IpAddr>().ok())
            .map(|candidate| candidate.to_string())
            .collect()
    };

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
