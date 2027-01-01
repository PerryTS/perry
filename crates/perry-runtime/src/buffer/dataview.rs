//! `DataView` numeric accessor methods (#2878).
//!
//! Node's `DataView` exposes byte-level numeric getters/setters
//! (`getInt8`/`getUint16`/`getFloat64`/… and the `set*` counterparts) with an
//! explicit little-endian flag (big-endian is the default). Perry models a
//! `DataView` as a `BufferHeader` aliasing (or slicing) its backing
//! `ArrayBuffer` — see `js_data_view_new` in `from.rs`.
//!
//! These helpers differ from the `Buffer.prototype.read*`/`write*` family
//! (`numeric.rs`) in one important way: DataView setters perform the abstract
//! `ToIntN`/`ToUintN` *wrap* on the value (`setInt8(0, -1)` then
//! `getUint8(0) === 255`, `setUint16(0, 70000)` wraps to `4464`) and only
//! throw `RangeError` for an out-of-bounds byte offset. The Buffer write
//! family instead range-checks the value and throws `ERR_OUT_OF_RANGE`, so
//! DataView cannot reuse it.

use super::*;

/// Numeric element kind for a DataView accessor. Encodes signedness, width and
/// float-ness; endianness is a separate flag passed alongside.
///
/// `repr(i32)` with explicit discriminants: the values are an ABI contract
/// with codegen's direct DataView lowering (#6386), which passes them as the
/// `kind_code` of `js_data_view_{get,set}_direct` — see
/// `data_view_kind_code` in `perry-codegen`'s DataView method lowering.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum DataViewKind {
    Int8 = 0,
    Uint8 = 1,
    Int16 = 2,
    Uint16 = 3,
    Int32 = 4,
    Uint32 = 5,
    Float32 = 6,
    Float64 = 7,
    BigInt64 = 8,
    BigUint64 = 9,
    Float16 = 10,
}

impl DataViewKind {
    /// Is this a BigInt-valued accessor (`getBigInt64`/`setBigUint64`/…)? Those
    /// read/write a NaN-boxed BigInt rather than a Number.
    #[inline]
    fn is_bigint(self) -> bool {
        matches!(self, DataViewKind::BigInt64 | DataViewKind::BigUint64)
    }

    /// Inverse of the codegen `kind_code` ABI (see the enum doc): map the
    /// discriminant back to a kind, rejecting out-of-range codes.
    fn from_code(code: i32) -> Option<DataViewKind> {
        Some(match code {
            0 => DataViewKind::Int8,
            1 => DataViewKind::Uint8,
            2 => DataViewKind::Int16,
            3 => DataViewKind::Uint16,
            4 => DataViewKind::Int32,
            5 => DataViewKind::Uint32,
            6 => DataViewKind::Float32,
            7 => DataViewKind::Float64,
            8 => DataViewKind::BigInt64,
            9 => DataViewKind::BigUint64,
            10 => DataViewKind::Float16,
            _ => return None,
        })
    }

    /// The `get*`/`set*` method-name suffix for this kind (fallback-dispatch
    /// name reconstruction in the `*_direct` entry points).
    fn method_suffix(self) -> &'static str {
        match self {
            DataViewKind::Int8 => "Int8",
            DataViewKind::Uint8 => "Uint8",
            DataViewKind::Int16 => "Int16",
            DataViewKind::Uint16 => "Uint16",
            DataViewKind::Int32 => "Int32",
            DataViewKind::Uint32 => "Uint32",
            DataViewKind::Float32 => "Float32",
            DataViewKind::Float64 => "Float64",
            DataViewKind::BigInt64 => "BigInt64",
            DataViewKind::BigUint64 => "BigUint64",
            DataViewKind::Float16 => "Float16",
        }
    }
}

fn throw_dataview_oob() -> ! {
    super::numeric::throw_dataview_offset_out_of_bounds()
}

