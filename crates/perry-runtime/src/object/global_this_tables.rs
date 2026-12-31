//! Static `globalThis` constructor/function metadata.

use super::global_this::*;

// The native declaration keeps the same immutable constructor identity but
// accepts the full message/options call protocol. Standalone declarations keep
// their existing body and ABI when native host objects are not compiled in.
const fn error_constructor_info(
    _standalone: *const crate::closure::JsFunctionInfo,
) -> *const crate::closure::JsFunctionInfo {
    #[cfg(feature = "native-host-objects")]
    {
        super::global_this::host_error_intrinsics::call_info()
    }
    #[cfg(not(feature = "native-host-objects"))]
    {
        _standalone
    }
}

// Native String/Number/Symbol/Date/Proxy declarations keep their immutable
// constructor identity with the native call protocol; standalone builds keep
// their existing body and ABI.
const fn language_constructor_info(
    _kind: u32,
    _standalone: *const crate::closure::JsFunctionInfo,
) -> *const crate::closure::JsFunctionInfo {
    #[cfg(feature = "native-host-objects")]
    {
        match _kind {
            1 => super::global_this::host_language_intrinsics::symbol_call_info(),
            2 => super::global_this::host_language_intrinsics::date_call_info(),
            3 => super::global_this::host_language_intrinsics::number_call_info(),
            4 => super::global_this::host_string_intrinsics::call_info(),
            5 => super::global_this::host_language_intrinsics::proxy_call_info(),
            _ => panic!("Unknown native language declaration"),
        }
    }
    #[cfg(not(feature = "native-host-objects"))]
    {
        _standalone
    }
}

const fn regexp_constructor_info(
    _standalone: *const crate::closure::JsFunctionInfo,
) -> *const crate::closure::JsFunctionInfo {
    #[cfg(all(feature = "native-host-objects", feature = "regex-engine"))]
    {
        super::global_this::host_regexp_intrinsics::call_info()
    }
    #[cfg(not(all(feature = "native-host-objects", feature = "regex-engine")))]
    {
        _standalone
    }
}

