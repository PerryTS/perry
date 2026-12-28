// Checked by `tsc` and never run: what `alloc` and `fromAddress` return for each
// type of number.
import { alloc, arena, f32, f64, fromAddress, i16, i32, i64, i8, u16, u32, u64, u8 } from "@perryts/native"

type Same<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false
function check<_ extends true>(): void {}

export function arrays(): void {
  const all = {
    u8: alloc(u8, 1), u16: alloc(u16, 1), u32: alloc(u32, 1), u64: alloc(u64, 1),
    i8: alloc(i8, 1), i16: alloc(i16, 1), i32: alloc(i32, 1), i64: alloc(i64, 1),
    f32: alloc(f32, 1), f64: alloc(f64, 1),
  }
  check<Same<typeof all, {
    u8: Uint8Array<ArrayBuffer> & Disposable
    u16: Uint16Array<ArrayBuffer> & Disposable
    u32: Uint32Array<ArrayBuffer> & Disposable
    u64: BigUint64Array<ArrayBuffer> & Disposable
    i8: Int8Array<ArrayBuffer> & Disposable
    i16: Int16Array<ArrayBuffer> & Disposable
    i32: Int32Array<ArrayBuffer> & Disposable
    i64: BigInt64Array<ArrayBuffer> & Disposable
    f32: Float32Array<ArrayBuffer> & Disposable
    f64: Float64Array<ArrayBuffer> & Disposable
  }>>()
}

export function inArenas(address: u64): void {
  using memory = arena(64)
  const words: Uint32Array = memory.alloc(u32, 2)
  const doubles: Float64Array = memory.alloc(f64, 2)
  const signed: BigInt64Array = memory.alloc(i64, 2)
  const at: Uint32Array = fromAddress(u32, address, 2)
  const wide: BigInt64Array = fromAddress(i64, address, 2)
  void [words, doubles, signed, at, wide]
}

export function numbers(): void {
  // The types themselves stay plain numbers and bigints.
  check<Same<u32, number>>()
  check<Same<i64, bigint>>()
  const sum: u32 = u8(1) + u32(2)
  void sum
}
