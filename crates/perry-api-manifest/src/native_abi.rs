use std::fmt;

/// Ownership contract for a Perry native handle descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeHandleOwnership {
    /// JavaScript observes a non-owning wrapper. No finalizer runs for this
    /// descriptor.
    Borrowed,
    /// JavaScript owns the wrapped native resource. Owned return handles may
    /// carry a one-shot native finalizer.
    Owned,
}

impl NativeHandleOwnership {
    /// Canonical manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Borrowed => "borrowed",
            Self::Owned => "owned",
        }
    }
}

impl fmt::Display for NativeHandleOwnership {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Thread-affinity contract for a Perry native handle descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeHandleThreadAffinity {
    /// The handle may be unwrapped on any thread.
    Any,
    /// The handle may be unwrapped only on the runtime main thread.
    Main,
    /// The handle may be unwrapped only on the thread that created the JS
    /// wrapper.
    Creator,
}

impl NativeHandleThreadAffinity {
    /// Canonical manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Main => "main",
            Self::Creator => "creator",
        }
    }
}

impl fmt::Display for NativeHandleThreadAffinity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Runtime contract attached to a `handle` native ABI descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NativeHandleAbi {
    /// Optional author type tag from `handle<T>` or structured
    /// `{ "type": "T" }`.
    pub type_name: Option<String>,
    /// Ownership expected or produced at the JS/native boundary.
    pub ownership: NativeHandleOwnership,
    /// Whether a null native resource pointer is a valid handle value.
    pub nullable: bool,
    /// Thread on which the handle may be unwrapped.
    pub thread: NativeHandleThreadAffinity,
    /// Optional one-shot finalizer symbol. Valid only for owned return
    /// handles.
    pub finalizer: Option<String>,
    /// Short debug label embedded in the runtime payload.
    pub debug_name: String,
}

/// Completion path used by a Perry promise native ABI descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativePromiseCompletion {
    /// The native function returns a normal runtime Promise pointer. This is
    /// the historical `promise<T>` behavior.
    Direct,
    /// The native function participates in Perry's runtime-owned async
    /// completion-token registry. The JS-visible return remains a Promise.
    NativeAsync,
}

impl NativePromiseCompletion {
    /// Canonical manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::NativeAsync => "native_async",
        }
    }
}

impl fmt::Display for NativePromiseCompletion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Thread policy for completing a native async promise token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativePromiseThread {
    /// Completion may be requested from any thread. Settlement still happens
    /// on the runtime main-thread pump.
    Any,
    /// Completion requests from non-main threads are rejected by the runtime.
    Main,
}

impl NativePromiseThread {
    /// Canonical manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Main => "main",
        }
    }
}

impl fmt::Display for NativePromiseThread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a native promise can be rejected with (manifest field `rejects`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativePromiseRejects {
    /// Any value the library holds. The default.
    Any,
    /// An `Error` the runtime makes from a message: `%Error.prototype%`, own
    /// `message` and `stack` only (perry-ffi `reject_string`).
    Error,
}

impl NativePromiseRejects {
    /// Canonical manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Error => "error",
        }
    }
}

/// Runtime contract attached to a `promise` native ABI descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NativePromiseAbi {
    /// Optional metadata describing the JavaScript value the promise resolves
    /// with. Defaults to `jsvalue`.
    pub result: Box<NativeAbiType>,
    /// Completion machinery used behind the JS-visible Promise boundary.
    pub completion: NativePromiseCompletion,
    /// Thread policy for completion requests.
    pub thread: NativePromiseThread,
    /// What the promise can be rejected with.
    pub rejects: NativePromiseRejects,
}

impl NativePromiseAbi {
    /// Construct a direct promise descriptor with `result` metadata.
    pub fn direct(result: NativeAbiType) -> Self {
        Self {
            result: Box::new(result),
            completion: NativePromiseCompletion::Direct,
            thread: NativePromiseThread::Any,
            rejects: NativePromiseRejects::Any,
        }
    }
}

