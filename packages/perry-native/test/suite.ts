// The reference for `@perryts/native`: Node, Bun and Perry must all pass it and
// print the same text.
import { testAddresses } from "./addresses.ts"
import { testC } from "./c.ts"
import { finish } from "./check.ts"
import { testChecksum } from "./checksum.ts"
import { testErrors } from "./errors.ts"
import { testMemory } from "./memory.ts"
import { testNumbers } from "./numbers.ts"
import { testThreads } from "./threads.ts"

testNumbers()
testMemory()
testAddresses()
testErrors()
testThreads()
testC()
testChecksum()
finish()
