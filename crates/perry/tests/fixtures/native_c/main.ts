import { failures, readOver, resize, writeAndSum } from "./files.ts"

const name = process.argv[2] + "/scratch.bin"
const path = new Uint8Array(name.length + 1)
for (let i = 0; i < name.length; i++) path[i] = name.charCodeAt(i)

console.log(writeAndSum(path, 3, 12345), writeAndSum(path, 0, 1), writeAndSum(path, 17, 4000000000))
console.log(readOver(path))
console.log(resize(path))
console.log(failures(path))
