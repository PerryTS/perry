// get, has, set and delete on a variable annotated `Map<K, V>`: the same answers whatever the variable holds and whoever changed it.
const show = (name: string, f: () => unknown): void => {
  let text: string
  try { text = String(f()) } catch (e) { text = "throws " + (e as Error).constructor.name }
  console.log(name + ": " + text)
}
const use = (m: Map<any, any>): string => {
  const out: unknown[] = [m.get("a"), m.has("a"), m.set("b", 2) === m, m.get("b"), m.delete("b"), m.has("b"), m.get("b"), m.size]
  return out.map(String).join(" ")
}
{ // only real Maps ever reach it
  const m: Map<string, number> = new Map([["a", 1]])
  show("plain", () => [m.get("a"), m.has("a"), m.set("b", 2) === m, m.get("b"), m.delete("b"), m.delete("b"), m.has("b"), m.size].join(" "))
  const keys: Map<any, string> = new Map(), o = {}, big = 10n ** 30n
  keys.set(0, "zero").set(NaN, "nan").set(o, "object").set(big, "bigint").set(undefined, "undefined").set(null, "null").set("", "empty")
  show("keys", () => [keys.get(-0), keys.get(NaN), keys.get(o), keys.get({}), keys.get(10n ** 30n), keys.get(undefined), keys.get(null), keys.get("")].join(" "))
}
{ // an own method of the object
  const m: Map<string, number> = new Map([["a", 1]])
  ;(m as any).get = () => "own get"
  show("own get", () => String(m.get("a")) + " " + m.has("a"))
  const n: Map<string, number> = new Map([["a", 1]])
  Object.defineProperty(n, "has", { value: () => "own has" })
  show("own has", () => String(n.has("a")) + " " + n.get("a"))
}
{ // subclasses
  class Loud extends Map<string, number> { get(k: string): any { return "loud " + super.get(k) } }
  class Quiet extends Map<string, number> {}
  const loud: Map<string, number> = new Loud([["a", 1]]), quiet: Map<string, number> = new Quiet([["a", 1]])
  show("subclass with get", () => loud.get("a")); show("subclass", () => use(quiet))
}
{ // another prototype
  const m: Map<string, number> = new Map([["a", 1]])
  Object.setPrototypeOf(m, { get: () => "other get", has: () => "other has" })
  show("other prototype", () => String(m.get("a")) + " " + String(m.has("a")))
}
{ // values that are no Map
  const no = (v: unknown): Map<any, any> => v as Map<any, any>
  for (const [name, v] of [["undefined", undefined], ["null", null], ["number", 5], ["set", new Set(["a"])], ["array", [1]], ["object", { get: (k: string) => "get " + k }], ["weakmap", new WeakMap()]] as [string, unknown][]) {
    const m: Map<any, any> = no(v)
    show("get of " + name, () => m.get("a")); show("has of " + name, () => m.has("a"))
  }
}
{ // the variable changes while the arguments are computed
  let m: Map<string, number> = new Map([["a", 1]])
  const other: Map<string, number> = new Map([["a", 2]])
  show("reassigned in the key", () => m.get(((m = other), "a")) + " " + m.get("a"))
  let late: Map<string, number> = new Map([["a", 3]])
  show("reassigned in the value", () => (late.set("b", ((late = other), 4)) === other) + " " + late.has("b"))
  let gone: Map<string, number> | undefined = new Map([["a", 5]])
  show("gone in the key", () => gone!.get(((gone = undefined), "a")) + " " + gone)
  show("get after gone", () => gone!.get("a"))
}
{ // used before its line ran
  show("too early", () => early.get("a"))
  const early: Map<string, number> = new Map([["a", 1]])
  show("in time", () => early.get("a"))
}
{ // one read and one write of an entry
  const count: Map<string, number> = new Map()
  for (const w of "a b a c a b".split(" ")) count.set(w, (count.get(w) ?? 0) + 1)
  show("count", () => [...count].join(" "))
  const lists: Map<number, number[]> = new Map()
  for (let i = 0; i < 200; i++) { const l = lists.get(i % 20); if (l) l.push(i); else lists.set(i % 20, [i]) }
  show("lists", () => [...lists.values()].map((l) => l.length + l[l.length - 1]).join(" "))
}
{ // the key's text is made during the call and collected later
  const m: Map<string, { n: number }> = new Map()
  for (let i = 0; i < 20000; i++) m.set("k" + i + "-" + (i * 7), { n: i })
  let good = 0
  for (let i = 0; i < 20000; i++) if (m.get(["k" + i, String(i * 7)].join("-"))!.n === i && m.delete("k" + i + "-" + (i * 7))) good++
  show("made keys", () => good + " " + m.size)
}
