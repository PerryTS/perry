// JavaScript objects have no address, so this file hands out stand-ins: unique,
// aligned, and held together with their object until it is freed.

const ALIGN = 16n

interface Block {
  start: bigint
  size: bigint
  buffer: ArrayBufferLike
}

let next = 0x10000n
const addresses = new Map<object, bigint>()
const structs = new Map<bigint, object>()
const blocks: Block[] = [] // sorted by start

function reserve(size: bigint): bigint {
  const start = next
  // The extra unit keeps the end of one block apart from the start of the next.
  next += (size / ALIGN + 2n) * ALIGN
  return start
}

export function bufferAddress(buffer: ArrayBufferLike): bigint {
  const known = addresses.get(buffer)
  if (known !== undefined) return known
  const size = BigInt(buffer.byteLength)
  const start = reserve(size)
  addresses.set(buffer, start)
  blocks.push({ start, size, buffer })
  return start
}

export function structAddress(struct: object): bigint {
  const known = addresses.get(struct)
  if (known !== undefined) return known
  const start = reserve(0n)
  addresses.set(struct, start)
  structs.set(start, struct)
  return start
}

export function structAt(address: bigint): object | undefined {
  return structs.get(address)
}

function blockIndex(address: bigint): number {
  let low = 0
  let high = blocks.length
  while (low < high) {
    const middle = (low + high) >>> 1
    if (blocks[middle].start <= address) low = middle + 1
    else high = middle
  }
  return low - 1
}

export function blockAt(address: bigint): Block | undefined {
  const block = blocks[blockIndex(address)]
  return block !== undefined && address <= block.start + block.size ? block : undefined
}

export function forget(memory: object): void {
  const address = addresses.get(memory)
  if (address === undefined) return
  addresses.delete(memory)
  if (!structs.delete(address)) blocks.splice(blockIndex(address), 1)
}

export function holdsAddresses(): boolean {
  return addresses.size > 0
}
