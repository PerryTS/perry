// Prints the lines the caller of `pool.ts` must print, from Node running the
// same file: node --conditions=perry pool_expected.mjs <path of pool.ts>
// `@perryts/native` must resolve from where pool.ts is.
import { pathToFileURL } from "node:url"

const pool = await import(pathToFileURL(process.argv[2]).href)
const counter = new Uint32Array(1)
for (let seed = 0; seed < 3; seed++) {
  const values = new Uint32Array(8000)
  for (let i = 0; i < values.length; i++) values[i] = Math.imul(i + seed, 2654435761) >>> 0
  console.log(`sum ${seed} ${pool.sumOn8(values, counter)}`)
}
console.log(`counter ${counter[0]}`)
