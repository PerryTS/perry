// A Map answers the same while it grows past a handful of entries and shrinks again: random operations with every kind of key, checked against a plain list.
let seed = 12345
const rnd = (n: number): number => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >> 8) % n }
const sameZero = (a: unknown, b: unknown): boolean => a === b || (a !== a && b !== b)
const objects: object[] = [], arrays: number[][] = [], symbols: symbol[] = [], functions: (() => number)[] = []
for (let i = 0; i < 8; i++) { objects.push({ i }); arrays.push([i]); symbols.push(Symbol("s")); functions.push(() => i) }
const special: unknown[] = [0, -0, NaN, "", undefined, null, true, false, Infinity, -1, 0.5, 1e300]
function key(): unknown {
  const i = rnd(8)
  switch (rnd(9)) {
    case 0: return i
    case 1: return "k" + i // short text, built anew
    case 2: return ["a longer key", String(i)].join(" ") // long text, built anew
    case 3: return objects[i]
    case 4: return arrays[i]
    case 5: return BigInt(i) * 10n ** 20n // built anew
    case 6: return symbols[i]
    case 7: return functions[i]
    default: return special[rnd(special.length)]
  }
}
let wrong = 0, most = 0, crossings = 0
function round(limit: number, steps: number): void {
  let map = new Map<unknown, number>(), list: [unknown, number][] = [], large = false
  const at = (k: unknown): number => list.findIndex((e) => sameZero(e[0], k))
  for (let step = 0; step < steps; step++) {
    const k = key(), i = at(k), what = rnd(100)
    if (what < 45) { if (i >= 0) list[i][1] = step; else if (list.length < limit) list.push([k === 0 ? 0 : k, step]); else continue; map.set(k, step) }
    else if (what < 70) { if (map.delete(k) !== i >= 0) wrong++; if (i >= 0) list.splice(i, 1) }
    else if (what < 71) { map.clear(); list = [] }
    else if (what < 74) map = new Map(map)
    else if (what < 76) arrays[rnd(8)].push(step) // an array that grows stays the same key
    else if (map.get(k) !== (i >= 0 ? list[i][1] : undefined) || map.has(k) !== i >= 0) wrong++
    if (map.size !== list.length) wrong++
    if (map.size > 8 !== large) { large = !large; crossings++ }
    most = Math.max(most, map.size)
    if (step % 50 === 0) { let j = 0; for (const [a, b] of map) { if (!sameZero(a, list[j][0]) || b !== list[j][1]) wrong++; j++ } if (j !== list.length) wrong++ }
  }
}
for (let r = 0; r < 60; r++) round(4 + (r % 16), 1500)
console.log("wrong answers", wrong, "largest", most, "crossings", crossings)
{ // the ninth entry arrives after deletes, during a walk, and with keys that are looked up by their text
  const m = new Map<string, number>()
  for (let i = 0; i < 8; i++) m.set("key number " + i, i)
  m.delete("key number 3"); m.delete("key number 0")
  const seen: string[] = []
  for (const [k, v] of m) { seen.push(k.slice(11)); if (v === 5) for (let i = 8; i < 14; i++) m.set("key number " + i, i); if (v === 9) m.delete("key number 10") }
  console.log(seen.join(" "), m.size)
  console.log([...Array(15).keys()].map((i) => m.get(["key number", i].join(" "))).join(" "))
}