/// A DataView whose resizable buffer shrank past it (ES2024 IsViewOutOfBounds).
fn throw_dataview_out_of_bounds_view() -> ! {
    crate::collection_iter::throw_type_error(
        "Cannot perform DataView operation on an out-of-bounds view",
    )
}

fn throw_dataview_detached() -> ! {
    crate::collection_iter::throw_type_error(
        "Cannot perform DataView access on a detached ArrayBuffer",
    )
}

/// Non-allocating `ToIndex` subset used by the numeric setter fast path.
#[inline(always)]
fn numeric_byte_offset(value: f64) -> Option<i64> {
    ((0.0..=9_007_199_254_740_991.0).contains(&value) && value.trunc() == value)
        .then_some(value as i64)
}

#[inline]
/// `ToIndex(byteOffset)` for `GetViewValue`/`SetViewValue`: ToNumber →
/// ToIntegerOrInfinity → range-check `[0, 2^53-1]`. A Symbol or object byteOffset
/// is coerced through the full ToNumber (`js_number_coerce` throws a TypeError on
/// a Symbol and runs an object's `valueOf`/`toString`); a BigInt throws a
/// TypeError (ToIndex uses ToNumber, which — unlike `Number()` — rejects BigInt);
/// a negative or `> 2^53-1` integer (including ±Infinity) throws a RangeError.
fn to_byte_offset(value: f64) -> i64 {
    // Fast path (#6386): a non-NaN f64 is by NaN-boxing construction a
    // genuine Number (every tag pattern is a NaN payload), so a valid
    // integral index needs no coercion machinery at all.
    if let Some(offset) = numeric_byte_offset(value) {
        return offset;
    }
    let n = crate::builtins::js_number_coerce(value);
    let i = if n.is_nan() { 0.0 } else { n.trunc() };
    if !(0.0..=9_007_199_254_740_991.0).contains(&i) {
        throw_dataview_oob();
    }
    i as i64
}

/// `ToNumber(value)` for `SetViewValue` on a non-BigInt accessor. Uses the full
/// ToNumber (`js_number_coerce`): a Symbol throws a TypeError, an object runs its
/// `valueOf`/`toString`, strings parse. The bare `JSValue::to_number()` silently
/// produced `NaN` for those, so `setFloat32(0, Symbol())` didn't throw and a
/// throwing `valueOf` never ran. Runs after `ToIndex(byteOffset)` (SetViewValue
/// step order). A BigInt accessor takes the `to_bigint_raw_or_throw` path instead.
#[inline]
fn to_number(value: f64) -> f64 {
    let js_value = crate::value::JSValue::from_bits(value.to_bits());
    // Includes every IEEE-754 NaN encoding that is not in Perry's tag band.
    if js_value.is_number() {
        return value;
    }
    crate::builtins::js_number_coerce(value)
}

/// Read `width` bytes starting at `offset` from a DataView's backing storage.
/// Throws `RangeError` (`ERR_OUT_OF_BOUNDS`) when the range escapes the view.
///
/// Resolve the shared backing so writes through any sibling typed array or
/// native data pointer are immediately visible.
unsafe fn read_bytes<const N: usize>(buf: *const BufferHeader, offset: i64) -> [u8; N] {
    if buf.is_null() || offset < 0 {
        throw_dataview_oob();
    }
    let len = (super::store::length(buf as usize) as u32) as i64;
    if offset + (N as i64) > len {
        // An empty view at offset zero still fits the cleared owner after detach.
        if len == 0 && super::detach::is_detached_buffer(buf as usize) {
            throw_dataview_detached();
        }
        // Failure path only: a view its resizable buffer shrank past has a
        // zeroed length, and the spec's answer for it is a TypeError
        // (IsViewOutOfBounds), not the ordinary RangeError (#10873).
        if len == 0 && super::view::is_out_of_bounds_view(buf as usize) {
            throw_dataview_out_of_bounds_view();
        }
        throw_dataview_oob();
    }
    let base = super::view::resolve_data_ptr(buf).add(offset as usize);
    let mut out = [0u8; N];
    ptr::copy_nonoverlapping(base, out.as_mut_ptr(), N);
    out
}