/// One field in a manifest-declared POD record ABI descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NativePodFieldAbi {
    /// JavaScript object property and C-layout field name.
    pub name: String,
    /// Native scalar slot used for this field in the C-layout record.
    pub ty: NativeAbiType,
}

/// Runtime contract for a manifest-declared plain-old-data record.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NativePodAbi {
    /// Optional author-visible record label for diagnostics and artifacts.
    pub name: Option<String>,
    /// Ordered C-layout fields. Field order is part of the ABI.
    pub fields: Vec<NativePodFieldAbi>,
}

impl NativeHandleAbi {
    /// Construct a borrowed, non-null, thread-agnostic descriptor.
    pub fn borrowed(type_name: Option<String>) -> Self {
        let debug_name = default_handle_debug_name(type_name.as_deref());
        Self {
            type_name,
            ownership: NativeHandleOwnership::Borrowed,
            nullable: false,
            thread: NativeHandleThreadAffinity::Any,
            finalizer: None,
            debug_name,
        }
    }

    /// Stable 64-bit type id used by the runtime and proof artifacts.
    pub fn type_id(&self) -> u64 {
        native_handle_type_id(self.type_name.as_deref())
    }
}

fn default_handle_debug_name(type_name: Option<&str>) -> String {
    type_name.unwrap_or("handle").to_string()
}

