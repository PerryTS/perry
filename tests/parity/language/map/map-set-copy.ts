// `new Map(map)` and `new Set(set)`: the copy has the entries and the order of the source and is its own.
const show = (name: string, v: unknown): void => console.log(name + ": " + String(v))
const text = (m: Map<any, any>): string => [...m].map(([k, v]) => String(typeof k === "object" && k !== null ? "{" + (Array.isArray(k) ? k.length : k.id) + "}" : typeof k === "symbol" ? "sym" : Object.is(k, -0) ? "-0" : k) + "=" + v).join(",")
const garbage = (n: number): number => { let s = 0; for (let i = 0; i < n; i++) { const o = { a: [i, i + 1], b: "x" + i }; s += o.a.length } return s }

for (const n of [0, 1, 3, 4, 8, 9, 40, 1000]) { // every kind of key, alone and mixed, below and above each limit
  const kinds: [string, (i: number) => any][] = [
    ["number", i => i * 7], ["wide", i => i * 1e7 + 0.5], ["negative", i => -i], ["string", i => "k" + i], ["long", i => "a much longer key number " + i],
    ["bigint", i => BigInt(i) - 5n], ["huge", i => (1n << 900n) + BigInt(i)], ["object", i => ({ id: i })], ["array", i => [i, i]], ["symbol", i => Symbol(String(i))], ["function", i => () => i],
    ["mixed", i => [i, "s" + i, BigInt(i), { id: i }, i + 0.25, i % 2 === 0, [i]][i % 7]]]
  for (const [kind, make] of kinds) {
    const keys: any[] = [], m = new Map<any, any>()
    for (let i = 0; i < n; i++) { keys.push(make(i)); m.set(keys[i], i) }
    const c = new Map(m)
    garbage(3000)
    let hits = 0
    for (let i = 0; i < n; i++) if (c.get(keys[i]) === m.get(keys[i]) && c.has(keys[i])) hits++
    const order = [...c.keys()].every((k, i) => k === [...(n > 100 ? [k] : m.keys())][n > 100 ? 0 : i])
    c.set("new", 1); c.delete(keys[0]); m.set("other", 2) // neither sees the other's changes
    const again = new Map(c)
    for (let i = 1; i < n; i += 2) again.delete(keys[i])
    for (let i = 0; i < n; i += 3) again.set(keys[i], -i)
    let sum = 0
    for (const v of again.values()) sum += v
    show(`${kind} ${n}`, [hits, order, c.size, m.size, c.has("other"), m.has("new"), again.size, sum, new Map(again).size].join(" "))
    const s = new Set<any>(keys), t = new Set(s)
    garbage(1000)
    let found = 0
    for (const k of keys) if (t.has(k)) found++
    t.add("new"); t.delete(keys[0]); s.add("other")
    const u = new Set(t)
    for (let i = 1; i < n; i += 2) u.delete(keys[i])
    show(`set ${kind} ${n}`, [found, t.size, s.size, t.has("other"), s.has("new"), u.size, new Set(u).size, [...u].length].join(" "))
  }
}
{ // removed entries in the source, and a copy made while the source is walked
  const m = new Map<any, any>([[0, "z"], [NaN, "n"], [undefined, "u"], [null, "l"], ["", "e"], [1, "a"], [2, "b"], [3, "c"], [4, "d"], [5, "e"], [6, "f"]])
  m.delete(0); m.delete(3); m.delete(6)
  show("holes", text(new Map(m)) + " " + new Map(m).get(NaN) + new Map(m).get(5) + new Map(m).get(3))
  const seen: string[] = []
  m.forEach((_, k) => { if (k === 1) { m.delete(2); m.delete(NaN); seen.push(text(new Map(m))) } seen.push(String(k)) })
  show("in forEach", seen.join("|"))
  const walk: string[] = []
  for (const [k] of m) { if (k === "") { m.delete(""); walk.push(String(new Map(m).size)); m.set("late", 1) } walk.push(String(k)) }
  show("in for", walk.join("|"))
  const s = new Set<any>([0, NaN, "x", 5n, 6, 7, 8, 9, 10]); s.delete("x"); s.delete(0)
  const w: string[] = []
  s.forEach(v => { if (v === 6) { s.delete(7); w.push([...new Set(s)].join()) } w.push(String(v)) })
  show("set holes", w.join("|"))
  show("zero", Object.is([...new Map([[-0, 1]]).keys()][0], 0) + " " + new Map(new Map([[-0, 1]])).get(0))
}
{ // array keys that grow after they were stored
  const keys: number[][] = [], m = new Map<number[], number>()
  for (let i = 0; i < 20; i++) { keys.push([i]); m.set(keys[i], i) }
  for (const k of keys) for (let j = 0; j < 50; j++) k.push(j)
  const c = new Map(m), s = new Set(new Set(keys))
  for (const k of keys) for (let j = 0; j < 200; j++) k.push(j)
  garbage(20000)
  show("grown arrays", keys.filter((k, i) => c.get(k) === i && s.has(k)).length)
}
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
{ // classes, properties of its own, and other sources
  class M extends Map<any, any> { set(k: any, v: any): this { return super.set(k, v + "!") } }
  class P extends Map<any, any> { tag = 1 }
  const m = new Map<any, any>([["a", 1], ["b", 2]])
  show("subclass", text(new M(m)) + " " + text(new P(m)) + " " + new P(m).tag + " " + (new P(m) instanceof P) + " " + text(new Map(new M(m))) + " " + text(new Map(new P(m))))
  class S extends Set<any> { add(v: any): this { return super.add(v + "?") } }
  show("set subclass", [...new S(new Set([1, 2]))].join() + " " + [...new Set(new S([1, 2]))].join())
  const own = new Map<any, any>([["a", 1]]); (own as any)[Symbol.iterator] = function* () { yield ["own", 9] }
  show("own iterator", text(new Map(own)))
  const extra = new Map<any, any>([["a", 1]]); (extra as any).note = "kept"
  show("own property", (new Map(extra) as any).note + " " + new Map(extra).size)
  show("entries", text(new Map(m.entries())) + " " + [...new Set(m.keys())].join() + " " + new Set(m as any).size + " " + text(new Map(new Set([[1, 2], [3, 4]]) as any)))
  try { new Map(new Set([1]) as any); show("bad pairs", "none") } catch (e) { show("bad pairs", (e as Error).name) }
}
{ // chains of copies keep working while memory is collected
  let m = new Map<any, any>()
  for (let r = 0; r < 300; r++) { m = new Map(m); m.set({ id: r }, "v" + r); m.set("s" + r, { id: r }); m.set(BigInt(r), r); if (r % 5 === 0) m.delete("s" + (r - 5)); garbage(500) }
  let good = 0
  for (const [k, v] of m) if (typeof k === "object" ? v === "v" + k.id : typeof k === "bigint" ? Number(k) === v : k === "s" + v.id) good++
  show("chain", good + " " + m.size + " " + m.get(299n) + " " + m.get("s299").id)
}
