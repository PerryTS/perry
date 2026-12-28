"use native"
import {
  alloc, free, u32, type Structs, type f32, type i8, type i16, type i32, type i64, type u8,
  type u16, type u64,
} from "@perryts/native"

export const LIMIT = 64
export const MASK: u64 = 18446744073709551615n
export const HALF = 0.5

class Point { x: number = 0; y: number = 0; id: u32 = 0 }
class Item { value: i32 = 0; next: Item | null = null }
class Stack { top: Item | null = null; size: u32 = 0 }
class Row {
  a: u8 = 1; b: u16 = 2; c: u32 = 3; d: u64 = 4n
  e: i8 = -1; f: i16 = -2; g: i32 = -3; h: i64 = -4n
  i: f32 = 0.5; j: number = 0.25; ok: boolean = false
}
class Series {
  values: Uint32Array
  count: u32 = 0
  constructor(room: u32) { this.values = alloc(u32, room) }
}
let count: u32 = 0

export function addU8(a: u8, b: u8): u8 { return (a + b) & 255 }
export function addU16(a: u16, b: u16): u16 { return (a + b) & 65535 }
export function addU32(a: u32, b: u32): u32 { return (a + b) >>> 0 }
export function subI8(a: i8, b: i8): i8 { return (a - b) << 24 >> 24 }
export function subI16(a: i16, b: i16): i16 { return (a - b) << 16 >> 16 }
export function subI32(a: i32, b: i32): i32 { return (a - b) | 0 }
export function mulU64(a: u64, b: u64): u64 { return BigInt.asUintN(64, a * b) }
export function subI64(a: i64, b: i64): i64 { return BigInt.asIntN(64, a - b) }
export function scaleF32(x: f32, by: f32): f32 { return Math.fround(x * by) }
export function distance(a: number, b: number): number { return Math.sqrt(a * a + b * b) }
export function negate(x: boolean): boolean { return !x }
export function isOdd(x: u32): boolean { return (x & 1) === 1 }
export function limit(): u32 { return LIMIT }

export function rowNew(seed: u32): Row {
  const row = new Row()
  row.c = seed
  return row
}
export function rowStep(row: Row): void {
  row.a = (row.a + 1) & 255
  row.b = (row.b * 3) & 65535
  row.c = (row.c + row.b) >>> 0
  row.d = BigInt.asUintN(64, row.d * 6364136223846793005n + 1442695040888963407n)
  row.e = (row.e - 1) << 24 >> 24
  row.f = (row.f * 3) << 16 >> 16
  row.g = (row.g - row.c) | 0
  row.h = BigInt.asIntN(64, row.h - row.d)
  row.i = Math.fround(row.i * 1.5)
  row.j = row.j + row.i
  row.ok = !row.ok
}
export function rowSum(row: Row): number {
  return row.a + row.b + row.c + row.e + row.f + row.g + row.i + row.j + (row.ok ? 1 : 0)
}
export function rowWide(row: Row): u64 { return row.d }
export function rowLow(row: Row): i64 { return row.h }
export function rowFree(row: Row): void { free(row) }

export function stackNew(): Stack { return new Stack() }
export function stackPush(stack: Stack, value: i32): void {
  const item = new Item()
  item.value = value
  item.next = stack.top
  stack.top = item
  stack.size++
}
export function stackPop(stack: Stack): i32 {
  const item = stack.top
  if (item === null) return 0
  const value = item.value
  stack.top = item.next
  stack.size--
  free(item)
  return value
}
export function stackSum(stack: Stack): number {
  let sum = 0
  for (let item: Item | null = stack.top; item !== null; item = item.next) sum += item.value
  return sum
}
export function stackSize(stack: Stack | null): u32 { return stack === null ? 0 : stack.size }
export function stackFree(stack: Stack): void {
  while (stack.top !== null) stackPop(stack)
  free(stack)
}

export function fillSquares(out: Uint32Array, from: u32): void {
  for (let i = 0; i < out.length; i++) out[i] = Math.imul(from + i, from + i) >>> 0
}
export function fillBytes(out: Uint8Array, seed: u32): u32 {
  let state: u32 = seed
  let sum: u32 = 0
  for (let i = 0; i < out.length; i++) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0
    out[i] = state >>> 24
    sum = (sum + out[i]) >>> 0
  }
  return sum
}
export function pointsMove(points: Structs<Point>, by: number): number {
  let sum = 0
  for (let i = 0; i < points.length; i++) {
    points[i].x = points[i].x + by
    points[i].y = points[i].y - by
    points[i].id = i
    sum += points[i].x * points[i].y
  }
  return sum
}

export function seriesNew(room: u32): Series { return new Series(room) }
export function seriesAdd(series: Series, value: u32): boolean {
  if (series.count >= series.values.length) return false
  series.values[series.count] = value
  series.count++
  return true
}
export function seriesTotal(series: Series): number {
  let total = 0
  for (let i = 0; i < series.count; i++) total += series.values[i]
  return total
}
export function seriesFree(series: Series): void {
  free(series.values)
  free(series)
}

export function countAdd(by: u32): u32 {
  count = (count + by) >>> 0
  return count
}
export function countRead(): u32 { return count }