/// Stable FNV-1a hash for a native handle type tag.
pub fn native_handle_type_id(type_name: Option<&str>) -> u64 {
    let bytes = type_name.unwrap_or("handle").as_bytes();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Canonical native-library ABI descriptor used by external
/// `perry.nativeLibrary.functions` declarations.
///
/// These descriptors describe the native boundary slots, not the
/// JavaScript-visible type system. For example, [`NativeAbiType::F32`] is a
/// native ABI slot and materializes to a JavaScript `number` through an
/// explicit `f32 -> f64` transition.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NativeAbiType {
    /// NaN-boxed Perry JavaScript value (`double` in LLVM IR).
    JsValue,
    /// JavaScript string passed/returned through a raw runtime string pointer.
    String,
    /// JavaScript value serialized to a JSON string before the call. The arg is
    /// run through `JSON.stringify` at the call site and the resulting runtime
    /// string pointer is passed in a single `string` ABI slot, so the native
    /// side receives a `*const StringHeader` it can `serde_json`-deserialize —
    /// identical wire shape to [`NativeAbiType::String`], but the JS argument
    /// may be an object, array, or any other serializable value. Param-only.
    Json,
    /// JavaScript truthiness lowered to a C `i32` boolean slot.
    Bool,
    /// Signed 8-bit integer slot.
    I8,
    /// Signed 16-bit integer slot.
    I16,
    /// Signed 32-bit integer slot.
    I32,
    /// Signed 64-bit integer slot.
    I64,
    /// Legacy string return where the native function returns the string
    /// pointer as an `i64` instead of a C pointer.
    I64String,
    /// Unsigned 8-bit integer slot. The manifest spelling `byte` is accepted
    /// as an alias and canonicalizes to `u8`.
    U8,
    /// Unsigned 16-bit integer slot.
    U16,
    /// Unsigned 32-bit integer slot.
    U32,
    /// Unsigned 64-bit integer slot.
    U64,
    /// Pointer-sized unsigned integer slot. Perry's native runtime targets are
    /// currently 64-bit, so this lowers as an LLVM `i64`.
    USize,
    /// A `bigint` in an unsigned 64-bit slot. Native files use it; a manifest
    /// has no spelling for it.
    BigU64,
    /// A `bigint` in a signed 64-bit slot, as [`NativeAbiType::BigU64`].
    BigI64,
    /// Pointer-sized signed integer slot. Perry's native runtime targets are
    /// currently 64-bit, so this lowers as an LLVM `i64`.
    ISize,
    /// 32-bit float slot.
    F32,
    /// 64-bit float slot. The legacy manifest spelling `"number"` is accepted
    /// as an alias and canonicalizes to this descriptor.
    F64,
    /// Raw pointer or opaque pointer-sized slot.
    Ptr,
    /// Buffer byte length slot.
    BufferLen,
    /// Pointer-free scalar handle identifier. This is distinct from
    /// [`NativeAbiType::Handle`]: it carries an integer id inside POD bytes
    /// and does not participate in GC handle unwrapping.
    HandleId,
    /// Native-call convenience descriptor: one JavaScript byte-bearing
    /// argument (`ArrayBuffer`, `SharedArrayBuffer`, or any `ArrayBufferView`:
    /// `Buffer`, every typed-array kind, `DataView`, subarrays) lowers to two
    /// ABI slots, `(ptr, usize)`: the view's first byte and its BYTE length.
    /// With `nullable`, `null`/`undefined` lower to `(NULL, 0)`; without it
    /// they throw a `TypeError`.
    BufferAndLen {
        /// `null`/`undefined` lower to `(NULL, 0)` instead of throwing.
        nullable: bool,
    },
    /// `bytes` (ABI 0.6): a read-only byte span. Lowered as the strict
    /// `buffer+len` window, `(ptr, usize)`, borrowed for the call only: the
    /// native code reads the bytes before it returns, writes none and keeps
    /// neither the bytes nor their address. Anything but a byte cell throws
    /// a `TypeError`.
    ///
    /// As a return (one `f64` slot, a JS value): a `Uint8Array` the library
    /// made. The program receives a fresh copy of its bytes over an
    /// ArrayBuffer of its own (`js_native_abi_bytes_result`), never the
    /// library's cell; any other value throws a `TypeError`.
    Bytes,
    /// `number?` / `f64?` (ABI 0.6): a number or `undefined`, in one `f64`
    /// slot: the number, or the `undefined` bits. Anything else throws a
    /// `TypeError` (no ToNumber).
    OptionalF64,
    /// Opaque native handle with runtime ownership, nullability, and thread
    /// validation metadata.
    Handle(NativeHandleAbi),
    /// An object of a native file, held by regular code. The same address gives
    /// the same handle while that handle is alive. A manifest has no spelling
    /// for it.
    NativeObject(NativeHandleAbi),
    /// A typed array of one class for the length of a call, as two slots: the
    /// address of its first element and an `i32` with its `u32` length. Native
    /// files use it; a manifest has no spelling for it. Param-only.
    NumberArray {
        /// The runtime's number for the class (`KIND_*`).
        kind: u8,
        /// `null` lowers to `(NULL, 0)` instead of throwing.
        nullable: bool,
    },
    /// Opaque native promise boundary handle with completion metadata.
    Promise(NativePromiseAbi),
    /// Pointer to a verifier-backed C-layout POD record.
    Pod(NativePodAbi),
    /// Native-call convenience descriptor: one JavaScript POD record view
    /// argument lowers to two ABI slots, `(ptr, usize record_count)`.
    PodAndCount(NativePodAbi),
    /// No return value. This is valid only as a return descriptor.
    Void,
}

/// A native-library manifest ABI, `major.minor`: what a package names with
/// `perry.nativeLibrary.abiVersion`. The descriptors of [`NativeAbiType`] are
/// the ABI; a patch level carries no ABI meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NativeAbiVersion {
    /// Semver major: 0 until the ABI is stable.
    pub major: u64,
    /// Semver minor: under major 0, each minor is its own ABI.
    pub minor: u64,
}

impl NativeAbiVersion {
    /// The manifest ABI of the v0.5 cycle.
    pub const V0_5: Self = Self { major: 0, minor: 5 };
    /// ABI 0.6: adds the `bytes` and `number?` (`f64?`) parameter kinds and
    /// the `bytes` return kind.
    pub const V0_6: Self = Self { major: 0, minor: 6 };
    /// The manifest ABI this build implements. Bump it with the descriptor
    /// that needs it, and give that descriptor this version in
    /// [`NativeAbiType::since_abi`].
    pub const CURRENT: Self = Self::V0_6;
    /// The oldest manifest ABI this build still loads. A package declaring
    /// an older supported ABI gets the descriptors of that ABI, none newer.
    pub const OLDEST_SUPPORTED: Self = Self::V0_5;

