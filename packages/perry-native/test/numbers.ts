import { f32, f64, i8, i16, i32, i64, u8, u16, u32, u64 } from "@perryts/native"
import { equal, throws } from "./check.ts"

type Small = (value: number | bigint) => number
type Wide = (value: number | bigint) => bigint

function small(name: string, convert: Small, min: number, max: number): void {
  equal(`${name} keeps its smallest value`, convert(min), min)
  equal(`${name} keeps its largest value`, convert(max), max)
  equal(`${name} takes a bigint`, convert(BigInt(max)), max)
  equal(`${name} turns -0 into 0`, convert(-0), 0)
  throws(`${name} rejects one below`, RangeError, () => { convert(min - 1) })
  throws(`${name} rejects one above`, RangeError, () => { convert(max + 1) })
  throws(`${name} rejects a bigint above`, RangeError, () => { convert(BigInt(max) + 1n) })
  throws(`${name} rejects a huge bigint`, RangeError, () => { convert(1n << 64n) })
  throws(`${name} rejects a fraction`, RangeError, () => { convert(0.5) })
  throws(`${name} rejects NaN`, RangeError, () => { convert(NaN) })
  throws(`${name} rejects Infinity`, RangeError, () => { convert(Infinity) })
  throws(`${name} rejects a string`, TypeError, () => { convert("1" as unknown as number) })
  throws(`${name} rejects undefined`, TypeError, () => { convert(undefined as unknown as number) })
}

function wide(name: string, convert: Wide, min: bigint, max: bigint): void {
  equal(`${name} keeps its smallest value`, convert(min), min)
  equal(`${name} keeps its largest value`, convert(max), max)
  equal(`${name} takes a number`, convert(4294967296), 4294967296n)
  equal(`${name} turns -0 into 0n`, convert(-0), 0n)
  equal(`${name} takes the largest safe integer`, convert(9007199254740991), 9007199254740991n)
  throws(`${name} rejects one below`, RangeError, () => { convert(min - 1n) })
  throws(`${name} rejects one above`, RangeError, () => { convert(max + 1n) })
  throws(`${name} rejects an unsafe number`, RangeError, () => { convert(9007199254740992) })
  throws(`${name} rejects a fraction`, RangeError, () => { convert(0.5) })
  throws(`${name} rejects NaN`, RangeError, () => { convert(NaN) })
  throws(`${name} rejects a string`, TypeError, () => { convert("1" as unknown as bigint) })
}

function float(name: string, convert: (value: number) => number, max: number): void {
  equal(`${name} keeps its largest value`, convert(max), max)
  equal(`${name} keeps its smallest value`, convert(-max), -max)
  equal(`${name} keeps a fraction`, convert(0.5), 0.5)
  equal(`${name} keeps -0`, convert(-0), -0)
  throws(`${name} rejects NaN`, RangeError, () => { convert(NaN) })
  throws(`${name} rejects Infinity`, RangeError, () => { convert(-Infinity) })
  throws(`${name} rejects a string`, TypeError, () => { convert("1" as unknown as number) })
  throws(`${name} rejects a bigint`, TypeError, () => { convert(1n as unknown as number) })
}

export function testNumbers(): void {
  small("u8", u8, 0, 255)
  small("u16", u16, 0, 65535)
  small("u32", u32, 0, 4294967295)
  small("i8", i8, -128, 127)
  small("i16", i16, -32768, 32767)
  small("i32", i32, -2147483648, 2147483647)
  wide("u64", u64, 0n, 18446744073709551615n)
  wide("i64", i64, -9223372036854775808n, 9223372036854775807n)
  float("f32", f32, 3.4028234663852886e38)
  float("f64", f64, 1.7976931348623157e308)
  equal("f32 rounds to 32 bits", f32(0.1), 0.10000000149011612)
  equal("f64 does not round", f64(0.1), 0.1)
  throws("f32 rejects a value too large", RangeError, () => { f32(1e39) })
}
