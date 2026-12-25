import { blockAt, bufferAddress, forget, holdsAddresses, structAddress, structAt } from "./addresses.ts"
import { f32, f64, i16, i32, i64, i8, u16, u32, u64, u8 } from "./numbers.ts"

/** A class whose fields describe a struct. Its constructor takes no arguments. */
export type Struct<T extends object> = new () => T

/** Structs side by side in memory. Change their fields; the structs stay in place. */
export interface Structs<T extends object> extends Iterable<T> {
  readonly length: number
  readonly [index: number]: T
}

type NumberArray =
  | Uint8Array | Uint16Array | Uint32Array | BigUint64Array
  | Int8Array | Int16Array | Int32Array | BigInt64Array
  | Float32Array | Float64Array

type NumberArrayClass = {
  readonly BYTES_PER_ELEMENT: number
  new (length: number): NumberArray
  new (buffer: ArrayBufferLike, byteOffset: number, length: number): NumberArray
}

function numberArrayClass(type: unknown): NumberArrayClass | undefined {
  switch (type) {
    case u8: return Uint8Array
    case u16: return Uint16Array
    case u32: return Uint32Array
    case u64: return BigUint64Array
    case i8: return Int8Array
    case i16: return Int16Array
    case i32: return Int32Array
    case i64: return BigInt64Array
    case f32: return Float32Array
    case f64: return Float64Array
    default: return undefined
  }
}

function makeStructs(type: unknown, length: number): object[] {
  if (typeof type !== "function") throw new TypeError("expected a class or a number type such as u32")
  const create = type as Struct<object>
  const structs: object[] = []
  for (let i = 0; i < length; i++) structs.push(new create())
  return structs
}

function disposable<T extends object>(memory: T): T & Disposable {
  Object.defineProperty(memory, Symbol.dispose, { value: () => free(memory) })
  return memory as T & Disposable
}

// Typed arrays share their class with arrays that `alloc` did not make, so the
// overloads name each one: `alloc(u32, n)` is a real `Uint32Array`.
/** Allocates `length` numbers or structs side by side. Release with `using` or `free`. */
export function alloc(type: typeof u8, length: number): Uint8Array<ArrayBuffer> & Disposable
export function alloc(type: typeof u16, length: number): Uint16Array<ArrayBuffer> & Disposable
export function alloc(type: typeof u32, length: number): Uint32Array<ArrayBuffer> & Disposable
export function alloc(type: typeof u64, length: number): BigUint64Array<ArrayBuffer> & Disposable
export function alloc(type: typeof i8, length: number): Int8Array<ArrayBuffer> & Disposable
export function alloc(type: typeof i16, length: number): Int16Array<ArrayBuffer> & Disposable
export function alloc(type: typeof i32, length: number): Int32Array<ArrayBuffer> & Disposable
export function alloc(type: typeof i64, length: number): BigInt64Array<ArrayBuffer> & Disposable
export function alloc(type: typeof f32, length: number): Float32Array<ArrayBuffer> & Disposable
export function alloc(type: typeof f64, length: number): Float64Array<ArrayBuffer> & Disposable
export function alloc<T extends object>(type: Struct<T>, length: number): Structs<T> & Disposable
export function alloc(type: unknown, length: number): object {
  const count = u32(length)
  const numbers = numberArrayClass(type)
  if (numbers !== undefined) return disposable(new numbers(count))
  return Object.freeze(disposable(makeStructs(type, count)))
}

/** Memory for many allocations that are all released together. */
export class Arena implements Disposable {
  readonly size: u32
  #used = 0
  #buffer: ArrayBuffer | null = null
  #structs: object[][] = []
  #freed = false

  constructor(size: number) {
    this.size = u32(size)
  }