/// Write `bytes` at `offset` into the shared backing storage.
/// Throws `RangeError` when the range escapes the view.
unsafe fn write_bytes(buf: *mut BufferHeader, offset: i64, bytes: &[u8]) {
    if buf.is_null() || offset < 0 {
        throw_dataview_oob();
    }
    let len = (super::store::length(buf as usize) as u32) as i64;
    // Detach zeroes every registered view's length before decommitting backing
    // pages. Keep the common non-empty path table-free; only a zero-length view
    // needs to distinguish detached TypeError from ordinary RangeError.
    if len == 0 && super::detach::is_detached_buffer(super::view::backing_of(buf as usize)) {
        throw_dataview_detached();
    }
    if len == 0 && super::view::is_out_of_bounds_view(buf as usize) {
        throw_dataview_out_of_bounds_view();
    }
    if offset + (bytes.len() as i64) > len {
        throw_dataview_oob();
    }
    let base = super::view::data_view_data_ptr(buf).add(offset as usize);
    ptr::copy_nonoverlapping(bytes.as_ptr(), base, bytes.len());
}

/// Store an already-coerced Number. This path contains no allocation or user
/// callback; its only call, `write_bytes`, performs bounds checks and a memcpy
/// through the stable pointer cached by `DataView` construction.
unsafe fn write_number(
    buf: *mut BufferHeader,
    offset: i64,
    n: f64,
    kind: DataViewKind,
    little: bool,
) {
    match kind {
        DataViewKind::BigInt64 | DataViewKind::BigUint64 => unreachable!(),
        DataViewKind::Int8 | DataViewKind::Uint8 => {
            // ToUint8 / ToInt8 wrap to the same byte; store identically.
            let byte = wrap_to_u64(n, 8) as u8;
            write_bytes(buf, offset, &[byte]);
        }
        DataViewKind::Int16 | DataViewKind::Uint16 => {
            let v = wrap_to_u64(n, 16) as u16;
            let bytes = if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            };
            write_bytes(buf, offset, &bytes);
        }
        DataViewKind::Int32 | DataViewKind::Uint32 => {
            let v = wrap_to_u64(n, 32) as u32;
            let bytes = if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            };
            write_bytes(buf, offset, &bytes);
        }
        DataViewKind::Float16 => {
            let v = crate::math::f64_to_binary16(n);
            let bytes = if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            };
            write_bytes(buf, offset, &bytes);
        }
        DataViewKind::Float32 => {
            let v = n as f32;
            let bytes = if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            };
            write_bytes(buf, offset, &bytes);
        }
        DataViewKind::Float64 => {
            let bytes = if little {
                n.to_le_bytes()
            } else {
                n.to_be_bytes()
            };
            write_bytes(buf, offset, &bytes);
        }
    }
}