    /// Every ABI this build loads, newest first. Under major 0 each minor is
    /// its own ABI (semver caret), so these are the minors from
    /// [`Self::OLDEST_SUPPORTED`] to [`Self::CURRENT`].
    pub fn supported() -> impl Iterator<Item = Self> {
        const {
            assert!(Self::OLDEST_SUPPORTED.major == Self::CURRENT.major);
            assert!(Self::OLDEST_SUPPORTED.minor <= Self::CURRENT.minor);
        }
        (Self::OLDEST_SUPPORTED.minor..=Self::CURRENT.minor)
            .rev()
            .map(|minor| Self {
                major: Self::CURRENT.major,
                minor,
            })
    }
}

impl fmt::Display for NativeAbiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl NativeAbiType {
    /// Parse a string descriptor from a manifest.
    pub fn parse_str(spelling: &str) -> Result<Self, NativeAbiParseError> {
        let trimmed = spelling.trim();
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "jsvalue" | "js_value" => Ok(Self::JsValue),
            "string" => Ok(Self::String),
            "json" => Ok(Self::Json),
            "bool" | "boolean" => Ok(Self::Bool),
            "i8" => Ok(Self::I8),
            "i16" => Ok(Self::I16),
            "i32" => Ok(Self::I32),
            "i64" => Ok(Self::I64),
            "i64_str" => Ok(Self::I64String),
            "u8" | "byte" => Ok(Self::U8),
            "u16" => Ok(Self::U16),
            "u32" => Ok(Self::U32),
            "u64" => Ok(Self::U64),
            "usize" => Ok(Self::USize),
            "isize" => Ok(Self::ISize),
            "f32" => Ok(Self::F32),
            "f64" | "number" => Ok(Self::F64),
            "ptr" => Ok(Self::Ptr),
            "buffer_len" => Ok(Self::BufferLen),
            "handle_id" => Ok(Self::HandleId),
            "buffer+len" => Ok(Self::BufferAndLen { nullable: false }),
            "bytes" => Ok(Self::Bytes),
            "number?" | "f64?" => Ok(Self::OptionalF64),
            "handle" => Ok(Self::Handle(NativeHandleAbi::borrowed(None))),
            "promise" => Ok(Self::Promise(NativePromiseAbi::direct(Self::JsValue))),
            "void" => Ok(Self::Void),
            _ => {
                if let Some(inner) = trimmed
                    .strip_prefix("handle<")
                    .and_then(|s| s.strip_suffix('>'))
                {
                    let handle_type = inner.trim();
                    if handle_type.is_empty() {
                        return Err(NativeAbiParseError::new(
                            trimmed,
                            "handle<T> requires a non-empty T",
                        ));
                    }
                    return Ok(Self::Handle(NativeHandleAbi::borrowed(Some(
                        handle_type.to_string(),
                    ))));
                }
                if let Some(inner) = trimmed
                    .strip_prefix("promise<")
                    .and_then(|s| s.strip_suffix('>'))
                {
                    let result = inner.trim();
                    if result.is_empty() {
                        return Err(NativeAbiParseError::new(
                            trimmed,
                            "promise<T> requires a non-empty T",
                        ));
                    }
                    return Ok(Self::Promise(NativePromiseAbi::direct(Self::parse_str(
                        result,
                    )?)));
                }
                Err(NativeAbiParseError::new(trimmed, "unknown native ABI type"))
            }
        }
    }

    /// Canonical descriptor kind, excluding metadata.
    pub fn canonical_kind(&self) -> &'static str {
        match self {
            Self::JsValue => "jsvalue",
            Self::String => "string",
            Self::Json => "json",
            Self::Bool => "bool",
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::I64String => "i64_str",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::USize => "usize",
            Self::BigU64 => "bigint_u64",
            Self::BigI64 => "bigint_i64",
            Self::ISize => "isize",
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::Ptr => "ptr",
            Self::BufferLen => "buffer_len",
            Self::HandleId => "handle_id",
            Self::BufferAndLen { .. } => "buffer+len",
            Self::Bytes => "bytes",
            Self::OptionalF64 => "f64?",
            Self::Handle(_) => "handle",
            Self::NativeObject(_) => "native_object",
            Self::NumberArray { .. } => "number_array",
            Self::Promise(_) => "promise",
            Self::Pod(_) => "pod",
            Self::PodAndCount(_) => "pod+count",
            Self::Void => "void",
        }
    }

    /// The manifest ABI that introduced this descriptor. A package may use
    /// it only if the ABI it declares is this one or later.
    pub fn since_abi(&self) -> NativeAbiVersion {
        match self {
            Self::Bytes | Self::OptionalF64 => NativeAbiVersion::V0_6,
            _ => NativeAbiVersion::V0_5,
        }
    }

    /// Number of native ABI slots this descriptor has as a return: `bytes`
    /// is the span `(ptr, usize)` as a parameter and one JS value here.
    pub fn return_slot_count(&self) -> usize {
        match self {
            Self::Bytes => 1,
            _ => self.abi_slot_count(),
        }
    }

    /// Number of native ABI slots this descriptor has as a parameter.
    pub fn abi_slot_count(&self) -> usize {
        match self {
            Self::Void => 0,
            Self::BufferAndLen { .. }
            | Self::Bytes
            | Self::PodAndCount(_)
            | Self::NumberArray { .. } => 2,
            _ => 1,
        }
    }

    /// Return the optional handle type metadata attached to `handle<T>`.
    pub fn handle_type(&self) -> Option<&str> {
        match self {
            Self::Handle(abi) | Self::NativeObject(abi) => abi.type_name.as_deref(),
            _ => None,
        }
    }

    /// Return the native handle runtime ABI contract.
    pub fn handle_abi(&self) -> Option<&NativeHandleAbi> {
        match self {
            Self::Handle(abi) | Self::NativeObject(abi) => Some(abi),
            _ => None,
        }
    }

    /// Return the optional promise result metadata attached to `promise<T>`.
    pub fn promise_result(&self) -> Option<&NativeAbiType> {
        match self {
            Self::Promise(abi) => Some(abi.result.as_ref()),
            _ => None,
        }
    }

    /// Return promise completion metadata attached to `promise<T>`.
    pub fn promise_completion(&self) -> Option<NativePromiseCompletion> {
        match self {
            Self::Promise(abi) => Some(abi.completion),
            _ => None,
        }
    }

    /// Return promise completion thread metadata attached to `promise<T>`.
    pub fn promise_thread(&self) -> Option<NativePromiseThread> {
        match self {
            Self::Promise(abi) => Some(abi.thread),
            _ => None,
        }
    }

    /// Return the optional POD record ABI metadata attached to `pod`.
    pub fn pod_abi(&self) -> Option<&NativePodAbi> {
        match self {
            Self::Pod(abi) | Self::PodAndCount(abi) => Some(abi),
            _ => None,
        }
    }

    /// True when this descriptor can be used as a scalar POD field.
    pub fn is_valid_pod_field(&self) -> bool {
        matches!(
            self,
            Self::I8
                | Self::I16
                | Self::I32
                | Self::I64
                | Self::U8
                | Self::U16
                | Self::U32
                | Self::U64
                | Self::USize
                | Self::ISize
                | Self::F32
                | Self::F64
                | Self::BufferLen
                | Self::HandleId
                | Self::Pod(_)
        )
    }

    /// True when this descriptor is legal in a parameter list.
    pub fn is_valid_param(&self) -> bool {
        !matches!(self, Self::Void | Self::HandleId)
            && !matches!(
                self,
                Self::Promise(NativePromiseAbi {
                    completion: NativePromiseCompletion::NativeAsync,
                    ..
                })
            )
    }

    /// True when this descriptor is legal as a return type.
    pub fn is_valid_return(&self) -> bool {
        !matches!(
            self,
            Self::BufferAndLen { .. }
                | Self::NumberArray { .. }
                | Self::OptionalF64
                | Self::Pod(_)
                | Self::PodAndCount(_)
                | Self::HandleId
                | Self::Json
        )
    }

    /// Render the JavaScript-facing type used in generated docs and `.d.ts`
    /// surfaces.
    pub fn js_type_name(&self) -> &'static str {
        match self {
            Self::String | Self::I64String => "string",
            Self::Bool => "boolean",
            Self::BigU64 | Self::BigI64 => "bigint",
            Self::Void => "void",
            Self::Promise(_) => "Promise<any>",
            Self::Handle(_) | Self::NativeObject(_) | Self::Ptr | Self::JsValue | Self::Json => {
                "any"
            }
            Self::Pod(_) => "object",
            Self::PodAndCount(_) => "PerryPodView<any>",
            Self::BufferAndLen { nullable: false } => "ArrayBuffer | ArrayBufferView",
            Self::BufferAndLen { nullable: true } => "ArrayBuffer | ArrayBufferView | null",
            Self::Bytes => "ArrayBuffer | ArrayBufferView",
            Self::NumberArray { .. } => "ArrayBufferView",
            Self::OptionalF64 => "number | undefined",
            Self::I8
            | Self::I16
            | Self::I32
            | Self::I64
            | Self::U8
            | Self::U16
            | Self::U32
            | Self::U64
            | Self::USize
            | Self::ISize
            | Self::F32
            | Self::F64
            | Self::BufferLen
            | Self::HandleId => "number",
        }
    }
}

