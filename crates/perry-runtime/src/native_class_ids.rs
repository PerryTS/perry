//! The class ids of runtime classes whose instances are ORDINARY objects
//! (#340/#341) — one place that says which id belongs to which family.
//!
//! Honest tags gives every native-backed value a `GC_TYPE_OBJECT` carrying a
//! family class id, and those ids were being minted family by family as bare
//! constants in the family's own module. There is no central allocator for
//! class ids in the tree, per-module class-id collisions are a known open
//! problem (#10824: a class id must also never alias a live `ShapeId`), and
//! the worker-transfer guard had grown into a range spelled
//! `TEXT_ENCODER_CLASS_ID..=IMMEDIATE_CLASS_ID` **inside `text.rs`** — a check
//! about every family, living in one family's file, widened by hand each time
//! a family landed.
//!
//! This module owns the `0xFFFF_24xx` web-builtin block instead. A family
//! declares its own alias from here (so its call sites are unchanged), the
//! range is closed by construction, and the const assertions below fail the
//! build rather than a test if two families ever name one id or if an id
//! wanders into the `ShapeId` window.
//!
//! **Allocating an id: take the next value, add it to `ALL` and to the
//! `is_native_backed_class_id` range if the family owns native state.** Do not
//! reuse a retired id: a stale compiled artifact naming it would brand the
//! wrong family.

/// Web-builtin block start. `ShapeId`s live in `[0x8000_0000, 0xC000_0000)`
/// (`object/shapes.rs`), so this block is far above them; the assertion at the
/// bottom of the file pins that rather than trusting the comment (#10824).
pub(crate) const WEB_BUILTIN_BLOCK_START: u32 = 0xFFFF_2401;

// --- Pre-existing, declared elsewhere and aliased here so the block is one
// --- list. These six are ordinary objects already, but their state is own
// --- fields rather than prototype accessors (#10823-shaped), so they are not
// --- yet `is_native_backed_class_id`.
pub(crate) const ABORT_CONTROLLER: u32 = 0xFFFF_2401;
pub(crate) const ABORT_SIGNAL: u32 = 0xFFFF_2402;
pub(crate) const EVENT: u32 = 0xFFFF_2403;
pub(crate) const CUSTOM_EVENT: u32 = 0xFFFF_2404;
pub(crate) const DOM_EXCEPTION: u32 = 0xFFFF_2405;
pub(crate) const EVENT_TARGET: u32 = 0xFFFF_2406;

// --- Migrated families. Each carries native state in `ObjectMeta.native_state`
// --- and is therefore refused by the worker-transfer guard.
pub(crate) const TEXT_ENCODER: u32 = 0xFFFF_2407;
pub(crate) const TEXT_DECODER: u32 = 0xFFFF_2408;
pub(crate) const TIMEOUT: u32 = 0xFFFF_2409;
pub(crate) const IMMEDIATE: u32 = 0xFFFF_240A;
pub(crate) const TUI_WIDGET: u32 = 0xFFFF_240B;
pub(crate) const TUI_STATE: u32 = 0xFFFF_240C;
pub(crate) const TUI_REF_BOX: u32 = 0xFFFF_240D;
pub(crate) const TUI_APP: u32 = 0xFFFF_240E;
pub(crate) const TUI_STDOUT: u32 = 0xFFFF_240F;
pub(crate) const TUI_FOCUS_MANAGER: u32 = 0xFFFF_2410;
pub(crate) const ASYNC_HOOK: u32 = 0xFFFF_2411;

