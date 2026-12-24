// AWAITSENT1: an await of a pending promise whose every settled value is an
// int32, the awaited local compared with an int (int demand). The settled
// resume probe's decline sentinel was proven int32 and read as 0: the await
// never waited and produced 0.
function make(): Promise<number> {
  let settle: ((c: number) => void) | null = null
  const p = new Promise<number>((resolve) => { settle = resolve })
  setTimeout(() => settle?.(7), 30)
  return p
}
function later(v: number): Promise<number> {
  return new Promise<number>((r) => setTimeout(() => r(v), 5))
}
async function repro() {
  const t0 = Date.now()
  const code = await make()
  console.log("code", code, typeof code, Date.now() - t0 >= 25)
  if (code === 130) console.log("int")
}
async function loop() {
  let sum = 0
  for (let i = 0; i < 3; i++) { const c = await later(i + 1); if (c === 130) sum += 100; sum += c }
  console.log("loop", sum)
}
async function two() {
  const a = await later(3)
  const b = await Promise.resolve(4)
  if (a === 130 || b === 130) console.log("int")
  console.log("two", a, b, a + b)
}
async function arith() {
  const c = await later(7)
  const d = c + 1
  console.log("arith", c, d, d | 0, c < 3)
}
const arrow = async () => { const c = await later(7); if (c === 130) console.log("int"); console.log("arrow", c) }
class K { async m() { const c = await later(7); if (c === 130) console.log("int"); console.log("method", c) } }
async function* g() {
  let s = 0
  for (let i = 0; i < 3; i++) { const r: number = yield s; if (r === 130) s += 100; s += r }
  return s
}
async function agen() {
  const it = g()
  await it.next(); await it.next(1); await it.next(2)
  const z = await it.next(3)
  console.log("agen", z.value)
}
async function resolved() {
  const c = await Promise.resolve(7)
  const d = await 8
  if (c === 130 || d === 130) console.log("int")
  console.log("resolved", c, d)
}
async function main() {
  await repro(); await loop(); await two(); await arith(); await arrow(); await new K().m(); await agen(); await resolved()
}
main()