impl fmt::Display for NativeAbiType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Handle(abi) => match abi.type_name.as_deref() {
                Some(ty) => write!(f, "handle<{ty}>"),
                None => f.write_str("handle"),
            },
            // The object cache keys signatures by this text: a declared
            // rejection kind is part of it.
            Self::Promise(abi) if abi.rejects != NativePromiseRejects::Any => {
                write!(
                    f,
                    "promise<{}; rejects {}>",
                    abi.result,
                    abi.rejects.as_str()
                )
            }
            Self::Promise(abi) => write!(f, "promise<{}>", abi.result),
            // Distinct from the strict spelling: the object cache keys native
            // signatures by this text, and the two lower to different guards.
            Self::BufferAndLen { nullable: true } => f.write_str("buffer+len?"),
            Self::NumberArray { kind, nullable } => {
                write!(
                    f,
                    "number_array<{kind}>{}",
                    if *nullable { "?" } else { "" }
                )
            }
            Self::Pod(pod) => write!(f, "{pod}"),
            Self::PodAndCount(pod) => {
                if let Some(name) = pod.name.as_deref() {
                    write!(f, "pod+count<{name}>")
                } else {
                    write!(f, "pod+count<{pod}>")
                }
            }
            other => f.write_str(other.canonical_kind()),
        }
    }
}

