// A bigint is a key by its value, however it was made and whatever its size.
const show = (name: string, v: unknown): void => console.log(name + ": " + String(v))
{ // bigints are keys by their value, however they were made
  const m = new Map<bigint, number>(), vals = [0n, 1n, -1n, 2n ** 63n, -(2n ** 63n), 2n ** 64n, 2n ** 64n - 1n, 2n ** 1000n, -(2n ** 1000n), 255n, -256n, 10n ** 40n, -(10n ** 40n)]
  for (let i = 0; i < vals.length; i++) m.set(vals[i], i)
  const again = [0n * 5n, 3n - 2n, -(2n ** 70n) / 2n ** 70n, 1n << 63n, -(1n << 63n), 1n << 64n, (1n << 64n) - 1n, 1n << 1000n, -(1n << 1000n), BigInt("0xff"), BigInt("-256"), BigInt("1" + "0".repeat(40)), -BigInt("1" + "0".repeat(40))]
  show("bigint values", again.map(v => m.get(v)).join() + " " + again.map(v => new Set(vals).has(v)).join() + " " + m.has(3n) + " " + m.has(2n ** 65n) + " " + new Map(m).size)
  const many = new Map<bigint, number>()
  for (let i = -2000; i < 2000; i++) many.set(BigInt(i) * 0x100000001n, i)
  let ok = 0
  for (let i = -2000; i < 2000; i++) if (many.get(BigInt(i) * 0x100000001n) === i) ok++
  show("many bigints", ok + " " + many.size + " " + (many as Map<any, any>).has(0))
}
