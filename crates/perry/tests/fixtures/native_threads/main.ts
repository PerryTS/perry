import { counted, leaves, own, parts } from "./threads.ts"

const sums = new Uint32Array(8)
own(8, 1000, sums)
console.log("own", sums.join(" "))

const totals = new Uint32Array(3)
counted(8, 100000, totals)
console.log("shared", totals.join(" "))

console.log("nested", leaves(6))

const values = new Uint32Array(8000)
for (let i = 0; i < values.length; i++) values[i] = i
parts(values, 8, 1000)
let digest = 0
for (const value of values) digest = (Math.imul(digest, 31) + value) >>> 0
console.log("caller", digest, values[1], values[7999])
