import { addressOf, alloc, arena, f32, free, fromAddress, u8, u32, u64 } from "@perryts/native"
import { check, equal } from "./check.ts"
import { evict, isLoaded, load, loaded, onDisk, pageAt, pageId, release } from "./programs/tagged.ts"

class Slot {
  len: u32 = 0
}

function testTagged(): void {
  const page = load(7)
  const ref = loaded(page)
  check("tagged: an address", ref !== 0n)
  equal("tagged: stays the same", loaded(page), ref)
  equal("tagged: leaves the low bits for tags", ref & 7n, 0n)
  check("tagged: leads back to the object", pageAt(ref) === page)
  const other = load(8)
  check("tagged: differs between objects", loaded(other) !== ref)
  release(other)
  check("tagged: loaded", isLoaded(ref))
  equal("tagged: id through the address", pageId(ref), 7)
  const out = evict(ref)
  check("tagged: on disk", !isLoaded(out))
  equal("tagged: id from the bits", pageId(out), 7)
  equal("tagged: same as built directly", out, onDisk(7))
}

export function testAddresses(): void {
  testTagged()
  const page = new Slot()
  const at = addressOf(page)
  equal("address: a bigint", typeof at, "bigint")
  check("address: not null", at !== 0n)
  equal("address: stays the same", addressOf(page), at)
  equal("address: leaves the low bits for tags", at & 7n, 0n)
  check("address: leads back to the object", fromAddress(Slot, at) === page)
  const other = new Slot()
  check("address: differs between objects", addressOf(other) !== at)
  free(other)
  free(page)

  {
    using slots = alloc(Slot, 4)
    slots[0].len = 5
    equal("address: an array starts at its first element", addressOf(slots), addressOf(slots[0]))
    equal("address: first element", fromAddress(Slot, addressOf(slots)).len, 5)
    check("address: other element", fromAddress(Slot, addressOf(slots[2])) === slots[2])
  }
  {
    using numbers = alloc(u32, 8)
    for (let i = 0; i < 8; i++) numbers[i] = i * 10
    const base = addressOf(numbers)
    equal("address: aligned for its type", base & 3n, 0n)
    const tail = fromAddress(u32, base + 12n, 5)
    equal("address: numbers from an offset", tail[0], 30)
    equal("address: length from the caller", tail.length, 5)
    tail[1] = 99
    equal("address: the same memory", numbers[4], 99)
    equal("address: a view adds its offset", addressOf(tail), base + 12n)
    equal("address: as bytes", fromAddress(u8, base + 12n, 1)[0], 30)
    numbers[0] = 0x3fc00000
    equal("address: as a float", fromAddress(f32, base, 1)[0], 1.5)
  }
  {
    using a = arena(64)
    const x = a.alloc(u32, 1)
    const y = a.alloc(u64, 1)
    equal("address: aligned inside an arena", addressOf(y) & 7n, 0n)
    check("address: arena grows upwards", addressOf(y) > addressOf(x))
  }
}