/// `DataView.prototype.get<Kind>(byteOffset, littleEndian?)`.
/// `buf_f64` is the NaN-boxed DataView (BufferHeader) pointer.
pub fn js_data_view_get(buf_f64: f64, offset_value: f64, kind: DataViewKind, little: bool) -> f64 {
    let offset = match numeric_byte_offset(offset_value) {
        Some(offset) => offset,
        None => {
            // `valueOf` can collect: the view (which does not move) stays alive.
            let scope = crate::gc::RuntimeHandleScope::new();
            let _kept = scope.root_nanbox_f64(buf_f64);
            to_byte_offset(offset_value)
        }
    };
    let buf = unbox_buffer_ptr(buf_f64.to_bits()) as *const BufferHeader;
    unsafe {
        match kind {
            DataViewKind::Int8 => (read_bytes::<1>(buf, offset)[0] as i8) as f64,
            DataViewKind::Uint8 => read_bytes::<1>(buf, offset)[0] as f64,
            DataViewKind::Int16 => {
                let b = read_bytes::<2>(buf, offset);
                if little {
                    i16::from_le_bytes(b) as f64
                } else {
                    i16::from_be_bytes(b) as f64
                }
            }
            DataViewKind::Uint16 => {
                let b = read_bytes::<2>(buf, offset);
                if little {
                    u16::from_le_bytes(b) as f64
                } else {
                    u16::from_be_bytes(b) as f64
                }
            }
            DataViewKind::Int32 => {
                let b = read_bytes::<4>(buf, offset);
                if little {
                    i32::from_le_bytes(b) as f64
                } else {
                    i32::from_be_bytes(b) as f64
                }
            }
            DataViewKind::Uint32 => {
                let b = read_bytes::<4>(buf, offset);
                if little {
                    u32::from_le_bytes(b) as f64
                } else {
                    u32::from_be_bytes(b) as f64
                }
            }
            // #10779: same reasoning as `typedarray::load_at` — these two are
            // the only `get*` kinds that can return a NaN, and the bytes are
            // whatever the program wrote.
            DataViewKind::Float16 => {
                let b = read_bytes::<2>(buf, offset);
                crate::math::binary16_to_f64(if little {
                    u16::from_le_bytes(b)
                } else {
                    u16::from_be_bytes(b)
                })
            }
            DataViewKind::Float32 => {
                let b = read_bytes::<4>(buf, offset);
                crate::array::canonical_raw_f64(if little {
                    f32::from_le_bytes(b) as f64
                } else {
                    f32::from_be_bytes(b) as f64
                })
            }
            DataViewKind::Float64 => {
                let b = read_bytes::<8>(buf, offset);
                crate::array::canonical_raw_f64(if little {
                    f64::from_le_bytes(b)
                } else {
                    f64::from_be_bytes(b)
                })
            }
            DataViewKind::BigInt64 => {
                let b = read_bytes::<8>(buf, offset);
                let v = if little {
                    i64::from_le_bytes(b)
                } else {
                    i64::from_be_bytes(b)
                };
                crate::value::js_nanbox_bigint(crate::bigint_hooks::js_bigint_from_i64(v) as i64)
            }
            DataViewKind::BigUint64 => {
                let b = read_bytes::<8>(buf, offset);
                let v = if little {
                    u64::from_le_bytes(b)
                } else {
                    u64::from_be_bytes(b)
                };
                crate::value::js_nanbox_bigint(crate::bigint_hooks::js_bigint_from_u64(v) as i64)
            }
        }
    }
}