impl fmt::Display for NativePodAbi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(name) = self.name.as_deref() {
            return write!(f, "pod<{name}>");
        }
        f.write_str("pod<{")?;
        for (idx, field) in self.fields.iter().enumerate() {
            if idx != 0 {
                f.write_str(",")?;
            }
            write!(f, "{}:{}", field.name, field.ty)?;
        }
        f.write_str("}>")
    }
}

/// Error returned when a manifest descriptor spelling is not part of the
/// native ABI vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeAbiParseError {
    spelling: String,
    reason: &'static str,
}

impl NativeAbiParseError {
    fn new(spelling: impl Into<String>, reason: &'static str) -> Self {
        Self {
            spelling: spelling.into(),
            reason,
        }
    }

    /// The descriptor spelling that failed to parse.
    pub fn spelling(&self) -> &str {
        &self.spelling
    }

    /// Human-readable parse failure reason.
    pub fn reason(&self) -> &'static str {
        self.reason
    }
}

impl fmt::Display for NativeAbiParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid native ABI type {:?}: {}",
            self.spelling, self.reason
        )
    }
}

impl std::error::Error for NativeAbiParseError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_descriptor_parses_and_is_param_only() {
        // #5626: `"json"` is an opt-in param type that JSON-serializes its JS
        // argument into a single `string` ABI slot at the call site.
        let json = NativeAbiType::parse_str("json").expect("json must parse");
        assert_eq!(json, NativeAbiType::Json);
        assert_eq!(json.canonical_kind(), "json");
        assert_eq!(json.to_string(), "json");
        // Whitespace/case insensitivity, matching the other spellings.
        assert_eq!(NativeAbiType::parse_str("  JSON ").unwrap(), json);