// --- Native-payload families (#11919 P0, `native_payload.rs`): an ordinary
// --- object whose `native_state` word is a traced payload cell. Public so the
// --- crate that implements a family (perry-stdlib) can name its own id.
pub const CRYPTO_HASH: u32 = 0xFFFF_2412;
pub const CRYPTO_HMAC: u32 = 0xFFFF_2413;
pub const CRYPTO_CIPHERIV: u32 = 0xFFFF_2414;
pub const CRYPTO_DECIPHERIV: u32 = 0xFFFF_2415;
pub const DOMAIN: u32 = 0xFFFF_2416;
// node:sqlite (#11919): DatabaseSync, StatementSync, StatementSyncIterator,
// SQLTagStore, Session and the `db.limits` object.
pub const SQLITE_DATABASE_SYNC: u32 = 0xFFFF_2417;
pub const SQLITE_STATEMENT_SYNC: u32 = 0xFFFF_2418;
pub const SQLITE_STATEMENT_ITERATOR: u32 = 0xFFFF_2419;
pub const SQLITE_TAG_STORE: u32 = 0xFFFF_241A;
pub const SQLITE_SESSION: u32 = 0xFFFF_241B;
pub const SQLITE_LIMITS: u32 = 0xFFFF_241C;
pub use perry_abi::native_class_ids::*;
pub(crate) const COMPONENT_HTTP_SERVER: u32 = 0xFFFF_2432;
pub(crate) const COMPONENT_HTTP_OPERATION: u32 = 0xFFFF_2433;
pub(crate) const COMPONENT_CALL_OPERATION: u32 = 0xFFFF_2434;
pub(crate) const COMPONENT_GUEST_FRAME: u32 = 0xFFFF_2435;
pub(crate) const COMPONENT_DRIVER_PUMP: u32 = 0xFFFF_2436;

// Web Streams as ordinary GC objects (design 2026-11-25, P2a): the readable
// family. Every member is refused by the worker transfer guard.
pub const WEB_READABLE_STREAM: u32 = 0xFFFF_2438;
pub const WEB_RS_DEFAULT_CONTROLLER: u32 = 0xFFFF_2439;
pub const WEB_RS_BYTE_CONTROLLER: u32 = 0xFFFF_243A;
pub const WEB_RS_BYOB_REQUEST: u32 = 0xFFFF_243B;
pub const WEB_RS_DEFAULT_READER: u32 = 0xFFFF_243C;
pub const WEB_RS_BYOB_READER: u32 = 0xFFFF_243D;
/// `crypto.createMac`'s `Mac`, the third digest family beside Hash / Hmac.
pub const CRYPTO_MAC: u32 = 0xFFFF_243E;
/// An object of the page a `--target web-runtime` program holds (`web_ffi.rs`).
pub(crate) const PAGE_OBJECT: u32 = 0xFFFF_2440;
pub const BS3_DATABASE: u32 = 0xFFFF_2441;
pub const BS3_CORE: u32 = 0xFFFF_2442;
pub const BS3_STATEMENT: u32 = 0xFFFF_2443;
pub const BS3_STATEMENT_ITERATOR: u32 = 0xFFFF_2444;
/// `node:crypto`'s `KeyObject`s (`key_object.rs`) and Web Crypto's `CryptoKey`
/// (`crypto_key.rs`).
pub const CRYPTO_PUBLIC_KEY: u32 = 0xFFFF_2445;
pub const CRYPTO_PRIVATE_KEY: u32 = 0xFFFF_2446;
pub const CRYPTO_SECRET_KEY: u32 = 0xFFFF_2447;
pub const CRYPTO_KEY: u32 = 0xFFFF_2448;

/// #10926: `AsyncResource` is native-backed too, but keeps its LEGACY
/// `0xFFFF_0079`, which `instanceof` and `class_registry::parent_static`
/// already bake into emitted code -- moving a live class id is #10824's hazard
/// for no gain, so the range gets a legacy companion instead of a renumbering.
/// `Headers` (`instanceof Headers`, `BuiltinInstanceIdentity::Class`): an
/// ordinary object whose payload slot owns its header list (perry-stdlib
/// `fetch/headers.rs`). The builtin id that always named the interface;
/// outside the block, so it is not in `ALL`, and a worker transfer rejects
/// it through its payload cell (`thread/clone_write.rs`).
pub const HEADERS: u32 = 0xFFFF_002A;

/// Outside the block, so it is not in `ALL`.
pub(crate) const ASYNC_RESOURCE_LEGACY: u32 = 0xFFFF_0079;
pub const ASYNC_LOCAL_STORAGE_LEGACY: u32 = 0xFFFF_0078;

// The classic streams of `node:stream`, which emitted code names as the parent
// of `class X extends Readable` (perry-codegen `expr/instance_misc1.rs`).
pub(crate) const STREAM_CLASS_ID: u32 = 0xFFFF_0070;
pub(crate) const STREAM_READABLE_CLASS_ID: u32 = 0xFFFF_0071;
pub(crate) const STREAM_WRITABLE_CLASS_ID: u32 = 0xFFFF_0072;
pub(crate) const STREAM_DUPLEX_CLASS_ID: u32 = 0xFFFF_0073;
pub(crate) const STREAM_TRANSFORM_CLASS_ID: u32 = 0xFFFF_0074;
pub(crate) const STREAM_PASS_THROUGH_CLASS_ID: u32 = 0xFFFF_0075;

