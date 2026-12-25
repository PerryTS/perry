import { alloc, arena, f32, f64, free, i8, i16, i32, i64, u8, u16, u32, u64 } from "@perryts/native"
import { check, equal } from "./check.ts"
import {
  arraysInArena, build, elementsAreReferences, endAfterMove, endOfNeighbour, findKey, lastId, sieve, sumInArena,
  totalLength,
} from "./programs/slots.ts"
import { createStack, destroyStack, pop, push, stackSize } from "./programs/stack.ts"

class Slot {
  off: u32 = 0
  len: u32 = 0
  get end(): u32 { return this.off + this.len }
  moveTo(off: u32): void { this.off = off }
}

class Counter {
  static made = 0
  id: u32
  constructor() { this.id = Counter.made++ }
}

function testStack(): void {
  const stack = createStack()
  for (let i = 1n; i <= 100n; i++) push(stack, i * i)
  equal("stack: size after push", stackSize(stack), 100)
  equal("stack: last in, first out", pop(stack), 10000n)
  equal("stack: the one before", pop(stack), 9801n)
  equal("stack: size after pop", stackSize(stack), 98)
  destroyStack(stack)
  const empty = createStack()
  equal("stack: pop on an empty stack", pop(empty), 0n)
  destroyStack(empty)
}

function testStructs(): void {
  equal("structs: written through a reference", build(4), 16)
  equal("structs: return out of a using block", findKey(100, 150n), 50)
  equal("structs: using block without a match", findKey(100, 151n), 100)

  check("structs: references to elements", elementsAreReferences())
  equal("structs: a method through a reference", endAfterMove(3, 100), 116)
  equal("structs: its neighbour stays", endOfNeighbour(3, 100), 80)
  equal("structs: a sum over all", totalLength(8), 128)
  equal("structs: a constructor per element", lastId(5), 4)

  const slots = alloc(Slot, 8)
  for (let i = 0; i < 8; i++) {
    slots[i].off = i * 16
    slots[i].len = 16
  }
  equal("structs: length", slots.length, 8)
  check("structs: an element is a reference", slots[3] === slots[3])
  check("structs: elements are separate", slots[3] !== slots[4])
  check("structs: elements are instances", slots[3] instanceof Slot)
  equal("structs: getter", slots[3].end, 64)
  slots[3].moveTo(100)
  equal("structs: method", slots[3].end, 116)
  equal("structs: neighbour unchanged", slots[4].end, 80)
  let total = 0
  for (const slot of slots) total += slot.len
  equal("structs: for-of", total, 128)
  free(slots)

  using none = alloc(Slot, 0)
  equal("structs: length 0", none.length, 0)

  const before = Counter.made
  using counters = alloc(Counter, 5)
  equal("structs: the constructor runs once per element", Counter.made - before, 5)
  equal("structs: in order", counters[4].id - counters[0].id, 4)
}

function testNumberArrays(): void {
  using a = alloc(u8, 3)
  using b = alloc(u16, 3)
  using c = alloc(u32, 3)
  using d = alloc(u64, 3)
  using e = alloc(i8, 3)
  using f = alloc(i16, 3)
  using g = alloc(i32, 3)
  using h = alloc(i64, 3)
  using x = alloc(f32, 3)
  using y = alloc(f64, 3)
  check("numbers: u8 is a Uint8Array", a instanceof Uint8Array)
  check("numbers: u16 is a Uint16Array", b instanceof Uint16Array)
  check("numbers: u32 is a Uint32Array", c instanceof Uint32Array)
  check("numbers: u64 is a BigUint64Array", d instanceof BigUint64Array)
  check("numbers: i8 is an Int8Array", e instanceof Int8Array)
  check("numbers: i16 is an Int16Array", f instanceof Int16Array)
  check("numbers: i32 is an Int32Array", g instanceof Int32Array)
  check("numbers: i64 is a BigInt64Array", h instanceof BigInt64Array)
  check("numbers: f32 is a Float32Array", x instanceof Float32Array)
  check("numbers: f64 is a Float64Array", y instanceof Float64Array)
  equal("numbers: length", c.length, 3)
  equal("numbers: starts at 0", c[0] + c[1] + c[2], 0)
  equal("numbers: starts at 0n", d[0] + d[1] + d[2], 0n)
  c[1] = 4294967295
  d[1] = 18446744073709551615n
  h[2] = -1n
  equal("numbers: u32 round trip", c[1], 4294967295)
  equal("numbers: u64 round trip", d[1], 18446744073709551615n)
  equal("numbers: i64 round trip", h[2], -1n)
  x[1] = 0.1
  y[1] = 0.1
  equal("numbers: f32 rounds in memory", x[1], f32(0.1))
  equal("numbers: f64 round trip", y[1], 0.1)
  equal("numbers: neighbour unchanged", c[2], 0)
  equal("numbers: a program with u8", sieve(1000), 168)
}

function testArena(): void {
  equal("arena: structs and numbers", sumInArena(10), 90)
  equal("arena: arrays side by side", arraysInArena(), 873)
  using a = arena(64)
  const x = a.alloc(u8, 3)
  const y = a.alloc(u32, 4)
  x.fill(255)
  equal("arena: starts at 0", y[0] + y[1] + y[2] + y[3], 0)
  y.fill(7)
  equal("arena: arrays do not overlap", x[0] + x[1] + x[2], 765)
  equal("arena: fits exactly", a.alloc(u8, 44).length, 44)

  using floats = arena(24)
  const small = floats.alloc(f32, 1)
  const wide = floats.alloc(f64, 2)
  small[0] = 1.5
  wide[0] = 2.5
  equal("arena: floats", small[0] + wide[0] + wide[1], 4)

  const kept = arena(16)
  equal("arena: freed by hand", kept.alloc(u64, 2).length, 2)
  free(kept)
}

function testUsing(): void {
  const log: string[] = []
  const watch = (name: string) => ({ [Symbol.dispose]() { log.push(name) } })
  {
    using first = watch("first")
    using slots = alloc(Slot, 2)
    using numbers = alloc(u32, 2)
    using last = watch("last")
    log.push(`body ${slots.length + numbers.length}`)
  }
  equal("using: order around arrays", log.join(", "), "body 4, last, first")

  let caught = ""
  try {
    using slots = alloc(Slot, 2)
    slots[0].len = 1
    throw new Error("from the body")
  } catch (e) {
    caught = (e as Error).message
  }
  equal("using: an error passes through", caught, "from the body")
}

export function testMemory(): void {
  testStack()
  testStructs()
  testNumberArrays()
  testArena()
  testUsing()
}