        // One ABI slot, JS-facing `any`, valid as a param but not as a return.
        assert_eq!(json.abi_slot_count(), 1);
        assert_eq!(json.js_type_name(), "any");
        assert!(json.is_valid_param());
        assert!(!json.is_valid_return());
        // Not a scalar POD field.
        assert!(!json.is_valid_pod_field());
    }

    #[test]
    fn bytes_and_optional_number_are_abi_0_6() {
        for spelling in ["bytes", "number?", "f64?"] {
            let t = NativeAbiType::parse_str(spelling).unwrap();
            assert_eq!(t.since_abi(), NativeAbiVersion::V0_6, "{spelling}");
        }
        for spelling in ["f64", "jsvalue", "buffer+len", "promise", "string"] {
            let t = NativeAbiType::parse_str(spelling).unwrap();
            assert_eq!(t.since_abi(), NativeAbiVersion::V0_5, "{spelling}");
        }
        assert_eq!(NativeAbiVersion::CURRENT.to_string(), "0.6");
        assert_eq!(
            NativeAbiVersion::supported().collect::<Vec<_>>(),
            vec![NativeAbiVersion::V0_6, NativeAbiVersion::V0_5]
        );
    }

    #[test]
    fn bytes_and_optional_number_positions() {
        // ABI 0.6: a read-only byte span in two slots, an optional number in one.
        let bytes = NativeAbiType::parse_str("bytes").expect("bytes must parse");
        assert_eq!(bytes, NativeAbiType::Bytes);
        assert_eq!(bytes.to_string(), "bytes");
        assert_eq!(bytes.abi_slot_count(), 2);
        assert_eq!(bytes.js_type_name(), "ArrayBuffer | ArrayBufferView");
        for spelling in ["number?", "f64?", " Number? "] {
            let n = NativeAbiType::parse_str(spelling).expect("number? must parse");
            assert_eq!(n, NativeAbiType::OptionalF64);
            assert_eq!(n.to_string(), "f64?");
            assert_eq!(n.abi_slot_count(), 1);
            assert_eq!(n.js_type_name(), "number | undefined");
        }
        // As a return, `bytes` is one JS value.
        assert!(bytes.is_valid_return());
        assert_eq!(bytes.return_slot_count(), 1);
        assert!(!NativeAbiType::OptionalF64.is_valid_return());
        for t in [bytes, NativeAbiType::OptionalF64] {
            assert!(t.is_valid_param());
            assert!(!t.is_valid_pod_field());
        }
    }

    #[test]
    fn exact_width_scalar_spellings_are_canonical_and_pod_safe() {
        for (spelling, expected, canonical) in [
            ("i8", NativeAbiType::I8, "i8"),
            ("i16", NativeAbiType::I16, "i16"),
            ("u8", NativeAbiType::U8, "u8"),
            ("byte", NativeAbiType::U8, "u8"),
            ("u16", NativeAbiType::U16, "u16"),
            ("isize", NativeAbiType::ISize, "isize"),
        ] {
            let parsed = NativeAbiType::parse_str(spelling).expect("exact-width descriptor");
            assert_eq!(parsed, expected);
            assert_eq!(parsed.canonical_kind(), canonical);
            assert!(parsed.is_valid_param());
            assert!(parsed.is_valid_return());
            assert!(parsed.is_valid_pod_field());
            assert_eq!(parsed.js_type_name(), "number");
        }
    }
}