/// The first id in the native-state range and the last one, inclusive. Every
/// family between them carries a `native_state` word the far side of a
/// `postMessage` could not reconstruct.
const NATIVE_BACKED_FIRST: u32 = ABORT_CONTROLLER;
pub(crate) const NATIVE_BACKED_LAST: u32 = CRYPTO_KEY;

/// Class ids whose instances are ordinary objects carrying native state that
/// cannot cross a thread boundary (#340/#341).
///
/// A contiguous range, so a family joins it by taking the next id rather than
/// by editing the transfer path. `thread.rs` calls this in its
/// `GC_TYPE_OBJECT` arm: an ordinary object no longer hits the "kinds 13-16
/// are native handles" rejection, so without this a `postMessage`d handle
/// would arrive as a plain `{}` with no native state instead of the named
/// `TypeError` #6185 made these surface.
pub(crate) fn is_native_backed_class_id(class_id: u32) -> bool {
    (NATIVE_BACKED_FIRST..=NATIVE_BACKED_LAST).contains(&class_id)
        || matches!(class_id, ASYNC_LOCAL_STORAGE_LEGACY | ASYNC_RESOURCE_LEGACY)
}

/// The first native-PAYLOAD family (`native_payload.rs`). Payload families
/// take ids after every other family, so they are the tail of the
/// native-backed range: `NATIVE_PAYLOAD_FIRST..=NATIVE_BACKED_LAST`.
const NATIVE_PAYLOAD_FIRST: u32 = CRYPTO_HASH;

/// Is `class_id` a native-payload family (an ordinary object whose
/// `native_state` is a traced payload cell)? One range compare.
#[inline(always)]
pub(crate) fn is_native_payload_class_id(class_id: u32) -> bool {
    class_id == ASYNC_HOOK
        || matches!(class_id, ASYNC_LOCAL_STORAGE_LEGACY | ASYNC_RESOURCE_LEGACY)
        || (NATIVE_PAYLOAD_FIRST..=NATIVE_BACKED_LAST).contains(&class_id)
}

/// May the native row of `http` or `net` that `key` (a STRING-tagged property
/// atom) names take a call of it on `value`? The value is a registry id, or a
/// request, a response or a socket on which no own property and no prototype in
/// front of the class's own defines the name.
///
/// # Safety
/// `value` is a live value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_native_transport_is_own(value: f64, key: u64) -> i32 {
    use crate::object::layout_probe::native_row;
    use crate::object::runtime_layouts as rl;
    if crate::value::JSValue::from_bits(value.to_bits()).is_handle() {
        return 1;
    }
    let own = if native_row::class_id(value) == NET_SOCKET {
        socket_member_is_native(value, key)
    } else {
        native_row::reaches_native(value, key, |proto| {
            matches!(
                native_row::birth_layout(proto),
                rl::INCOMING_MESSAGE_PROTOTYPE::WORD | rl::SERVER_RESPONSE_PROTOTYPE::WORD
            )
        }) || (crate::native_payload::attached_family_class_id(value) == Some(NET_SOCKET)
            && socket_member_is_native(value, key))
    };
    own.into()
}

/// Is the member `key` of the socket `value` the runtime's? The TLS rows also
/// answer names a socket does not have, so an absent one is.
///
/// # Safety
/// As [`js_native_transport_is_own`].
unsafe fn socket_member_is_native(value: f64, key: u64) -> bool {
    use crate::object::layout_probe::native_row;
    let family = crate::native_payload::adopted_prototype(NET_SOCKET).cast_const();
    let holder = if native_row::reaches_native(value, key, |proto| proto == family) {
        crate::value::js_nanbox_pointer(family as i64)
    } else {
        value
    };
    let member = crate::value::JSValue::from_bits(native_row::member_value(holder, key).to_bits());
    if !member.is_pointer() {
        return true;
    }
    let closure = member.as_pointer::<crate::closure::ClosureHeader>();
    crate::closure::is_closure_ptr(closure as usize)
        && crate::closure::closure_info(closure)
            .is_some_and(|info| info.flags & crate::closure::FN_BUILTIN != 0)
}
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_TRANSPORT_IS_OWN: unsafe extern "C" fn(f64, u64) -> i32 = js_native_transport_is_own;