const NOOP_CONSTRUCTOR_INFO: *const crate::closure::JsFunctionInfo =
    crate::fn_info!(#[realm(realm_decl! { CompressionStream, kind = constructor, provider = builtin_constructor, births = [ArrayBuffer, TransformStream, Uint8Array]; AbortController, kind = constructor, provider = builtin_constructor, births = [AbortSignal, Event], spec = {length = 0}, effects = { stores(fresh); returns(fresh(AbortController.prototype, slots = {signal: fresh(AbortSignal.prototype)})) }, emit = metadata(realm_urlpattern_metadata); AsyncDisposableStack, kind = constructor, provider = builtin_constructor, births = [Promise, SuppressedError], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); DisposableStack, kind = constructor, provider = builtin_constructor, births = [SuppressedError], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); FormData, kind = constructor, provider = builtin_constructor, births = ["%IteratorPrototype%", Array, Blob, File], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); Navigator, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); TextDecoder, kind = constructor, provider = builtin_constructor, births = [Uint8Array], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); TextDecoderStream, kind = constructor, provider = builtin_constructor, births = [TextDecoder, TransformStream, Uint8Array], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); TextEncoder, kind = constructor, provider = builtin_constructor, births = [Uint8Array], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); TextEncoderStream, kind = constructor, provider = builtin_constructor, births = [TextEncoder, TransformStream, Uint8Array], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); URLSearchParams, kind = constructor, provider = builtin_constructor, births = ["%IteratorPrototype%", Array], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); Event, kind = constructor, provider = builtin_constructor, members = { NONE = 0.0, attrs = enumerable; CAPTURING_PHASE = 1.0, attrs = enumerable; AT_TARGET = 2.0, attrs = enumerable; BUBBLING_PHASE = 3.0, attrs = enumerable; }, effects = { coerce(arg(0), ToPrimitive); reads(field(arg(1), bubbles), field(arg(1), cancelable), field(arg(1), composed)); returns(fresh(Event.prototype)) }; WebSocket, kind = constructor, provider = builtin_constructor, members = { CONNECTING = 0.0, attrs = enumerable; OPEN = 1.0, attrs = enumerable; CLOSING = 2.0, attrs = enumerable; CLOSED = 3.0, attrs = enumerable; }; URL, kind = constructor, provider = builtin_constructor, members = { canParse; parse; createObjectURL; revokeObjectURL; prototype; }, births = [URLSearchParams]; CustomEvent, kind = constructor, provider = builtin_constructor, extends = Event, effects = { coerce(arg(0), ToPrimitive); reads(field(arg(1), bubbles), field(arg(1), cancelable), field(arg(1), composed), field(arg(1), detail)); returns(fresh(CustomEvent.prototype, slots = {detail: field(arg(1), detail) | prim(null)})) }; MessageEvent, kind = constructor, provider = builtin_constructor, extends = Event, births = [Array, MessagePort]; CloseEvent, kind = constructor, provider = builtin_constructor, extends = Event; ErrorEvent, kind = constructor, provider = builtin_constructor, extends = Event, spec = {length = 2}, emit = metadata(realm_file_metadata); SuppressedError, kind = constructor, provider = builtin_constructor, extends = Error, spec = {length = 3}, emit = metadata(realm_suppressederror_metadata); AbortSignal, kind = constructor, provider = builtin_constructor, extends = EventTarget, members = { abort; timeout; any; prototype; }, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata), births = [Array, DOMException, Event, Promise]; DOMException, kind = constructor, provider = builtin_constructor, members = { INDEX_SIZE_ERR = 1.0, attrs = enumerable; DOMSTRING_SIZE_ERR = 2.0, attrs = enumerable; HIERARCHY_REQUEST_ERR = 3.0, attrs = enumerable; WRONG_DOCUMENT_ERR = 4.0, attrs = enumerable; INVALID_CHARACTER_ERR = 5.0, attrs = enumerable; NO_DATA_ALLOWED_ERR = 6.0, attrs = enumerable; NO_MODIFICATION_ALLOWED_ERR = 7.0, attrs = enumerable; NOT_FOUND_ERR = 8.0, attrs = enumerable; NOT_SUPPORTED_ERR = 9.0, attrs = enumerable; INUSE_ATTRIBUTE_ERR = 10.0, attrs = enumerable; INVALID_STATE_ERR = 11.0, attrs = enumerable; SYNTAX_ERR = 12.0, attrs = enumerable; INVALID_MODIFICATION_ERR = 13.0, attrs = enumerable; NAMESPACE_ERR = 14.0, attrs = enumerable; INVALID_ACCESS_ERR = 15.0, attrs = enumerable; VALIDATION_ERR = 16.0, attrs = enumerable; TYPE_MISMATCH_ERR = 17.0, attrs = enumerable; SECURITY_ERR = 18.0, attrs = enumerable; NETWORK_ERR = 19.0, attrs = enumerable; ABORT_ERR = 20.0, attrs = enumerable; URL_MISMATCH_ERR = 21.0, attrs = enumerable; QUOTA_EXCEEDED_ERR = 22.0, attrs = enumerable; TIMEOUT_ERR = 23.0, attrs = enumerable; INVALID_NODE_TYPE_ERR = 24.0, attrs = enumerable; DATA_CLONE_ERR = 25.0, attrs = enumerable; }, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); EventTarget, kind = constructor, provider = builtin_constructor, members = { ["@for:nodejs.event_target"] = true, attrs = writable | enumerable | configurable; }, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata), births = [Event], effects = { stores(fresh); returns(fresh(EventTarget.prototype)) }; DecompressionStream, kind = constructor, provider = builtin_constructor, births = [ArrayBuffer, TransformStream, Uint8Array]; FinalizationRegistry, kind = constructor, provider = builtin_constructor, effects = { calls(arg(0), this = prim(undefined), args = [islot(result, held)], throws = host); returns(fresh(FinalizationRegistry.prototype)) }; ReadableStream, kind = constructor, provider = builtin_constructor, members = { from, attrs = writable | enumerable | configurable; }, spec = {length = 0}, emit = metadata(realm_stream_constructor_public), births = ["%AsyncIteratorPrototype%", ArrayBuffer, Promise, Uint8Array], effects = { reads(field(arg(1), size), field(arg(1), highWaterMark), field(arg(0), type), field(arg(0), start), field(arg(0), pull), field(arg(0), cancel), field(arg(0), autoAllocateChunkSize)); coerce(field(arg(1), highWaterMark), ToPrimitive); coerce(field(arg(0), type), ToPrimitive); calls(field(arg(0), start), this = arg(0), args = [fresh(ReadableStreamDefaultController.prototype, slots = {stream: result}) | fresh(ReadableByteStreamController.prototype, slots = {stream: result, byobRequest: fresh(ReadableStreamBYOBRequest.prototype, slots = {stream: result, view: fresh(Uint8Array.prototype)})})]); calls(field(arg(0), pull), this = arg(0), args = [fresh(ReadableStreamDefaultController.prototype, slots = {stream: result}) | fresh(ReadableByteStreamController.prototype, slots = {stream: result, byobRequest: fresh(ReadableStreamBYOBRequest.prototype, slots = {stream: result, view: fresh(Uint8Array.prototype)})})]); calls(field(arg(0), cancel), this = arg(0), args = [islot(result, cancelReason)]); calls(field(arg(1), size), this = prim(undefined), args = [islot(result, queue)]); coerce(returned(3), ToPrimitive); stores(fresh); returns(fresh(ReadableStream.prototype, slots = {started: promise(returned(0)), pulled: promise(returned(1)), cancelled: promise(returned(2)), storedError: thrown(1), cancelError: thrown(2), queue: fresh(Uint8Array.prototype)})) }; ReadableStreamDefaultController, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); ReadableStreamDefaultReader, kind = constructor, provider = builtin_constructor, births = [Promise]; ReadableByteStreamController, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); ReadableStreamBYOBReader, kind = constructor, provider = builtin_constructor, births = [Promise]; ReadableStreamBYOBRequest, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); TransformStream, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_stream_constructor_public), births = [ReadableStream, WritableStream]; WritableStream, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_stream_constructor_public), births = [ArrayBuffer, Promise, Uint8Array]; WritableStreamDefaultController, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); WritableStreamDefaultWriter, kind = constructor, provider = builtin_constructor, births = [Promise]; TransformStreamDefaultController, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata); })] export crate::object::global_this::fetch_globals::global_this_builtin_noop_thunk, 1);
const TYPED_ARRAY_CONSTRUCTOR_INFO: *const crate::closure::JsFunctionInfo =
    crate::fn_info!(typed_array_constructor_call_thunk, 1; with_declared(0));
const CONSTRUCT_ONLY_INFO: *const crate::closure::JsFunctionInfo =
    crate::fn_info!(#[realm(realm_decl! { DataView, kind = constructor, provider = builtin_constructor, births = [ArrayBuffer], spec = {length = 1}, emit = metadata(realm_function_metadata); ArrayBuffer, kind = constructor, provider = builtin_constructor, members = { isView; prototype; [Symbol.species] = accessor(get = "ArrayBuffer[\"@@species\"].<get>"); }, spec = {length = 1}, emit = metadata(realm_function_metadata); SharedArrayBuffer, kind = constructor, provider = builtin_constructor, members = { [Symbol.species] = accessor(get = "SharedArrayBuffer[\"@@species\"].<get>"); }, spec = {length = 1}, emit = metadata(realm_function_metadata); Iterator, kind = constructor, provider = builtin_constructor, instance = "%IteratorPrototype%", members = { from; concat; zip; zipKeyed; }; })] export crate::object::global_this::ctor_thunks::construct_only_builtin_call_thunk, 0);
const WEBCRYPTO_CONSTRUCTOR_INFO: *const crate::closure::JsFunctionInfo =
    crate::fn_info!(#[realm(realm_decl! { Crypto, kind = constructor, provider = builtin_constructor, births = [ArrayBuffer, CryptoKey, DOMException, Promise, SubtleCrypto, Uint8Array]; CryptoKey, kind = constructor, provider = builtin_constructor; SubtleCrypto, kind = constructor, provider = builtin_constructor, members = { supports, attrs = writable | enumerable | configurable; prototype; }, births = [ArrayBuffer, CryptoKey, DOMException, Promise, Uint8Array]; })] export crate::object::global_this::ctor_thunks::webcrypto_illegal_constructor_thunk, 0);

/// A builtin's own declaration, including the CLASS identity of its instances
/// when its prototype occupies a class identity word. As with a member's
/// `JsFunctionInfo::flags`, installation consumes the declared fact; the
/// public name only labels the property that exposes the builtin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuiltinInstanceIdentity {
    Class(u32),
    Crypto,
    SubtleCrypto,
    CryptoKey,
}

#[derive(Clone, Copy)]
pub(crate) struct BuiltinConstructorDeclaration {
    pub identity: BuiltinConstructorIdentity,
    pub name: &'static str,
    pub info: &'static crate::closure::JsFunctionInfo,
    pub prototype_class: Option<u32>,
    pub prototype_serial: Option<u64>,
    pub prototype_callable: bool,
    /// A sealed runtime prototype's reserved serial (`builtin_proto::seal_runtime_prototype`),
    /// which a runtime layout descriptor names.
    pub sealed_serial: Option<u64>,
    /// The reserved serial of the prototype's holder of named properties
    /// (`%Array.prototype%`'s `ArrayHeader.named`), which its identity word
    /// names.
    pub named_serial: Option<u64>,
    pub instance_identity: Option<BuiltinInstanceIdentity>,
    /// The family is born on first observation, not at realm setup: setup
    /// allocates only the constructor (the realm's [[Intrinsics]] entry holds
    /// it, and `globalThis.<name>` binds it); `realm_intrinsic_addr`, the one
    /// materialize point, births the rest (`global_this::populate::birth_family`)
    /// the first time the intrinsic prototype is asked for. The constructor
    /// has no own property bag until then: its `length`, `name` and
    /// `prototype` are the ordinary not-yet-materialized intrinsic slots, and
    /// whatever needs the bag or the prototype births the family first.
    pub lazy: bool,
    /// The family's members are provided outside the runtime: its birth
    /// calls the registered provider hook (`external_family.rs`). Always `lazy`.
    pub external: bool,
    /// The constructor has no own `prototype` and the family no instance
    /// prototype (ECMA-262 28.2: the Proxy constructor). The realm generator
    /// reads this field (`realm_families`), so its declaration agrees.
    pub no_prototype: bool,
    /// A `lazy` constructor's own static keys, in creation order after
    /// `length`, `name` and `prototype` (its declared static slots): while
    /// the family is unborn, presence and key listing answer them from here;
    /// reading one's value births the family, which installs it. The realm
    /// source's own-key order is the check (`lazy_family_tests`).
    pub statics: &'static [&'static str],
    /// The lock its prototype's realm row declares (DEC 250); `None`: open.
    pub lock: Option<perry_abi::lock::PrototypeLock>,
    /// Population flags derived at compile time; they do not change realm facts.
    pub phase_b: bool,
    pub realm_seals_prototype: bool,
    pub realm_seals_namespace: bool,
}

/// The abstract %TypedArray% constructor of a native realm (never a global).
#[cfg(feature = "native-host-objects")]
const INTERNAL_TYPED_ARRAY_DECLARATION: BuiltinConstructorDeclaration =
    BuiltinConstructorDeclaration {
        identity: BuiltinConstructorIdentity::TypedArray,
        name: "TypedArray",
        info: unsafe { &*super::global_this::host_binary_intrinsics::abstract_call_info() },
        prototype_class: None,
        prototype_serial: None,
        prototype_callable: false,
        sealed_serial: None,
        named_serial: None,
        instance_identity: None,
        lazy: false,
        external: false,
        no_prototype: false,
        statics: &[],
        lock: None,
        phase_b: false,
        realm_seals_prototype: false,
        realm_seals_namespace: false,
    };

macro_rules! builtin_constructors {
    ($($name:ident => $info:expr_2021 $(; class $class:expr_2021)? $(; serial $serial:expr_2021)? $(; sealed $sealed:expr_2021)? $(; instance $instance:expr_2021)? $(; prototype_callable $callable:expr_2021)? $(; named_serial $named:expr_2021)? $(; lazy $lazy:expr_2021)? $(; external $external:expr_2021)? $(; no_prototype $no_proto:expr_2021)?),* $(,)?) => {
        /// Immutable [[Construct]] identity in bits 23..29 of the function header.
        /// Zero belongs to every ordinary, wrapper and bound function.
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum BuiltinConstructorIdentity {
            None = 0, $($name,)*
            #[cfg(feature = "native-host-wasm")]
            WasmModule = 112,
            #[cfg(feature = "native-host-wasm")]
            WasmInstance = 113,
            #[cfg(feature = "native-host-wasm")]
            WasmMemory = 114,
            #[cfg(feature = "native-host-wasm")]
            WasmTable = 115,
            #[cfg(feature = "native-host-wasm")]
            WasmGlobal = 116,
            #[cfg(feature = "native-host-wasm")]
            WasmCompileError = 117,
            #[cfg(feature = "native-host-wasm")]
            WasmLinkError = 118,
            #[cfg(feature = "native-host-wasm")]
            WasmRuntimeError = 119,
            // Internal %TypedArray% of a native realm: a birth fact without a
            // global property; it shifts no public constructor identity.
            #[cfg(feature = "native-host-objects")]
            TypedArray = 127,
        }
        impl BuiltinConstructorIdentity {
            #[inline(always)]
            pub(crate) fn from_header(word: u32) -> Option<Self> {
                let id = (word & crate::codegen_abi::CLOSURE_CONSTRUCT_MASK)
                    >> crate::codegen_abi::CLOSURE_CONSTRUCT_SHIFT;
                if id == 0 { return None; }
                #[cfg(feature = "native-host-objects")]
                if id == Self::TypedArray as u32 { return Some(Self::TypedArray); }
                #[cfg(feature = "native-host-wasm")]
                if let Some(identity) = crate::native_wasm_v2::constructor_facts::identity_from_id(id) {
                    return Some(identity);
                }
                // Every discriminant in this range is declared by this macro.
                assert!(id <= GLOBAL_THIS_BUILTIN_CONSTRUCTORS.len() as u32);
                Some(unsafe { std::mem::transmute::<u8, Self>(id as u8) })
            }
            #[inline(always)]
            pub(crate) fn declaration(self) -> &'static BuiltinConstructorDeclaration {
                #[cfg(feature = "native-host-objects")]
                if self == Self::TypedArray { return &INTERNAL_TYPED_ARRAY_DECLARATION; }
                #[cfg(feature = "native-host-wasm")]
                if let Some(facts) = crate::native_wasm_v2::constructor_facts::declaration(self) {
                    return facts;
                }
                &GLOBAL_THIS_BUILTIN_CONSTRUCTORS[self as usize - 1]
            }
            pub(crate) fn name(self) -> &'static str { self.declaration().name }
            /// The declaration whose intrinsic is named `name` (the spec name
            /// of the realm intrinsic, never the current `globalThis` binding).
            pub(crate) fn for_name(name: &str) -> Option<Self> {
                match name { $(stringify!($name) => Some(Self::$name),)* _ => None }
            }
        }
        const _: () = assert!((BuiltinConstructorIdentity::Buffer as u32) < 128);
        const _: () = assert!(GLOBAL_THIS_BUILTIN_CONSTRUCTORS.len() < 127);
        /// Builtin declarations, in the order captured by shared constructor bodies.
        pub(crate) const GLOBAL_THIS_BUILTIN_CONSTRUCTORS: &[BuiltinConstructorDeclaration] = &[
            $(BuiltinConstructorDeclaration {
                identity: BuiltinConstructorIdentity::$name,
                name: stringify!($name),
                phase_b: super::global_this::phase_rows::in_rest(stringify!($name)),
                realm_seals_prototype: super::global_this::phase_rows::realm_seals_prototype(stringify!($name)),
                realm_seals_namespace: super::global_this::phase_rows::contains(crate::codegen_abi::BUILTIN_NAMESPACES.as_slice(), stringify!($name)),
                // SAFETY: fn_info! returns its own static immutable record.
                info: unsafe { &*$info },
                prototype_class: builtin_constructors!(@optional $($class)?),
                prototype_serial: builtin_constructors!(@optional $($serial)?),
                prototype_callable: builtin_constructors!(@callable $($callable)?),
                sealed_serial: builtin_constructors!(@optional $($sealed)?),
                named_serial: builtin_constructors!(@optional $($named)?),
                instance_identity: builtin_constructors!(@optional $($instance)?),
                lazy: builtin_constructors!(@callable $($lazy)?),
                external: builtin_constructors!(@callable $($external)?),
                no_prototype: builtin_constructors!(@callable $($no_proto)?),
                statics: super::global_this::phase_rows::constructor_statics(stringify!($name)),
                lock: super::global_this::phase_rows::prototype_lock(stringify!($name)),
            },)*
        ];
    };
    (@callable $callable:expr_2021) => { $callable };
    (@callable) => { false };
    (@optional $class:expr_2021) => { Some($class) };
    (@optional) => { None };
}

