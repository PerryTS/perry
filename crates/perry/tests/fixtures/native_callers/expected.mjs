// Prints the lines every caller of `calc.ts` must print, from Node running
// the same file: node --conditions=perry expected.mjs <path of calc.ts> [adds]
// `@perryts/native` must resolve from where calc.ts is. With `adds`, it also
// prints the `shared` line of 16 threads, adding on one thread what they add.
import { pathToFileURL } from "node:url"

const calc = await import(pathToFileURL(process.argv[2]).href)
const NAMES =
  "addU8:u addU16:u addU32:u subI8:i subI16:i subI32:i mulU64:u squareU64:u subI64:i lowI64:i " +
  "scaleF32:f distance:f negateTrue:u negateFalse:u isOdd:u limit:u LIMIT:u MASK:u HALF:f " +
  "rowC:u rowD:u rowSum3:f rowA:u rowB:u rowC2:u rowD2:u rowE:i rowF:i rowG:i rowH:i rowI:f " +
  "rowJ:f rowOk:u rowSum:f rowWide:u rowLow:i stackSize:u stackSum:f stackTop:i stackNext:i " +
  "pop1:i pop2:i stackSum2:f sizeNull:u size:u square0:u square63:u bytesSum:u byte0:u " +
  "byte255:u pointsMove:f pointX:f pointY:f pointId:u added:u seriesCount:u seriesRoom:u " +
  "seriesLast:u seriesTotal:f"
const names = NAMES.split(" ").map(name => name.split(":"))
const view = new DataView(new ArrayBuffer(8))
const u = x => BigInt.asUintN(64, BigInt(x))
const f = x => { view.setFloat64(0, x); return view.getBigUint64(0) }

// What one round of calls returns, as 64-bit patterns.
function work(s) {
  const r = []
  r.push(u(calc.addU8(200, 100 + s)), u(calc.addU16(65535, 2 + s)), u(calc.addU32(4294967295, 7 + s)))
  r.push(u(calc.subI8(-128, 1 + s)), u(calc.subI16(-32768, 1 + s)), u(calc.subI32(-2147483648, 1 + s)))
  r.push(calc.mulU64(18446744073709551615n, BigInt(3 + s)), calc.mulU64(BigInt(3000000019 + s), 3000000019n))
  r.push(u(calc.subI64(-9223372036854775807n, 1n)), u(calc.subI64(BigInt(5 + s), 9007199254740993n)))
  r.push(f(calc.scaleF32(Math.fround(0.1), 3 + s)), f(calc.distance(3 + s, 4)))
  r.push(u(calc.negate(true)), u(calc.negate(false)), u(calc.isOdd(7 + s)), u(calc.limit()))
  r.push(u(calc.LIMIT), calc.MASK, f(calc.HALF))

  const row = calc.rowNew(1000 + s)
  r.push(u(row.c), row.d)
  for (let i = 0; i < 3; i++) calc.rowStep(row)
  r.push(f(calc.rowSum(row)))
  row.c = 4000000000 - s
  row.e = -7
  row.d = calc.MASK - BigInt(s)
  row.h = -9223372036854775808n + BigInt(s)
  row.i = 2.5
  row.j = -0.125
  row.ok = false
  calc.rowStep(row)
  r.push(u(row.a), u(row.b), u(row.c), row.d, u(row.e), u(row.f), u(row.g), u(row.h))
  r.push(f(row.i), f(row.j), u(row.ok))
  r.push(f(calc.rowSum(row)), calc.rowWide(row), u(calc.rowLow(row)))
  calc.rowFree(row)

  const stack = calc.stackNew()
  for (let i = 0; i < 100; i++) calc.stackPush(stack, i * 37 - 1000 + s)
  r.push(u(stack.size), f(calc.stackSum(stack)), u(stack.top.value), u(stack.top.next.value))
  stack.top.next.value = -5
  r.push(u(calc.stackPop(stack)), u(calc.stackPop(stack)), f(calc.stackSum(stack)))
  r.push(u(calc.stackSize(null)), u(calc.stackSize(stack)))
  calc.stackFree(stack)

  const squares = new Uint32Array(64)
  calc.fillSquares(squares, 65530 + s)
  r.push(u(squares[0]), u(squares[63]))
  const bytes = new Uint8Array(256)
  r.push(u(calc.fillBytes(bytes, 12345 + s)), u(bytes[0]), u(bytes[255]))
  const points = []
  for (let i = 0; i < 8; i++) points.push({ x: i, y: 2 * i + 0.5, id: 99 })
  r.push(f(calc.pointsMove(points, 0.25 + s)), f(points[7].x), f(points[7].y), u(points[7].id))

  const series = calc.seriesNew(16)
  let added = 0
  for (let i = 0; i < 20; i++) if (calc.seriesAdd(series, 1000003 * i + s)) added++
  r.push(u(added), u(series.count), u(series.values.length), u(series.values[15]))
  series.values[0] = 4294967295
  r.push(f(calc.seriesTotal(series)))
  calc.seriesFree(series)
  return r
}

const first = work(0)
if (first.length !== names.length) throw new Error(`${first.length} results, ${names.length} names`)
first.forEach((value, i) => {
  const [name, kind] = names[i]
  const text = kind === "u" ? value : kind === "i" ? BigInt.asIntN(64, value) : value.toString(16).padStart(16, "0")
  console.log(`${name} ${text}`)
})
let digest = 0xcbf29ce484222325n
for (let s = 0; s < 16; s++) for (const value of work(s)) digest = BigInt.asUintN(64, (digest ^ value) * 0x100000001b3n)
console.log(`digest ${digest}`)
console.log(`countAdd ${calc.countAdd(5)}`)
console.log(`countAdd ${calc.countAdd(7)}`)
console.log(`countRead ${calc.countRead()}`)
if (process.argv[3] !== undefined) {
  const adds = Number(process.argv[3])
  for (let thread = 0; thread < 16; thread++) for (let i = 0; i < adds; i++) calc.countAdd(thread + 1)
  console.log(`shared ${calc.countRead()}`)
}
