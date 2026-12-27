// `@perryts/native/c`: in Node.js and Bun the functions do what the functions
// of the C library do in Perry. The file is made where the suite runs, and
// removed.
import { equal } from "./check.ts"
import { failures, flagsAndNames, fullSync, readOver, reasons, resize, writeAndSum } from "./programs/files.ts"

/** The bytes of a name, with the 0 byte C ends a string with. */
function path(name: string): Uint8Array {
  const bytes = new Uint8Array(name.length + 1)
  for (let i = 0; i < name.length; i++) bytes[i] = name.charCodeAt(i)
  return bytes
}

export function testC(): void {
  const scratch = path("perry-native-c.scratch")
  equal("c: reads back what it wrote", writeAndSum(scratch, 3, 12345), 1568443)
  equal("c: an empty file", writeAndSum(scratch, 0, 1), 0)
  equal("c: many blocks", writeAndSum(scratch, 17, 4000000000), 8852868)
  equal("c: `pread` writes over the array", readOver(scratch), 4007200)
  equal("c: the file grows and is cut", resize(scratch), 51032138)
  equal("c: what fails returns -1", failures(scratch), -9)
  const other = path("perry-native-c.other")
  equal("c: `errno` says why", reasons(scratch, other), 170202999)
  equal("c: the flags of `open`, and `rename`", flagsAndNames(scratch, other), 11111538)
  const synced = fullSync(scratch)
  equal("c: `F_FULLFSYNC` works or is refused", synced === 1 || synced === 22, true)
}