/// Every id this module hands out, newest last. Used by the assertions below
/// and by the uniqueness test.
const ALL: &[u32] = &[
    ABORT_CONTROLLER,
    ABORT_SIGNAL,
    EVENT,
    CUSTOM_EVENT,
    DOM_EXCEPTION,
    EVENT_TARGET,
    TEXT_ENCODER,
    TEXT_DECODER,
    TIMEOUT,
    IMMEDIATE,
    TUI_WIDGET,
    TUI_STATE,
    TUI_REF_BOX,
    TUI_APP,
    TUI_STDOUT,
    TUI_FOCUS_MANAGER,
    ASYNC_HOOK,
    CRYPTO_HASH,
    CRYPTO_HMAC,
    CRYPTO_CIPHERIV,
    CRYPTO_DECIPHERIV,
    DOMAIN,
    SQLITE_DATABASE_SYNC,
    SQLITE_STATEMENT_SYNC,
    SQLITE_STATEMENT_ITERATOR,
    SQLITE_TAG_STORE,
    SQLITE_SESSION,
    SQLITE_LIMITS,
    GZIP,
    GUNZIP,
    DEFLATE,
    INFLATE,
    DEFLATE_RAW,
    INFLATE_RAW,
    UNZIP,
    BROTLI_COMPRESS,
    BROTLI_DECOMPRESS,
    ZSTD_COMPRESS,
    ZSTD_DECOMPRESS,
    ZLIB_BASE,
    HTTP_SERVER_RESPONSE,
    NET_BLOCK_LIST,
    NET_SOCKET_ADDRESS,
    NET_SOCKET,
    NET_SERVER,
    HTTP_PARSER,
    WS_CODEC,
    HTTP2_CODEC,
    HTTP_CLIENT_PARSER,
    COMPONENT_HTTP_SERVER,
    COMPONENT_HTTP_OPERATION,
    COMPONENT_CALL_OPERATION,
    COMPONENT_GUEST_FRAME,
    COMPONENT_DRIVER_PUMP,
    HTTP_SERVER_INCOMING_MESSAGE,
    WEB_READABLE_STREAM,
    WEB_RS_DEFAULT_CONTROLLER,
    WEB_RS_BYTE_CONTROLLER,
    WEB_RS_BYOB_REQUEST,
    WEB_RS_DEFAULT_READER,
    WEB_RS_BYOB_READER,
    CRYPTO_MAC,
    HTTP_SERVER_STATE,
    PAGE_OBJECT,
    BS3_DATABASE,
    BS3_CORE,
    BS3_STATEMENT,
    BS3_STATEMENT_ITERATOR,
    CRYPTO_PUBLIC_KEY,
    CRYPTO_PRIVATE_KEY,
    CRYPTO_SECRET_KEY,
    CRYPTO_KEY,
];

/// Strictly ascending ⟹ no two families share an id, and the block stays
/// dense so `is_native_backed_class_id` can remain one range compare. A
/// `const fn` loop rather than a test: a duplicated id must not be able to
/// reach a build at all, and a `debug_assert` would enforce nothing in release
/// (#10824 was a SHIPPED aliasing bug).
const fn strictly_ascending(ids: &[u32]) -> bool {
    let mut i = 1;
    while i < ids.len() {
        if ids[i - 1] >= ids[i] {
            return false;
        }
        i += 1;
    }
    true
}

