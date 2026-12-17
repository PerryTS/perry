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
    /// Promise handle with unrestricted settlement.
    Promise,
    /// Unconverted JS value.
    Foreign,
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
}