// JS built-in constructor declarations exposed on `globalThis`. Pre-populated by
// the singleton init in `js_get_global_this` so libraries that read these
// off the global (lodash's `var Array = context.Array; var arrayProto =
// Array.prototype`, the same `(globalThis as any).X` read shape) see a
// non-undefined backing object. Codegen mirrors this list in
// `perry-codegen/src/expr.rs::is_global_this_builtin_name` to decide when
// `globalThis.<Name>` should route through the singleton instead of the
// legacy `0.0` no-value placeholder.
builtin_constructors! {
    Array => ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(0xFFFF0024); named_serial crate::closure::shape::INTRINSIC_SERIAL_ARRAY_PROTOTYPE; lazy true,
    Object => crate::fn_info!(#[realm(Object, kind = constructor, provider = builtin_constructor, members = { keys; values; entries; freeze; create; seal; isSealed; isFrozen; isExtensible; preventExtensions; is; setPrototypeOf; getOwnPropertySymbols; getOwnPropertyDescriptors; defineProperties; groupBy; getPrototypeOf; getOwnPropertyNames; getOwnPropertyDescriptor; defineProperty; fromEntries; assign; hasOwn; prototype; })] export crate::object::global_this::builtin_thunks::global_this_object_thunk, 1; with_declared(1)); instance BuiltinInstanceIdentity::Class(0xFFFF0050),
    String => language_constructor_info(4, crate::fn_info!(#[realm(String, kind = constructor, provider = builtin_constructor, members = { fromCharCode; fromCodePoint; raw; prototype; }, births = ["%StringIteratorPrototype%", Array, RegExp])] export native_args crate::object::global_this::builtin_thunks::global_this_string_thunk, 1; with_declared(1))); instance BuiltinInstanceIdentity::Class(0xFFFF00D1); lazy true,
    Number => language_constructor_info(3, crate::fn_info!(#[realm(Number, kind = constructor, provider = builtin_constructor, members = { isNaN; isFinite; isInteger; isSafeInteger; parseFloat = ref(parseFloat); parseInt = ref(parseInt); NaN = NaN; POSITIVE_INFINITY = Infinity; NEGATIVE_INFINITY = -Infinity; MAX_VALUE = 1.7976931348623157e+308; MIN_VALUE = 5e-324; EPSILON = 2.220446049250313e-16; MAX_SAFE_INTEGER = 9007199254740991.0; MIN_SAFE_INTEGER = -9007199254740991.0; prototype; })] export native_args crate::object::global_this::builtin_thunks::global_this_number_thunk, 1; with_declared(1))); instance BuiltinInstanceIdentity::Class(0xFFFF00D0); lazy true,
    Boolean => crate::fn_info!(#[realm(Boolean, kind = constructor, provider = builtin_constructor)] export crate::object::global_this::builtin_thunks::global_this_boolean_thunk, 1; with_declared(1)); instance BuiltinInstanceIdentity::Class(0xFFFF00D2); lazy true,
    Function => crate::fn_info!(#[realm(Function, kind = constructor, provider = builtin_constructor, spec = {length = 1}, emit = metadata(realm_function_metadata))] export unwind_in_tests crate::object::global_this::builtin_thunks::global_this_function_call_thunk, 1; with_rest(0)); serial crate::closure::shape::INTRINSIC_SERIAL_FUNCTION; instance BuiltinInstanceIdentity::Class(0xFFFF00F0); prototype_callable true,
    RegExp => regexp_constructor_info(crate::fn_info!(#[realm(RegExp, kind = constructor, provider = builtin_constructor, members = { escape; prototype; [Symbol.species] = accessor(get = "RegExp[\"@@species\"].<get>"); }, births = [Array, String])] export crate::object::global_this::ctor_thunks::regexp_constructor_call_thunk, 2; with_declared(2))); instance BuiltinInstanceIdentity::Class(0xFFFF0021); lazy true,
    Date => language_constructor_info(2, crate::fn_info!(#[realm(Date, kind = constructor, provider = builtin_constructor, members = { now; parse; UTC; prototype; }, spec = {length = 7}, emit = metadata(realm_date_metadata))] export crate::object::global_this::fetch_globals::global_this_date_thunk, 1; with_declared(1))); instance BuiltinInstanceIdentity::Class(0xFFFF0020); lazy true,
    Error => error_constructor_info(crate::fn_info!(#[realm(Error, kind = constructor, provider = builtin_constructor, members = { captureStackTrace; isError; prepareStackTrace; stackTraceLimit = 10.0, attrs = writable | enumerable | configurable; })] export crate::object::global_this::ctor_thunks::error_constructor_call_thunk, 2; with_declared(1))); instance BuiltinInstanceIdentity::Class(crate::error::CLASS_ID_ERROR); lazy true,
    TypeError => error_constructor_info(crate::fn_info!(#[realm(TypeError, kind = constructor, provider = builtin_constructor, extends = Error)] export crate::object::global_this::ctor_thunks::type_error_constructor_call_thunk, 2; with_declared(1))); instance BuiltinInstanceIdentity::Class(crate::error::CLASS_ID_TYPE_ERROR); lazy true,
    RangeError => error_constructor_info(crate::fn_info!(#[realm(RangeError, kind = constructor, provider = builtin_constructor, extends = Error)] export crate::object::global_this::ctor_thunks::range_error_constructor_call_thunk, 2; with_declared(1))); instance BuiltinInstanceIdentity::Class(crate::error::CLASS_ID_RANGE_ERROR); lazy true,
    SyntaxError => error_constructor_info(crate::fn_info!(#[realm(SyntaxError, kind = constructor, provider = builtin_constructor, extends = Error, attrs = {prototype = writable})] export crate::object::global_this::ctor_thunks::syntax_error_constructor_call_thunk, 2; with_declared(1))); instance BuiltinInstanceIdentity::Class(crate::error::CLASS_ID_SYNTAX_ERROR); lazy true,
    ReferenceError => error_constructor_info(crate::fn_info!(#[realm(ReferenceError, kind = constructor, provider = builtin_constructor, extends = Error)] export crate::object::global_this::ctor_thunks::reference_error_constructor_call_thunk, 2; with_declared(1))); instance BuiltinInstanceIdentity::Class(crate::error::CLASS_ID_REFERENCE_ERROR); lazy true,
    EvalError => error_constructor_info(crate::fn_info!(#[realm(EvalError, kind = constructor, provider = builtin_constructor, extends = Error)] export crate::object::global_this::ctor_thunks::eval_error_constructor_call_thunk, 2; with_declared(1))); instance BuiltinInstanceIdentity::Class(crate::error::CLASS_ID_EVAL_ERROR); lazy true,
    URIError => error_constructor_info(crate::fn_info!(#[realm(URIError, kind = constructor, provider = builtin_constructor, extends = Error)] export crate::object::global_this::ctor_thunks::uri_error_constructor_call_thunk, 2; with_declared(1))); instance BuiltinInstanceIdentity::Class(crate::error::CLASS_ID_URI_ERROR); lazy true,
    AggregateError => error_constructor_info(crate::fn_info!(#[realm(AggregateError, kind = constructor, provider = builtin_constructor, extends = Error, births = [Array])] export crate::object::global_this::ctor_thunks::aggregate_error_constructor_call_thunk, 3; with_declared(2))); instance BuiltinInstanceIdentity::Class(crate::error::CLASS_ID_AGGREGATE_ERROR); lazy true,
    Symbol => language_constructor_info(1, crate::fn_info!(#[realm(Symbol, kind = constructor, provider = builtin_constructor, members = { for; keyFor; asyncIterator = Symbol.asyncIterator; hasInstance = Symbol.hasInstance; isConcatSpreadable = Symbol.isConcatSpreadable; iterator = Symbol.iterator; match = Symbol.match; matchAll = Symbol.matchAll; replace = Symbol.replace; search = Symbol.search; species = Symbol.species; split = Symbol.split; toPrimitive = Symbol.toPrimitive; toStringTag = Symbol.toStringTag; unscopables = Symbol.unscopables; dispose = Symbol.dispose; asyncDispose = Symbol.asyncDispose; prototype; }, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata))] export crate::object::global_this::builtin_thunks::global_this_symbol_thunk, 1; with_declared(1))); instance BuiltinInstanceIdentity::Class(0xFFFF00D4); lazy true,
    Promise => crate::fn_info!(#[realm(Promise, kind = constructor, provider = builtin_constructor, members = { resolve; reject; all; race; allSettled; any; withResolvers; try; prototype; [Symbol.species] = accessor(get = "Promise[\"@@species\"].<get>"); }, births = [Array])] export crate::object::global_this::ctor_thunks::promise_constructor_call_thunk, 1); instance BuiltinInstanceIdentity::Class(0xFFFF0027); lazy true,
    Map => crate::fn_info!(#[realm(Map, kind = constructor, provider = builtin_constructor, members = { groupBy; prototype; [Symbol.species] = accessor(get = "Map[\"@@species\"].<get>"); }, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata), births = ["%MapIteratorPrototype%", Array])] export crate::object::global_this::ctor_thunks::map_constructor_call_thunk, 1); instance BuiltinInstanceIdentity::Class(0xFFFF0022); lazy true,
    Set => crate::fn_info!(#[realm(Set, kind = constructor, provider = builtin_constructor, members = { [Symbol.species] = accessor(get = "Set[\"@@species\"].<get>"); }, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata), births = ["%SetIteratorPrototype%", Array])] export crate::object::global_this::ctor_thunks::set_constructor_call_thunk, 1); instance BuiltinInstanceIdentity::Class(0xFFFF0023); lazy true,
    WeakMap => crate::fn_info!(#[realm(WeakMap, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata))] export crate::object::global_this::ctor_thunks::weak_map_constructor_call_thunk, 1); class crate::weakref::CLASS_ID_WEAKMAP; instance BuiltinInstanceIdentity::Class(0xFFFF002C); lazy true,
    WeakSet => crate::fn_info!(#[realm(WeakSet, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata))] export crate::object::global_this::ctor_thunks::weak_set_constructor_call_thunk, 1); class crate::weakref::CLASS_ID_WEAKSET; instance BuiltinInstanceIdentity::Class(0xFFFF002D); lazy true,
    WeakRef => crate::fn_info!(#[realm(WeakRef, kind = constructor, provider = builtin_constructor, effects = { returns(fresh(WeakRef.prototype, slots = {target: arg(0)})) })] export crate::object::global_this::ctor_thunks::weak_ref_constructor_call_thunk, 1); class crate::weakref::CLASS_ID_WEAKREF; instance BuiltinInstanceIdentity::Class(crate::weakref::CLASS_ID_WEAKREF); lazy true,
    Proxy => language_constructor_info(5, crate::fn_info!(#[realm(Proxy, kind = constructor, provider = builtin_constructor, members = { revocable; }, spec = {length = 2}, emit = metadata(realm_file_metadata))] export crate::object::global_this::ctor_thunks::proxy_constructor_call_thunk, 1)); no_prototype true,
    BigInt => crate::fn_info!(#[realm(BigInt, kind = constructor, provider = builtin_constructor, members = { asIntN; asUintN; prototype; })] export crate::object::global_this::builtin_thunks::global_this_bigint_thunk, 1; with_declared(1)); instance BuiltinInstanceIdentity::Class(0xFFFF00D3); lazy true,
    Uint8Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_UINT8_ARRAY); lazy true,
    Int8Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_INT8_ARRAY); lazy true,
    Uint16Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_UINT16_ARRAY); lazy true,
    Int16Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_INT16_ARRAY); lazy true,
    Uint32Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_UINT32_ARRAY); lazy true,
    Int32Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_INT32_ARRAY); lazy true,
    Float16Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_FLOAT16_ARRAY); lazy true,
    Float32Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_FLOAT32_ARRAY); lazy true,
    Float64Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_FLOAT64_ARRAY); lazy true,
    Uint8ClampedArray => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_UINT8_CLAMPED_ARRAY); lazy true,
    BigInt64Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_BIGINT64_ARRAY); lazy true,
    BigUint64Array => TYPED_ARRAY_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::typedarray_hook_slots::CLASS_ID_BIGUINT64_ARRAY); lazy true,
    ArrayBuffer => CONSTRUCT_ONLY_INFO; instance BuiltinInstanceIdentity::Class(0xFFFF0025); lazy true,
    SharedArrayBuffer => CONSTRUCT_ONLY_INFO; instance BuiltinInstanceIdentity::Class(0xFFFF002E); lazy true,
    DataView => CONSTRUCT_ONLY_INFO; sealed crate::closure::shape::INTRINSIC_SERIAL_DATA_VIEW_PROTOTYPE; instance BuiltinInstanceIdentity::Class(0xFFFF002B); lazy true,
    TextEncoder => NOOP_CONSTRUCTOR_INFO; lazy true,
    TextDecoder => NOOP_CONSTRUCTOR_INFO; lazy true,
    TextEncoderStream => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::object::CLASS_ID_TEXT_ENCODER_STREAM); lazy true,
    TextDecoderStream => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::object::CLASS_ID_TEXT_DECODER_STREAM); lazy true,
    CompressionStream => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::object::CLASS_ID_COMPRESSION_STREAM); lazy true,
    DecompressionStream => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::object::CLASS_ID_DECOMPRESSION_STREAM); lazy true,
    // The three core Web Streams constructors. Perry implements them (codegen
    // lowers `new ReadableStream(…)` and `x instanceof ReadableStream`, and the
    // class has an id), but the NAMES were never registered here or in codegen's
    // globalThis-builtin list — so a bare `ReadableStream` identifier resolved to
    // nothing: `typeof ReadableStream === "undefined"` and `"ReadableStream" in
    // globalThis` was false, whereas Node exposes all three as functions.
    // Libraries feature-detect precisely that (`typeof ReadableStream !==
    // "undefined" ? … : …`) when deciding how to consume a `fetch()` body.
    // RSTREAM: the three ReadableStream families are born on first
    // observation; their members come from the program's streams install
    // (an `external` family: `external_family.rs`).
    ReadableStream => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(0xFFFF0060); lazy true; external true,
    ReadableStreamDefaultController => NOOP_CONSTRUCTOR_INFO; lazy true; external true,
    ReadableStreamDefaultReader => NOOP_CONSTRUCTOR_INFO; lazy true; external true,
    // The byte-stream families (`type: "bytes"`): same external lazy contract.
    ReadableByteStreamController => NOOP_CONSTRUCTOR_INFO; lazy true; external true,
    ReadableStreamBYOBReader => NOOP_CONSTRUCTOR_INFO; lazy true; external true,
    ReadableStreamBYOBRequest => NOOP_CONSTRUCTOR_INFO; lazy true; external true,
    // The writable and transform families: same external lazy contract (the
    // streams provider installs every member, the writer is constructible,
    // the two controllers are not).
    WritableStream => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(0xFFFF0061); lazy true; external true,
    WritableStreamDefaultController => NOOP_CONSTRUCTOR_INFO; lazy true; external true,
    WritableStreamDefaultWriter => NOOP_CONSTRUCTOR_INFO; lazy true; external true,
    TransformStream => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(0xFFFF0062); lazy true; external true,
    TransformStreamDefaultController => NOOP_CONSTRUCTOR_INFO; lazy true; external true,
    Navigator => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::navigator::NAVIGATOR_CLASS_ID); lazy true,
    URL => NOOP_CONSTRUCTOR_INFO; sealed crate::closure::shape::INTRINSIC_SERIAL_URL; instance BuiltinInstanceIdentity::Class(0xFFFF0063); lazy true,
    URLSearchParams => NOOP_CONSTRUCTOR_INFO; sealed crate::closure::shape::INTRINSIC_SERIAL_URL_SEARCH_PARAMS; lazy true,
    URLPattern => crate::fn_info!(#[realm(URLPattern, kind = constructor, provider = builtin_constructor, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata))] export crate::object::global_this::ctor_thunks::global_this_url_pattern_call_thunk, 2; with_declared(2)); lazy true,
    AbortController => NOOP_CONSTRUCTOR_INFO; lazy true,
    AbortSignal => NOOP_CONSTRUCTOR_INFO; lazy true,
    EventTarget => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::event_target::CLASS_ID_EVENT_TARGET); lazy true,
    Crypto => WEBCRYPTO_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Crypto; lazy true,
    CryptoKey => WEBCRYPTO_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::CryptoKey; lazy true,
    SubtleCrypto => WEBCRYPTO_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::SubtleCrypto; lazy true,
    Event => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::event_target::CLASS_ID_EVENT); lazy true,
    MessageEvent => NOOP_CONSTRUCTOR_INFO; lazy true,
    CloseEvent => NOOP_CONSTRUCTOR_INFO; lazy true,
    ErrorEvent => NOOP_CONSTRUCTOR_INFO; lazy true,
    CustomEvent => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::event_target::CLASS_ID_CUSTOM_EVENT); lazy true,
    DOMException => NOOP_CONSTRUCTOR_INFO; instance BuiltinInstanceIdentity::Class(crate::event_target::CLASS_ID_DOM_EXCEPTION); lazy true,
    FormData => NOOP_CONSTRUCTOR_INFO; lazy true,
    Blob => crate::fn_info!(#[realm(Blob, kind = constructor, provider = builtin_constructor, births = [ArrayBuffer, Promise, ReadableStream, Uint8Array], spec = {length = 0}, effects = { coerce(arg(0), Iterate); coerce(arg(0), ToPrimitive); coerce(elems(arg(0)), ToPrimitive); reads(arg(1)); coerce(field(arg(1), type), ToPrimitive); returns(fresh(Blob.prototype)) }, emit = metadata(realm_urlpattern_metadata))] export crate::object::global_this::fetch_globals::global_this_blob_thunk, 2; with_declared(2)); instance BuiltinInstanceIdentity::Class(0xFFFF0026); lazy true,
    File => crate::fn_info!(#[realm(File, kind = constructor, provider = builtin_constructor, extends = Blob, spec = {length = 2}, emit = metadata(realm_file_metadata))] export crate::object::global_this::fetch_globals::global_this_file_thunk, 3; with_declared(3)); instance BuiltinInstanceIdentity::Class(0xFFFF002F); lazy true,
    Headers => crate::fn_info!(#[realm(Headers, kind = constructor, provider = builtin_constructor, births = ["%IteratorPrototype%", Array], spec = {length = 0}, emit = metadata(realm_urlpattern_metadata), effects = { coerce(arg(0), OwnKeys); coerce(iterated(iterated(arg(0))), ToPrimitive); coerce(values(arg(0)), ToPrimitive); stores(fresh); returns(fresh(Headers.prototype)) })] export crate::object::global_this::fetch_globals::global_this_headers_thunk, 1; with_declared(1)); instance BuiltinInstanceIdentity::Class(0xFFFF002A); lazy true,
    Request => crate::fn_info!(#[realm(Request, kind = constructor, provider = builtin_constructor, births = [AbortSignal, ArrayBuffer, Blob, FormData, Headers, Promise, ReadableStream, URL], spec = {length = 1}, emit = metadata(realm_function_metadata), effects = { coerce(arg(0), ToPrimitive); reads(field(arg(1), method), field(arg(1), headers), field(arg(1), body), field(arg(1), referrer), field(arg(1), referrerPolicy), field(arg(1), mode), field(arg(1), credentials), field(arg(1), cache), field(arg(1), redirect), field(arg(1), integrity), field(arg(1), keepalive), field(arg(1), signal), field(arg(1), duplex), field(arg(1), priority), field(arg(1), window), field(arg(1), dispatcher)); coerce(field(arg(1), method), ToPrimitive); coerce(field(arg(1), referrer), ToPrimitive); coerce(field(arg(1), referrerPolicy), ToPrimitive); coerce(field(arg(1), mode), ToPrimitive); coerce(field(arg(1), credentials), ToPrimitive); coerce(field(arg(1), cache), ToPrimitive); coerce(field(arg(1), redirect), ToPrimitive); coerce(field(arg(1), integrity), ToPrimitive); coerce(field(arg(1), duplex), ToPrimitive); coerce(field(arg(1), priority), ToPrimitive); coerce(field(arg(1), headers), OwnKeys); coerce(iterated(iterated(field(arg(1), headers))), ToPrimitive); coerce(values(field(arg(1), headers)), ToPrimitive); coerce(field(arg(1), body), ToPrimitive); coerce(field(arg(1), body), AsyncIterate); stores(fresh); returns(fresh(Request.prototype, slots = {signal: field(arg(1), signal) | islot(arg(0), signal) | fresh(AbortSignal.prototype), bodyError: islot(field(arg(1), body), storedError)})) })] export crate::object::global_this::fetch_globals::global_this_request_thunk, 2; with_declared(2)); instance BuiltinInstanceIdentity::Class(0xFFFF0029); lazy true,
    Response => crate::fn_info!(#[realm(Response, kind = constructor, provider = builtin_constructor, members = { error; json; redirect; prototype; }, spec = {length = 0}, emit = metadata(realm_urlpattern_metadata), births = [ArrayBuffer, Blob, FormData, Headers, Promise, ReadableStream], effects = { reads(field(arg(1), status), field(arg(1), statusText), field(arg(1), headers)); coerce(field(arg(1), status), ToPrimitive); coerce(field(arg(1), statusText), ToPrimitive); coerce(field(arg(1), headers), OwnKeys); coerce(iterated(iterated(field(arg(1), headers))), ToPrimitive); coerce(values(field(arg(1), headers)), ToPrimitive); reads(field(arg(0), locked)); coerce(arg(0), ToPrimitive); coerce(arg(0), AsyncIterate); stores(fresh); returns(fresh(Response.prototype, slots = {body: arg(0), bodyError: islot(arg(0), storedError)})) })] export crate::object::global_this::fetch_globals::global_this_response_thunk, 2; with_declared(2)); instance BuiltinInstanceIdentity::Class(0xFFFF0028); lazy true,
    MessageChannel => crate::fn_info!(#[realm(MessageChannel, kind = constructor, provider = builtin_constructor, births = [MessagePort], effects = { stores(fresh); returns(fresh(MessageChannel.prototype, fields = {port1: fresh(MessagePort.prototype), port2: fresh(MessagePort.prototype)})) })] export crate::messaging_hook_slots::js_message_channel_constructor_call_error, 0; with_declared(0)); lazy true,
    MessagePort => crate::fn_info!(#[realm(MessagePort, kind = constructor, provider = builtin_constructor, extends = EventTarget)] export crate::messaging_hook_slots::js_message_port_constructor_call_error, 0; with_declared(0)); lazy true,
    BroadcastChannel => crate::fn_info!(#[realm(BroadcastChannel, kind = constructor, provider = builtin_constructor, extends = EventTarget)] export crate::messaging_hook_slots::js_broadcast_channel_constructor_call_error, 1; with_declared(1)); lazy true,
    Storage => crate::fn_info!(#[realm(Storage, kind = constructor, provider = builtin_constructor)] export crate::web_storage::storage_constructor_illegal, 0; with_declared(0)); lazy true,
    WebSocket => NOOP_CONSTRUCTOR_INFO; lazy true,
    FinalizationRegistry => NOOP_CONSTRUCTOR_INFO; class crate::weakref::CLASS_ID_FINALIZATION_REGISTRY; instance BuiltinInstanceIdentity::Class(crate::weakref::CLASS_ID_FINALIZATION_REGISTRY); lazy true,
    // #2875: TC39 explicit-resource-management globals. Backed by the
    // no-op constructor thunk so `typeof DisposableStack === "function"`;
    // real `new DisposableStack()` / `new SuppressedError(...)` flow through
    // codegen's `lower_builtin_new` to the dedicated runtime ctors.
    DisposableStack => NOOP_CONSTRUCTOR_INFO; lazy true,
    AsyncDisposableStack => NOOP_CONSTRUCTOR_INFO; lazy true,
    SuppressedError => NOOP_CONSTRUCTOR_INFO; lazy true,
    // Abstract: `prototype` is the realm's %IteratorPrototype% (`iterator_ctor`).
    Iterator => CONSTRUCT_ONLY_INFO; lazy true,
    Buffer => NOOP_CONSTRUCTOR_INFO,
}

/// Is `name` one of the built-in CONSTRUCTORS installed on `globalThis`?
///
pub(crate) fn is_global_this_builtin_constructor_name(name: &str) -> bool {
    GLOBAL_THIS_BUILTIN_CONSTRUCTORS
        .iter()
        .any(|decl| decl.name == name)
}

/// #3655: spec `length` (declared-parameter count) for each built-in
/// constructor, so `Ctor.length` reads the right arity through the runtime
/// value path (`const C = DataView; C.length === 1`) and
/// `Object.getOwnPropertyDescriptor(Ctor, 'length').value` matches Node. The
/// HIR also folds bare `Ctor.length` constants (`analysis::builtin_constructor_length`);
/// these are the runtime fallback for rebound / passed-as-value constructors.
/// Values verified against `node --experimental-strip-types`. Unlisted names
/// fall through to the closure arity registry (0).
#[rustfmt::skip] pub(crate) fn builtin_constructor_spec_length(name: &str) -> Option<u32> {
    let len = match name {
        "Symbol"
        | "Map"
        | "Set"
        | "WeakMap"
        | "WeakSet"
        | "TextEncoder"
        | "TextDecoder"
        | "TextEncoderStream"
        | "TextDecoderStream"
        | "URLSearchParams"
        | "URLPattern"
        | "AbortController"
        | "AbortSignal"
        | "EventTarget"
        | "DOMException"
        | "FormData"
        | "Blob"
        | "Headers"
        | "Response"
        | "MessageChannel"
        | "MessagePort"
        | "Storage"
        | "Navigator"
        | "ReadableStreamDefaultController"
        | "ReadableByteStreamController"
        | "ReadableStreamBYOBRequest"
        | "WritableStreamDefaultController"
        | "TransformStreamDefaultController"
        | "DisposableStack"
        | "AsyncDisposableStack"
        | "Iterator" => realm_urlpattern_metadata!(length),
        "CompressionStream"
        | "DecompressionStream"
        | "ReadableStreamDefaultReader"
        | "ReadableStreamBYOBReader"
        | "WritableStreamDefaultWriter" => 1,
        "Array"
        | "Object"
        | "String"
        | "Number"
        | "Boolean"
        | "Function"
        | "Error"
        | "TypeError"
        | "RangeError"
        | "SyntaxError"
        | "ReferenceError"
        | "EvalError"
        | "URIError"
        | "WeakRef"
        | "BigInt"
        | "ArrayBuffer"
        | "SharedArrayBuffer"
        | "DataView"
        | "URL"
        | "Event"
        | "CustomEvent"
        | "MessageEvent"
        | "CloseEvent"
        | "Request"
        | "WebSocket"
        | "BroadcastChannel"
        | "FinalizationRegistry"
        | "Promise" => realm_function_metadata!(length),
        "RegExp" | "Proxy" | "AggregateError" | "File" | "ErrorEvent" => realm_file_metadata!(length),
        "Date" => realm_date_metadata!(length),
        "SuppressedError" | "Buffer" | "Uint8Array" | "Int8Array" | "Uint16Array"
        | "Int16Array" | "Uint32Array" | "Int32Array" | "Float16Array" | "Float32Array"
        | "Float64Array" | "Uint8ClampedArray" | "BigInt64Array" | "BigUint64Array" => realm_suppressederror_metadata!(length),
        _ => return None,
    };
    Some(len)
}

/// JS built-in namespaces (typeof === "object", not "function"). Same
/// shape on the singleton — a backing object with `prototype` so chained
/// reads degrade gracefully — but typeof reports "object".
pub(crate) const GLOBAL_THIS_BUILTIN_NAMESPACES: &[&str] = &[
    "console",
    "process",
    "Math",
    "JSON",
    "Reflect",
    "Atomics",
    "Intl",
    "WebAssembly",
    // TC39 Temporal (#4686): typeof Temporal === "object". The constructors
    // (Temporal.Duration, …) and the Temporal.Now sub-namespace are hung off it
    // by `install_temporal_namespace`.
    "Temporal",
];

/// JS global built-in functions exposed as function-valued properties on
/// `globalThis`. Unlike constructor sentinels, these call through to Perry's
/// real direct-call runtime helpers so rebinding works:
/// `const clone = globalThis.structuredClone; clone(value)`.
pub(crate) const GLOBAL_THIS_BUILTIN_FUNCTIONS: &[&str] = &[
    "eval",
    "fetch",
    "structuredClone",
    "atob",
    "btoa",
    "setTimeout",
    "clearTimeout",
    "setInterval",
    "clearInterval",
    "setImmediate",
    "clearImmediate",
    "queueMicrotask",
    // The `gc()` builtin, exposed as a real callable global value so the
    // capability-guard idioms `if (globalThis.gc) gc()` / `global.gc?.()` /
    // `const f = gc; f()` work (Perry's `gc()` is always available, unlike
    // Node's `--expose-gc`-gated one).
    "gc",
    // #2905: standard global helper functions. These route through Perry's
    // real direct-call runtime helpers, so `const p = parseInt; p("42px")`
    // and `globalThis.encodeURIComponent("a b")` match Node.
    "parseInt",
    "parseFloat",
    "isNaN",
    "isFinite",
    "encodeURI",
    "decodeURI",
    "encodeURIComponent",
    "decodeURIComponent",
    // #4511: legacy escape/unescape (ES Annex B), used by `qs`.
    "escape",
    "unescape",
];

pub(crate) fn is_web_fetch_constructor(name: &str) -> bool {
    matches!(
        name,
        "Headers" | "Request" | "Response" | "Blob" | "File" | "FormData"
    )
}

/// The constructor's immutable header fact, after proving a function cell.
/// No body search, capture read, public property or global binding is consulted.
#[inline]
pub(crate) fn constructor_identity(value: f64) -> Option<BuiltinConstructorIdentity> {
    let jv = crate::JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let ptr = jv.as_pointer::<crate::closure::ClosureHeader>();
    if crate::value::addr_class::is_handle_band(ptr as usize)
        || !(ptr as usize).is_multiple_of(std::mem::align_of::<crate::closure::ClosureHeader>())
        || !super::is_valid_obj_ptr(ptr.cast())
    {
        return None;
    }
    unsafe {
        if !crate::closure::closure_kind_probe(ptr as usize) {
            return None;
        }
        let identity = BuiltinConstructorIdentity::from_header((*ptr).capture_count)?;
        debug_assert_eq!((*(*ptr).info).code, identity.declaration().info.code);
        Some(identity)
    }
}

/// The call capture of a builtin constructor: its identity in the
/// runtime-internal 0x7FFE word space (R4), the same word the
/// realm image writes for `RealmValue::Int32` (`realm_image/atoms.rs`). It is
/// never a JS value, and never a Number (P3 B4a: nothing builds an INT32
/// Number).
pub(crate) const fn builtin_constructor_identity_word(identity: u32) -> u64 {
    crate::value::INTERNAL_WORD_TAG | identity as u64
}

/// Birth consumes one declaration, so code, header identity and call capture
/// cannot disagree. The fact precedes publication and survives moving GC.
pub(crate) fn alloc_builtin_constructor(
    identity: BuiltinConstructorIdentity,
) -> *mut crate::closure::ClosureHeader {
    alloc_builtin_constructor_slots(identity, 1)
}

/// Native intrinsic state is held by ordinary scanned closure captures. Slot
/// zero remains the immutable declaration identity; extra slots are private.
#[cfg(feature = "native-host-objects")]
pub(crate) fn alloc_builtin_constructor_with_extra_captures(
    identity: BuiltinConstructorIdentity,
    extra: u32,
) -> *mut crate::closure::ClosureHeader {
    let captures = extra
        .checked_add(1)
        .expect("Intrinsic capture count overflow");
    assert!(captures <= crate::codegen_abi::CLOSURE_CAPTURE_COUNT_MASK);
    alloc_builtin_constructor_slots(identity, captures)
}

#[inline(always)]
fn alloc_builtin_constructor_slots(
    identity: BuiltinConstructorIdentity,
    captures: u32,
) -> *mut crate::closure::ClosureHeader {
    let declaration = identity.declaration();
    let header = captures | crate::closure::NO_THIS_REBIND_FLAG;
    let closure = crate::closure::js_closure_alloc(declaration.info, header);
    if !closure.is_null() {
        crate::closure::js_closure_set_capture_bits(
            closure,
            0,
            builtin_constructor_identity_word(identity as u32),
        );
        // Scalar declaration fact, installed before publication. The ordinary
        // birth has already checked the capture bound and initialized all slots.
        unsafe {
            (*closure).capture_count |=
                (identity as u32) << crate::codegen_abi::CLOSURE_CONSTRUCT_SHIFT;
        }
        debug_assert_eq!(unsafe { (*(*closure).info).code }, declaration.info.code);
    }
    closure
}

/// Call classification consumes the same birth fact as [[Construct]].
pub(crate) unsafe fn declaration_of_constructor(
    closure: *const crate::closure::ClosureHeader,
    info: &crate::closure::JsFunctionInfo,
) -> Option<&'static BuiltinConstructorDeclaration> {
    let identity = BuiltinConstructorIdentity::from_header((*closure).capture_count)?;
    let declaration = identity.declaration();
    debug_assert_eq!(declaration.info.code, info.code);
    Some(declaration)
}

#[cfg(test)]
pub(crate) mod realm_info_export_tests {
    include!(concat!(env!("OUT_DIR"), "/realm_info_exports_test.rs"));
    use super::*;

    unsafe extern "C" fn compound_flags_body(
        _callee: *const crate::closure::ClosureHeader,
        _this: crate::codegen_abi::JsThis,
    ) -> f64 {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }

    #[test]
    #[allow(
        clippy::let_and_return,
        reason = "the test compares the spelled tokens"
    )]
    fn image_export_spells_compound_builders_as_tokens() {
        let info = crate::fn_info!(export crate::object::global_this_tables::realm_info_export_tests::compound_flags_body, 0;
            with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR),
            with_length({ let length = 3; length }), plain()
        );
        unsafe extern "C" {
            #[link_name = "perry_fn_info_perry-runtime::crate::object::global_this_tables::realm_info_export_tests::compound_flags_body::0::with_flags(crate :: closure :: FN_BUILTIN | crate :: closure :: FN_NON_CONSTRUCTOR );with_length({ let length = 3 ; length } );plain();"]
            static COMPOUND_INFO: crate::closure::JsFunctionInfo;
        }
        assert_eq!(std::ptr::addr_of!(COMPOUND_INFO), info);
        let info = unsafe { &*info };
        assert_eq!(info.length, 3);
        assert_eq!(info.plain_params(), 0);
        assert_eq!(
            info.flags,
            crate::closure::FN_BUILTIN
                | crate::closure::FN_NON_CONSTRUCTOR
                | crate::closure::FN_HAS_LENGTH
                // A runtime record owns its metadata entry (NativeFunctionInfo).
                | crate::codegen_abi::FN_HAS_METADATA
        );
    }

    #[test]
    fn image_names_the_same_info_as_the_constructor_birth() {
        unsafe extern "C" {
            #[link_name = "perry_fn_info_perry-runtime::crate::object::global_this::builtin_thunks::global_this_array_thunk::1::with_rest(0 );"]
            static ARRAY_INFO: crate::closure::JsFunctionInfo;
        }
        let born = BuiltinConstructorIdentity::Array.declaration().info;
        assert_eq!(std::ptr::addr_of!(ARRAY_INFO), born as *const _);
        assert_eq!(born.code, global_this_array_thunk as *const u8);
        assert_eq!(born.params, 1);
        assert_eq!(born.rest_fixed, 0);
    }
}
