"use native"
import { alloc, arena, free, type Structs, u8, u32, type u64 } from "@perryts/native"

class Slot {
  key: u64 = 0n
  off: u32 = 0
  len: u32 = 0
  get end(): u32 { return this.off + this.len }
  moveTo(off: u32): void { this.off = off }
}

export function build(n: u32): u32 {
  using slots = alloc(Slot, n)
  const first = slots[0]
  first.key = 42n
  first.len = 16
  return first.end
}

// Leaves the block early, from inside a loop.
export function findKey(n: u32, key: u64): u32 {
  using slots = alloc(Slot, n)
  for (let i = 0; i < slots.length; i++) slots[i].key = BigInt(i) * 3n
  for (let i = 0; i < slots.length; i++) {
    if (slots[i].key === key) return i
  }
  return n
}

// Handed to the caller, who frees it.
function makeSlots(n: u32): Structs<Slot> {
  const slots = alloc(Slot, n)
  for (let i = 0; i < n; i++) {
    slots[i].off = i * 16
    slots[i].len = 16
  }
  return slots
}

export function elementsAreReferences(): boolean {
  using slots = alloc(Slot, 2)
  return slots[1] === slots[1] && slots[0] !== slots[1]
}

export function endAfterMove(index: u32, off: u32): u32 {
  const slots = makeSlots(8)
  slots[index].moveTo(off)
  const end = slots[index].end
  free(slots)
  return end
}

export function endOfNeighbour(index: u32, off: u32): u32 {
  const slots = makeSlots(8)
  slots[index].moveTo(off)
  const end = slots[index + 1].end
  free(slots)
  return end
}

export function totalLength(n: u32): u32 {
  const slots = makeSlots(n)
  let total: u32 = 0
  for (const slot of slots) total += slot.len
  free(slots)
  return total
}

let made: u32 = 0

class Counter {
  id: u32
  constructor() { this.id = made++ }
}

// The constructor runs once per element, in order.
export function lastId(n: u32): u32 {
  made = 0
  using counters = alloc(Counter, n)
  return counters[n - 1].id - counters[0].id
}

export function sumInArena(n: u32): u32 {
  using a = arena(4096)
  const slots = a.alloc(Slot, n)
  const weights = a.alloc(u32, n)
  for (let i = 0; i < n; i++) {
    slots[i].len = i
    weights[i] = 2
  }
  let sum = 0
  for (let i = 0; i < n; i++) sum += slots[i].len * weights[i]
  return sum
}

export function arraysInArena(): number {
  using a = arena(64)
  const x = a.alloc(u8, 3)
  const y = a.alloc(u32, 4)
  x.fill(255)
  let sum = y[0] + y[1] + y[2] + y[3]
  y.fill(7)
  sum += x[0] + x[1] + x[2]
  return sum + a.alloc(u8, 44).length + a.size
}

export function sieve(n: u32): u32 {
  const composite = alloc(u8, n)
  let primes: u32 = 0
  for (let i = 2; i < n; i++) {
    if (composite[i] !== 0) continue
    primes++
    for (let j = i * i; j < n; j += i) composite[j] = 1 satisfies u8
  }
  free(composite)
  return primes
}