/// `DataView.prototype.set<Kind>(byteOffset, value, littleEndian?)`.
/// Performs the abstract `ToIntN`/`ToUintN` wrap on the value (no value-range
/// throw, matching Node) and returns `undefined`.
pub fn js_data_view_set(
    buf_f64: f64,
    offset_value: f64,
    value: f64,
    kind: DataViewKind,
    little: bool,
) -> f64 {
    // Both inputs are already Numbers and ToIndex is already resolved: no call
    // below can allocate, invoke JavaScript, collect, or move/reclaim `buf`.
    // Avoid publishing a transient GC root; the write resolves the data
    // pointer from the view cell and its current owner.
    if !kind.is_bigint()
        && crate::value::JSValue::from_bits(value.to_bits()).is_number()
        && let Some(offset) = numeric_byte_offset(offset_value)
    {
        let buf = unbox_buffer_ptr(buf_f64.to_bits()) as *mut BufferHeader;
        unsafe { write_number(buf, offset, value, kind, little) };
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let buf_handle = scope.root_nanbox_f64(buf_f64);
    let value = scope.root_nanbox_f64(value);
    let offset = to_byte_offset(offset_value);
    if kind.is_bigint() {
        // SetViewValue for a BigInt accessor: `ToBigInt(value)` (a Number throws
        // `TypeError`) runs before the bounds check, then the raw 8 bytes are
        // stored with the requested endianness (both kinds share the bit layout).
        let raw = to_bigint_raw_or_throw(value.get_nanbox_f64());
        let b = if little {
            raw.to_le_bytes()
        } else {
            raw.to_be_bytes()
        };
        let buf = unbox_buffer_ptr(buf_handle.get_nanbox_f64().to_bits()) as *mut BufferHeader;
        unsafe { write_bytes(buf, offset, &b) };
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let n = to_number(value.get_nanbox_f64());
    let buf = unbox_buffer_ptr(buf_handle.get_nanbox_f64().to_bits()) as *mut BufferHeader;
    unsafe { write_number(buf, offset, n, kind, little) };
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Shared receiver guard for the direct DataView accessor entries (#6386):
/// `Some(addr)` when `recv` is a NaN-boxed pointer to a registered DataView
/// with no own-prop shadow for `method_name` — i.e. when the specialized
/// helper may run without consulting the generic dispatch tower.
#[inline]
fn data_view_direct_receiver(recv: f64, method_name: &str) -> Option<usize> {
    let bits = recv.to_bits();
    if bits >> 48 != 0x7FFD {
        return None;
    }
    let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if !super::is_data_view(addr) {
        return None;
    }
    // The cell's own properties (`dv.getFloat64 = fn`) and a recorded
    // [[Prototype]] (`Object.setPrototypeOf(dv, p)`, a subclass instance) both
    // live in its bag: one ownership proof, then the two keys. Otherwise the
    // member is read from `%DataView.prototype%`, so the built-in runs only
    // while the program never wrote, deleted or relinked it (its shadow bit,
    // set-only): `DataView.prototype.getInt8 = f` takes the generic call.
    if !super::header::header_is_owned(addr) {
        return None;
    }
    // SAFETY: `addr` is a tracked, live DataView cell; its bag is null or a
    // live object.
    unsafe {
        let bag = super::store::bag(addr);
        if !bag.is_null()
            && (super::store::bag_holds(bag, method_name.as_bytes())
                || super::store::bag_holds(bag, super::store::PROTOTYPE_KEY))
        {
            return None;
        }
    }
    if !data_view_prototype_unwritten() {
        return None;
    }
    Some(addr)
}

/// `%DataView.prototype%` still holds exactly the runtime's members: not born
/// yet, or sealed at birth with its shadow bit clear.
#[inline]
fn data_view_prototype_unwritten() -> bool {
    let proto = crate::array::intrinsic_prototype_addr_if_bound(
        crate::object::BuiltinConstructorIdentity::DataView,
    ) as *const crate::ObjectHeader;
    if proto.is_null() {
        return true;
    }
    // SAFETY: a live realm intrinsic (born old, never moved); its meta record
    // is null or live.
    unsafe {
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(proto as *mut _));
        !meta.is_null()
            && (*meta).flags & crate::object::meta_flags::OBJECT_META_FLAG_SEALED_INTRINSIC != 0
            && (*proto).parent_class_id < crate::object::layout_desc::UNSHADOWED_WORD_END
    }
}

/// Cold fallback for the direct entries: a receiver whose static type said
/// `DataView` but which isn't one at runtime (reassigned variable, subclass
/// exotica, shadowed method) re-enters the generic dispatch tower under the
/// reconstructed method name, preserving its full semantics.
#[cold]
unsafe fn data_view_direct_fallback(recv: f64, method_name: &str, args: &[f64]) -> f64 {
    crate::object::js_native_call_method(
        recv,
        method_name.as_ptr() as *const i8,
        method_name.len(),
        args.as_ptr(),
        args.len(),
    )
}

/// Direct codegen entry for `dv.get<Kind>(byteOffset, littleEndian?)` on a
/// receiver statically typed `DataView` (#6386). Skips the generic
/// method-call tower (method-name interning, typed-feedback observation,
/// args-Vec + handle-scope setup, buffer/own-prop/registry dispatch ladder)
/// for the guarded common case. `little_value` is the RAW third argument
/// (TAG_UNDEFINED when absent — truthiness matches the generic path's
/// `args.len() >= 3 && truthy(args[2])`). `argc` is the source-level
/// argument count, forwarded so a fallback dispatch preserves the
/// callee-visible arity. With `DATA_VIEW_LOOKED_UP` in it, `recv` is a DataView
/// whose member was the builtin before the arguments ran.
#[unsafe(no_mangle)]
pub extern "C" fn js_data_view_get_direct(
    recv: f64,
    offset: f64,
    little_value: f64,
    kind_code: i32,
    argc: i32,
) -> f64 {
    let Some(kind) = DataViewKind::from_code(kind_code) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let mut name_buf = [0u8; 16];
    let method_name = data_view_method_name(&mut name_buf, "get", kind);
    let looked_up = argc & crate::codegen_abi::DATA_VIEW_LOOKED_UP != 0;
    if looked_up || data_view_direct_receiver(recv, method_name).is_some() {
        let little = crate::value::js_is_truthy(little_value) != 0;
        return js_data_view_get(recv, offset, kind, little);
    }
    let args = [offset, little_value];
    unsafe { data_view_direct_fallback(recv, method_name, &args[..(argc.clamp(0, 2) as usize)]) }
}

/// Direct codegen entry for `dv.set<Kind>(byteOffset, value, littleEndian?)`
/// — see [`js_data_view_get_direct`].
#[unsafe(no_mangle)]
pub extern "C" fn js_data_view_set_direct(
    recv: f64,
    offset: f64,
    value: f64,
    little_value: f64,
    kind_code: i32,
    argc: i32,
) -> f64 {
    let Some(kind) = DataViewKind::from_code(kind_code) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let mut name_buf = [0u8; 16];
    let method_name = data_view_method_name(&mut name_buf, "set", kind);
    let looked_up = argc & crate::codegen_abi::DATA_VIEW_LOOKED_UP != 0;
    if looked_up || data_view_direct_receiver(recv, method_name).is_some() {
        let little = crate::value::js_is_truthy(little_value) != 0;
        return js_data_view_set(recv, offset, value, kind, little);
    }
    let args = [offset, value, little_value];
    unsafe { data_view_direct_fallback(recv, method_name, &args[..(argc.clamp(0, 3) as usize)]) }
}

/// Assemble `get<Kind>`/`set<Kind>` in a stack buffer (no allocation on the
/// guard path, which needs the name for the own-prop shadow check).
#[inline]
fn data_view_method_name<'a>(buf: &'a mut [u8; 16], prefix: &str, kind: DataViewKind) -> &'a str {
    let suffix = kind.method_suffix();
    buf[..3].copy_from_slice(prefix.as_bytes());
    buf[3..3 + suffix.len()].copy_from_slice(suffix.as_bytes());
    // Both halves are ASCII literals.
    unsafe { std::str::from_utf8_unchecked(&buf[..3 + suffix.len()]) }
}

// Called from generated code — keep the exports alive under release/LTO.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_DATA_VIEW_GET_DIRECT: extern "C" fn(f64, f64, f64, i32, i32) -> f64 =
    js_data_view_get_direct;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_DATA_VIEW_SET_DIRECT: extern "C" fn(f64, f64, f64, f64, i32, i32) -> f64 =
    js_data_view_set_direct;

/// ToIntN/ToUintN: truncate toward zero then reduce modulo 2^bits. NaN and the
/// infinities map to 0 (per the abstract `ToNumber` → `ToIntegerOrInfinity`
/// step used by DataView setters).
#[inline]
pub(crate) fn wrap_to_u64(n: f64, bits: u32) -> u64 {
    debug_assert!((1..=64).contains(&bits));
    if !n.is_finite() {
        return 0;
    }
    // ToIntN / ToUintN: truncate, then reduce modulo 2^bits. `|t| mod 2^64`
    // is exact for every finite Number: below 2^64 the conversion is exact;
    // at or above it `|t|` is `m * 2^e` (53-bit `m`, `e > 11`), whose low 64
    // bits are `m << e` (0 once `e >= 64`). A saturating cast would be wrong
    // there (1e300 must give 0, not all ones).
    let truncated = n.trunc();
    let magnitude = truncated.abs();
    let low = if magnitude < 18_446_744_073_709_551_616.0 {
        magnitude as u64
    } else {
        let raw = magnitude.to_bits();
        let e = ((raw >> 52) & 0x7ff) as i64 - 1075;
        let m = (raw & ((1u64 << 52) - 1)) | (1u64 << 52);
        if e >= 64 { 0 } else { m << e }
    };
    let wrapped = if truncated < 0.0 {
        low.wrapping_neg()
    } else {
        low
    };
    if bits == 64 {
        wrapped
    } else {
        wrapped & ((1u64 << bits) - 1)
    }
}

/// `ToBigInt(value)` for a `setBigInt64`/`setBigUint64` write, returning the
/// BigInt's low 64 bits (the only ones an 8-byte slot holds; both signed and
/// unsigned share the bit layout). Per the ECMAScript `ToBigInt` operation, a
/// Number (incl. a NaN-boxed int32), `undefined`, `null`, and Symbols are NOT
/// convertible and throw a `TypeError`; BigInt passes through, Boolean and
/// String coerce.
fn to_bigint_raw_or_throw(value: f64) -> u64 {
    // Reuse the typed-array lane's complete ToBigInt implementation. In
    // particular, object values must run @@toPrimitive/valueOf/toString and
    // propagate abrupt completion before the DataView bounds check.
    let coerced = crate::typedarray_hook_slots::bigint::to_bigint_for_store(value);
    let bi = crate::value::JSValue::from_bits(coerced.to_bits()).as_bigint_ptr();
    let bi = crate::bigint::clean_bigint_ptr(bi);
    if bi.is_null() {
        return 0;
    }
    unsafe { (*bi).limbs[0] }
}

#[cfg(test)]
mod wrap_tests {
    use super::wrap_to_u64;

    /// ToInt8..ToUint32 reduce modulo 2^n for every finite Number (node:
    /// `setInt32(0, 1e300)` stores 0, not all ones).
    #[test]
    fn to_int_n_wraps_modulo_two_to_the_n_for_every_finite_number() {
        for bits in [8u32, 16, 32] {
            assert_eq!(wrap_to_u64(1e300, bits), 0);
            assert_eq!(wrap_to_u64(-1e300, bits), 0);
            assert_eq!(wrap_to_u64(3.4028234663852886e38, bits), 0);
            assert_eq!(wrap_to_u64(f64::NAN, bits), 0);
            assert_eq!(wrap_to_u64(f64::INFINITY, bits), 0);
            assert_eq!(wrap_to_u64(-1.0, bits), (1u64 << bits) - 1);
            assert_eq!(wrap_to_u64(-0.5, bits), 0);
        }
        assert_eq!(wrap_to_u64(4294967296.0 + 5.0, 32), 5);
        assert_eq!(wrap_to_u64(-4294967297.0, 32), 0xFFFF_FFFF);
        assert_eq!(wrap_to_u64(1.5, 8), 1);
        assert_eq!(wrap_to_u64(257.9, 8), 1);
        // 2^64 + 2^12 * 3 (exact Number): low 32 bits are 3 << 12.
        assert_eq!(wrap_to_u64(18_446_744_073_709_563_904.0, 32), 3 << 12);
        assert_eq!(
            wrap_to_u64(-18_446_744_073_709_563_904.0, 32),
            (3u64 << 12).wrapping_neg() & 0xFFFF_FFFF
        );
        // 2^63 and 2^62 + 2^40.
        assert_eq!(wrap_to_u64(9_223_372_036_854_775_808.0, 32), 0);
        assert_eq!(wrap_to_u64(4_611_687_117_937_967_104.0, 16), 0);
    }
}