const _: () = assert!(strictly_ascending(ALL), "two families claim one class id");
const _: () = assert!(ALL[0] == WEB_BUILTIN_BLOCK_START);
// A class id must never alias a live ShapeId: the shape store mints into
// `[0x8000_0000, 0xC000_0000)` and a collision would make a shape compare
// answer for a family brand.
const _: () = assert!(NATIVE_BACKED_FIRST >= 0xC000_0000);
const _: () = assert!(NATIVE_BACKED_LAST == ALL[ALL.len() - 1]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_of_the_program_leaves_the_transport_rows() {
        let _lock = crate::gc::global_side_table_test_lock();
        // SAFETY: the bytes are the text of a name.
        let atom = unsafe { crate::string::property_atom_from_bytes(b"end") };
        let key = crate::value::JSValue::string_ptr(atom.cast_mut()).bits();
        let own = |bits| unsafe { js_native_transport_is_own(f64::from_bits(bits), key) };
        assert_eq!(own(perry_abi::HANDLE_TAG | 7), 1);
        let object = crate::object::js_object_alloc(0, 0);
        for other in [
            crate::value::JSValue::object_ptr(object.cast()).bits(),
            crate::value::TAG_UNDEFINED,
            5f64.to_bits(),
        ] {
            assert_eq!(own(other), 0);
        }
    }

    /// Every family that owns a `native_state` word is inside the transfer
    /// guard's range, and the classes that do NOT own one are outside it. The
    /// second half is what a new family gets wrong: taking the next id makes
    /// it non-transferable automatically, which is right, but an id added
    /// BELOW the range would silently ship a family that deep-copies into a
    /// worker as an empty object.
    #[test]
    fn the_transfer_guard_covers_exactly_the_migrated_families() {
        for id in [
            ABORT_CONTROLLER,
            ABORT_SIGNAL,
            EVENT,
            CUSTOM_EVENT,
            DOM_EXCEPTION,
            EVENT_TARGET,
            TEXT_ENCODER,
            TEXT_DECODER,
            TIMEOUT,
            IMMEDIATE,
            TUI_WIDGET,
            TUI_STATE,
            TUI_REF_BOX,
            TUI_APP,
            TUI_STDOUT,
            TUI_FOCUS_MANAGER,
            ASYNC_HOOK,
            CRYPTO_HASH,
            CRYPTO_HMAC,
            CRYPTO_CIPHERIV,
            CRYPTO_DECIPHERIV,
            DOMAIN,
            SQLITE_DATABASE_SYNC,
            SQLITE_STATEMENT_SYNC,
            SQLITE_STATEMENT_ITERATOR,
            SQLITE_TAG_STORE,
            SQLITE_SESSION,
            SQLITE_LIMITS,
            GZIP,
            GUNZIP,
            DEFLATE,
            INFLATE,
            DEFLATE_RAW,
            INFLATE_RAW,
            UNZIP,
            BROTLI_COMPRESS,
            BROTLI_DECOMPRESS,
            ZSTD_COMPRESS,
            ZSTD_DECOMPRESS,
            ZLIB_BASE,
            HTTP_SERVER_RESPONSE,
            NET_BLOCK_LIST,
            NET_SOCKET_ADDRESS,
            NET_SOCKET,
            NET_SERVER,
            HTTP_PARSER,
            WS_CODEC,
            HTTP2_CODEC,
            HTTP_CLIENT_PARSER,
            COMPONENT_HTTP_SERVER,
            COMPONENT_HTTP_OPERATION,
            COMPONENT_CALL_OPERATION,
            COMPONENT_GUEST_FRAME,
            COMPONENT_DRIVER_PUMP,
            HTTP_SERVER_INCOMING_MESSAGE,
            WEB_READABLE_STREAM,
            WEB_RS_DEFAULT_CONTROLLER,
            WEB_RS_BYTE_CONTROLLER,
            WEB_RS_BYOB_REQUEST,
            WEB_RS_DEFAULT_READER,
            WEB_RS_BYOB_READER,
            CRYPTO_MAC,
            HTTP_SERVER_STATE,
            PAGE_OBJECT,
            BS3_DATABASE,
            BS3_CORE,
            BS3_STATEMENT,
            BS3_STATEMENT_ITERATOR,
            CRYPTO_PUBLIC_KEY,
            CRYPTO_PRIVATE_KEY,
            CRYPTO_SECRET_KEY,
            CRYPTO_KEY,
            ASYNC_LOCAL_STORAGE_LEGACY,
            ASYNC_RESOURCE_LEGACY,
        ] {
            assert!(
                is_native_backed_class_id(id),
                "{id:#x} carries native state but crosses a thread boundary"
            );
        }
        for id in [0, 1, 0x8000_0000] {
            assert!(!is_native_backed_class_id(id), "{id:#x} is not migrated");
        }
    }
}
