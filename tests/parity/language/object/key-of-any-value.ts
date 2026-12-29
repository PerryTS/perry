// ToPropertyKey (ECMA-262 7.1.19): `undefined`, `null`, `true`, `NaN` and `-0`
// are the keys "undefined", "null", "true", "NaN" and "0", in every keyed
// operation, and whatever type the key expression is declared with.
class Named { name: any; text: string = "a"; constructor(v: any) { this.name = v; (this as any).text = v; } }
class Holder { [k: string]: any; }
class Statics { static [k: string]: any; }
const values: any[] = [undefined, null, true, false, NaN, -0, 1.5, -1, "a", "", { toString: () => "obj" }, [1, 2], Symbol.iterator];
const list: string[] = ["a"];
const past = Number(process.argv[2] ?? "7");
const shown = (k: any): string => (typeof k === "symbol" ? "symbol" : JSON.stringify(k));
const receivers: [string, () => any][] = [
  ["literal", () => ({})], ["instance", () => new Holder()], ["array", () => []],
  ["function", () => function () {}], ["class", () => class extends Statics {}], ["no prototype", () => Object.create(null)],
];
const keys = (o: any): string => Reflect.ownKeys(o).filter((k) => !["length", "name", "prototype", "arguments", "caller"].includes(k as string)).map(shown).join();
for (const [label, make] of receivers) {
  for (const v of values) {
    const n = new Named(v), e: any = { name: v, message: v };
    const o = make();
    o[v] = 1;
    o[n.name] += 1;
    o[n.text] += 1;
    o[e.message]++;
    const all = [o[v], o[n.name], o[n.text], o[e.name], o?.[v], o?.[e.name], v in o, n.name in o, Object.hasOwn(o, e.name)];
    const had = keys(o);
    const gone = delete o[e.name];
    o[e.name] ??= 5;
    const again = o[v];
    console.log(label, shown(v), all.join(), had, gone, again, delete o[n.text], delete o?.[v], keys(o), v in o);
  }
}
const table: any = { undefined: "U", null: "N", true: "T", NaN: "X", 0: "Z", a: "A", "1,2": "L" };
console.log(table[undefined as any], table[void 0 as any], table[null as any], table[true as any], table[NaN], table[-0], table[0 / 0]);
console.log(table[list[past]], table[process.argv[past + 9]], table[list.at(past)!], table["xy"[past]], table[new Named(undefined).name]);
console.log((undefined as any) in table, (null as any) in table, list[past] in table, table?.[list[past]], delete table[list[past]], "undefined" in table);
for (const v of values) {
  if (typeof v === "string") continue;
  const e: any = { name: v };
  const g: any = globalThis;
  if (v !== undefined && !Number.isNaN(v)) {
    (globalThis as any)[e.name] = "g";
    console.log("global", shown(v), (globalThis as any)[e.name], g[v], g[typeof v === "symbol" ? v : String(v)], delete (globalThis as any)[e.name], v in g);
  }
}
const built: any = { [undefined as any]: 1, [null as any]: 2, [new Named(undefined).name]: 3, [-0]: 4 };
console.log(JSON.stringify(built));
const { [undefined as any]: first, [new Named(null).name]: second, ...rest } = built;
console.log(first, second, JSON.stringify(rest));
