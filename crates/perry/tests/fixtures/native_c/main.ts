import { failures, flagsAndNames, fullSync, readOver, reasons, resize, writeAndSum } from "./files.ts"

const name = process.argv[2] + "/scratch.bin"
const path = new Uint8Array(name.length + 1), other = new Uint8Array(name.length + 1)
for (let i = 0; i < name.length; i++) path[i] = other[i] = name.charCodeAt(i)
other[name.length - 1] = 120

console.log(writeAndSum(path, 3, 12345), writeAndSum(path, 0, 1), writeAndSum(path, 17, 4000000000))
console.log(readOver(path))
console.log(resize(path))
console.log(failures(path))
console.log(reasons(path, other))
console.log(flagsAndNames(path, other))
const synced = fullSync(path)
console.log(synced === 1 || synced === 22)
