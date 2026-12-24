// Mistakes that Node, Bun and regular Perry report. In native mode they stop
// the program or are undefined.
import { addressOf, alloc, arena, free, fromAddress, u8, u32, type Struct } from "@perryts/native"
import { throws } from "./check.ts"
import { Page } from "./programs/tagged.ts"
import { Slot } from "./programs/slots.ts"

export function testErrors(): void {
  throws("errors: negative length", RangeError, () => { alloc(Slot, -1) })
  throws("errors: fractional length", RangeError, () => { alloc(u32, 1.5) })
  throws("errors: replacing a struct in an array", TypeError, () => {
    const slots = alloc(Slot, 1) as unknown as Slot[]
    slots[0] = new Slot()
  })
  throws("errors: not a type", TypeError, () => { alloc({} as unknown as Struct<Slot>, 1) })

  throws("errors: arena is full", RangeError, () => {
    using a = arena(8)
    a.alloc(u8, 9)
  })
  throws("errors: arena is full after padding", RangeError, () => {
    using a = arena(8)
    a.alloc(u8, 1)
    a.alloc(u32, 2)
  })
  throws("errors: arena used after free", Error, () => {
    const a = arena(8)
    free(a)
    a.alloc(u8, 1)
  })

  throws("errors: null address", RangeError, () => { fromAddress(Page, 0n) })
  throws("errors: unknown address", RangeError, () => { fromAddress(Page, 12345n) })
  throws("errors: address of a freed struct", RangeError, () => {
    const page = new Page()
    const at = addressOf(page)
    free(page)
    fromAddress(Page, at)
  })
  throws("errors: address of a struct in a freed array", RangeError, () => {
    const slots = alloc(Slot, 2)
    const at = addressOf(slots[1])
    free(slots)
    fromAddress(Slot, at)
  })
  throws("errors: address of a struct in a freed arena", RangeError, () => {
    const a = arena(64)
    const at = addressOf(a.alloc(Slot, 2)[1])
    free(a)
    fromAddress(Slot, at)
  })
  throws("errors: address of another struct type", TypeError, () => {
    using slots = alloc(Slot, 1)
    fromAddress(Page, addressOf(slots))
  })
  throws("errors: numbers past the end", RangeError, () => {
    using numbers = alloc(u32, 2)
    fromAddress(u32, addressOf(numbers), 3)
  })
  throws("errors: misaligned numbers", RangeError, () => {
    using numbers = alloc(u32, 2)
    fromAddress(u32, addressOf(numbers) + 1n, 1)
  })
}
