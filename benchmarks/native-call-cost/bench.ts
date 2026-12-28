"use native"
// The library whose calls are timed. bench.c has the same functions by hand;
// callcost.sh builds both and compares them.
import {
  alloc, free, u32, type Arena, type Structs, type f32, type i16, type u8, type u64,
} from "@perryts/native"

export const LIMIT = 64

class Item { value: u32 = 0; next: Item | null = null }
class Point { x: number = 0; y: number = 0; id: u32 = 0 }
class Series {
  values: Uint32Array
  count: u32 = 0
  constructor(room: u32) { this.values = alloc(u32, room) }
}

// Numbers.
export function addU32(a: u32, b: u32): u32 { return (a + b) >>> 0 }
export function addU8(a: u8, b: u8): u8 { return (a + b) & 255 }
export function subI16(a: i16, b: i16): i16 { return (a - b) << 16 >> 16 }
export function negate(x: boolean): boolean { return !x }
export function isOdd(x: u32): boolean { return (x & 1) === 1 }
export function mulU64(a: u64, b: u64): u64 { return BigInt.asUintN(64, a * b) }
export function mulAdd(a: number, b: number): number { return a * b + 1 }
export function scaleF32(x: f32, by: f32): f32 { return Math.fround(x * by) }
export function limit(): u32 { return LIMIT }

// Objects.
export function itemValue(item: Item): u32 { return item.value }
export function itemSet(item: Item, value: u32): void { item.value = value }
export function itemNext(item: Item): Item | null { return item.next }
export function valueOrZero(item: Item | null): u32 { return item === null ? 0 : item.value }
export function itemInArena(item: Item, memory: Arena): Item | null { return item.next }
export function itemNew(value: u32): Item {
  const item = new Item()
  item.value = value
  return item
}
export function itemFree(item: Item): void { free(item) }

// Arrays of the caller.
export function first(values: Uint32Array): u32 { return values[0] }
export function sum(values: Uint32Array): u32 {
  let total: u32 = 0
  for (let i = 0; i < values.length; i++) total = (total + values[i]) >>> 0
  return total
}
export function hash(bytes: Uint8Array, seed: u32): u32 {
  let state: u32 = seed
  for (let i = 0; i < bytes.length; i++) state = Math.imul(state ^ bytes[i], 16777619) >>> 0
  return state
}
export function fillSquares(out: Uint32Array, from: u32): void {
  for (let i = 0; i < out.length; i++) out[i] = Math.imul(from + i, from + i) >>> 0
}
export function pointId(points: Structs<Point>, at: u32): u32 { return points[at].id }
export function pointsArea(points: Structs<Point>): number {
  let area = 0
  for (let i = 0; i < points.length; i++) area += points[i].x * points[i].y
  return area
}

// An array as a field.
export function seriesNew(room: u32): Series { return new Series(room) }
export function seriesFree(series: Series): void {
  free(series.values)
  free(series)
}
export function seriesAt(series: Series, at: u32): u32 { return series.values[at] }
export function seriesAdd(series: Series, value: u32): boolean {
  if (series.count >= series.values.length) return false
  series.values[series.count] = value
  series.count++
  return true
}
export function seriesTotal(series: Series): u32 {
  let total: u32 = 0
  for (let i = 0; i < series.count; i++) total = (total + series.values[i]) >>> 0
  return total
}
