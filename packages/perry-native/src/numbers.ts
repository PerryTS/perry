export type u8 = number
export type u16 = number
export type u32 = number
export type i8 = number
export type i16 = number
export type i32 = number
export type f32 = number
export type f64 = number
export type u64 = bigint
export type i64 = bigint

// For the types only: `u8` and `u32` are functions with the same parameters and
// result, and without a difference `alloc(u32, n)` would be typed as the first
// overload, a `Uint8Array`. Nothing of this exists when the program runs.
export declare namespace u8 { const array: Uint8Array | undefined }
export declare namespace u16 { const array: Uint16Array | undefined }
export declare namespace u32 { const array: Uint32Array | undefined }
export declare namespace u64 { const array: BigUint64Array | undefined }
export declare namespace i8 { const array: Int8Array | undefined }
export declare namespace i16 { const array: Int16Array | undefined }
export declare namespace i32 { const array: Int32Array | undefined }
export declare namespace i64 { const array: BigInt64Array | undefined }
export declare namespace f32 { const array: Float32Array | undefined }
export declare namespace f64 { const array: Float64Array | undefined }

function small(name: string, value: number | bigint, min: number, max: number): number {
  if (typeof value !== "number" && typeof value !== "bigint") {
    throw new TypeError(`${name} needs a number or a bigint`)
  }
  // A bigint too large for a number rounds to one that is still out of range.
  const n = Number(value)
  if (!Number.isInteger(n) || n < min || n > max) {
    throw new RangeError(`${value} does not fit in ${name}`)
  }
  return n + 0 // -0 becomes 0
}

function wide(name: string, value: number | bigint, min: bigint, max: bigint): bigint {
  if (typeof value === "number") {
    if (!Number.isSafeInteger(value)) {
      throw new RangeError(`${value} does not convert to ${name} exactly`)
    }
  } else if (typeof value !== "bigint") {
    throw new TypeError(`${name} needs a number or a bigint`)
  }
  const n = BigInt(value)
  if (n < min || n > max) throw new RangeError(`${value} does not fit in ${name}`)
  return n
}

function float(name: string, value: number, result: number): number {
  if (typeof value !== "number") throw new TypeError(`${name} needs a number`)
  if (!Number.isFinite(result)) throw new RangeError(`${value} does not fit in ${name}`)
  return result
}

/** Checked conversions: they throw a `RangeError` when the value does not fit. */
export function u8(value: number | bigint): u8 { return small("u8", value, 0, 255) }
export function u16(value: number | bigint): u16 { return small("u16", value, 0, 65535) }
export function u32(value: number | bigint): u32 { return small("u32", value, 0, 4294967295) }
export function i8(value: number | bigint): i8 { return small("i8", value, -128, 127) }
export function i16(value: number | bigint): i16 { return small("i16", value, -32768, 32767) }
export function i32(value: number | bigint): i32 { return small("i32", value, -2147483648, 2147483647) }
export function u64(value: number | bigint): u64 { return wide("u64", value, 0n, 18446744073709551615n) }
export function i64(value: number | bigint): i64 {
  return wide("i64", value, -9223372036854775808n, 9223372036854775807n)
}
/** Rounds to 32 bits. Throws a `RangeError` for NaN, infinity and values too large. */
export function f32(value: number): f32 { return float("f32", value, Math.fround(value)) }
/** Throws a `RangeError` for NaN and infinity. */
export function f64(value: number): f64 { return float("f64", value, value) }