  alloc(type: typeof u8, length: number): Uint8Array<ArrayBuffer>
  alloc(type: typeof u16, length: number): Uint16Array<ArrayBuffer>
  alloc(type: typeof u32, length: number): Uint32Array<ArrayBuffer>
  alloc(type: typeof u64, length: number): BigUint64Array<ArrayBuffer>
  alloc(type: typeof i8, length: number): Int8Array<ArrayBuffer>
  alloc(type: typeof i16, length: number): Int16Array<ArrayBuffer>
  alloc(type: typeof i32, length: number): Int32Array<ArrayBuffer>
  alloc(type: typeof i64, length: number): BigInt64Array<ArrayBuffer>
  alloc(type: typeof f32, length: number): Float32Array<ArrayBuffer>
  alloc(type: typeof f64, length: number): Float64Array<ArrayBuffer>
  alloc<T extends object>(type: Struct<T>, length: number): Structs<T>
  alloc(type: unknown, length: number): object {
    if (this.#freed) throw new Error("the arena was freed")
    const count = u32(length)
    const numbers = numberArrayClass(type)
    if (numbers === undefined) {
      // JavaScript cannot tell how many bytes a struct takes, so only numbers
      // count towards the size here.
      const structs = makeStructs(type, count)
      this.#structs.push(structs)
      return Object.freeze(structs)
    }
    const width = numbers.BYTES_PER_ELEMENT
    const start = Math.ceil(this.#used / width) * width
    const end = start + count * width
    if (end > this.size) throw new RangeError(`the arena is full: ${end} bytes needed, ${this.size} available`)
    this.#used = end
    this.#buffer ??= new ArrayBuffer(this.size)
    return new numbers(this.#buffer, start, count)
  }

  [Symbol.dispose](): void {
    this.#freed = true
    if (this.#buffer !== null) forget(this.#buffer)
    for (const structs of this.#structs) forgetStructs(structs)
    this.#buffer = null
    this.#structs = []
  }
}

/** Reserves `size` bytes. Release them with `using` or `free`. */
export function arena(size: number): Arena {
  return new Arena(size)
}

function forgetStructs(structs: readonly object[]): void {
  if (!holdsAddresses()) return
  for (const struct of structs) forget(struct)
}

/**
 * Releases what `new`, `alloc` or `arena` made. With a garbage collector the
 * memory itself is collected as usual; only addresses given out for it end here.
 */
export function free(memory: object): void {
  if (memory instanceof Arena) memory[Symbol.dispose]()
  else if (Array.isArray(memory)) forgetStructs(memory)
  else if (ArrayBuffer.isView(memory)) forget(memory.buffer)
  else forget(memory)
}

/**
 * The address of a struct or an array. The memory stays alive until `free`,
 * even when nothing else refers to it.
 */
export function addressOf(memory: object): u64 {
  if (ArrayBuffer.isView(memory)) return bufferAddress(memory.buffer) + BigInt(memory.byteOffset)
  if (Array.isArray(memory)) {
    if (memory.length === 0) throw new RangeError("an empty array has no address")
    return structAddress(memory[0])
  }
  return structAddress(memory)
}

/** The struct, or `length` numbers, at an address that came from `addressOf`. */
export function fromAddress(type: typeof u8, address: u64, length: number): Uint8Array
export function fromAddress(type: typeof u16, address: u64, length: number): Uint16Array
export function fromAddress(type: typeof u32, address: u64, length: number): Uint32Array
export function fromAddress(type: typeof u64, address: u64, length: number): BigUint64Array
export function fromAddress(type: typeof i8, address: u64, length: number): Int8Array
export function fromAddress(type: typeof i16, address: u64, length: number): Int16Array
export function fromAddress(type: typeof i32, address: u64, length: number): Int32Array
export function fromAddress(type: typeof i64, address: u64, length: number): BigInt64Array
export function fromAddress(type: typeof f32, address: u64, length: number): Float32Array
export function fromAddress(type: typeof f64, address: u64, length: number): Float64Array
export function fromAddress<T extends object>(type: Struct<T>, address: u64): T
export function fromAddress(type: unknown, address: u64, length = 0): object {
  const numbers = numberArrayClass(type)
  if (numbers !== undefined) {
    const block = blockAt(address)
    if (block === undefined) throw new RangeError(`no numbers at address ${address}`)
    // The typed array itself rejects a bad alignment or length.
    return new numbers(block.buffer, Number(address - block.start), u32(length))
  }
  if (typeof type !== "function") throw new TypeError("expected a class or a number type such as u32")
  const struct = structAt(address)
  if (struct === undefined) throw new RangeError(`no struct at address ${address}`)
  if (!(struct instanceof type)) throw new TypeError(`the struct at address ${address} is not a ${type.name}`)
  return struct
}
