//! JavaScript effects of the ABI slots shared by facts and their verifier.

/// How the native boundary consumes one JS operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeParam {
    /// Checked scalar or ToBoolean.
    Checked,
    /// Run JSON.stringify and pass only its text.
    Json,
    /// Native code can retain the value or its pointer.
    Foreign,
    /// `bytes`: native code reads the bytes during the call; it writes none
    /// and keeps nothing. Nothing is handed.
    Bytes,
}

/// The value that the caller receives after ABI conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeResult {
    /// Numeric scalar.
    Number,
    /// Boxed string header.
    String,
    /// Converted native boolean.
    Boolean,
    /// Void call.
    Undefined,
    /// Promise handle; the payload is what it is fulfilled with.
    Promise(NativePayload),
    /// Unconverted JS value.
    Foreign,
}

/// What a native promise is fulfilled with (`promise<T>`, manifest ABI 0.6).
/// A rejection is not described: it is a native-born value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativePayload {
    /// Unconverted JS value (`promise`, `promise<jsvalue>`).
    Foreign,
    /// Numeric scalar.
    Number,
    /// String.
    String,
    /// Boolean.
    Boolean,
    /// `promise<void>`.
    Undefined,
    /// Fresh plain data, as a `JSON.parse` result (`promise<json>`).
    Json,
}

/// The claim made at one direct call of a manifest symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeSignature {
    /// Link symbol after import resolution.
    pub symbol: String,
    /// In JS argument order, before padding.
    pub params: Vec<NativeParam>,
    /// JS kind after lowering.
    pub result: NativeResult,
    /// The library declares `programAccess: "handed"` (premise P-NV): its
    /// code reaches program values only through what its calls are handed.
    /// The link stage verifies the declaration against the archive's
    /// imports. Without it a call that passes or returns an unconverted
    /// value is a call of unknown code.
    pub handed: bool,
}
