// A loop whose body only reads `e[0]`, `e[1]` and `e.length` of its item: the
// item of a Map's entry, and what any other source brings.
function reads(source: Map<any, any>): string {
  let out = "";
  for (const e of source) out += `${String(e[0])}=${String(e[1])}/${e.length};`;
  return out;
}
function viewReads(source: Map<any, any>): string {
  let out = "";
  for (const e of source.entries()) out += `${String(e[0])}=${String(e[1])}/${e.length};`;
  return out;
}
const letters = () => new Map<any, any>([["a", 1], ["b", 2], ["c", 3]]);
class Reversed extends Map<any, any> {
  *[Symbol.iterator](): any {
    for (const k of [...super.keys()].reverse()) yield [k, "r", "more"];
  }
}
const getter = { get 0() { return "got"; }, 1: "one", length: 7 };
const sources: [string, any][] = [
  ["map", letters()],
  ["empty", new Map()],
  ["array of pairs", [["x", 1], ["y"], "zw", 5, getter]],
  ["set", new Set([["s", 1], "tu"])],
  ["subclass", new Reversed([["p", 1], ["q", 2]])],
  ["generator", (function* () { yield ["g", 1]; yield "hi"; })()],
  ["proxy", new Proxy(letters(), { get: (t, k) => { const v = Reflect.get(t, k, t); return typeof v === "function" ? v.bind(t) : v; } })],
  ["null item", [null]],
  ["null", null],
];
for (const [name, source] of sources) {
  for (const read of [reads, viewReads]) {
    try {
      console.log(name, read(source));
    } catch (e) {
      console.log(name, e instanceof TypeError);
    }
  }
}

// The entry is read when its step runs, not when the body asks for it.
function changing(m: Map<string, any>): string {
  let out = "";
  for (const e of m) {
    if (e[0] === "a") { m.set("a", "late"); m.delete("b"); m.set("d", { n: 4 }); }
    if (e[0] === "c") m.clear();
    out += e[0] + JSON.stringify(e[1]) + m.size + " ";
  }
  return out;
}
console.log(changing(letters()));

function nested(outer: Map<string, number>, inner: Map<string, number>): string {
  let out = "";
  next: for (const a of outer) {
    for (let i = 0; i < 2; i++) out += a[0];
    for (const b of inner) {
      if (b[1] === 2) continue next;
      out += a[0] + b[0] + (a[1] + b[1]);
    }
  }
  return out;
}
console.log(nested(letters(), letters()));

// Uses that need the pair itself.
function uses(m: Map<any, any>): any[] {
  const kept: any[] = [];
  for (const e of m) kept.push(() => e[0]);
  for (const e of m) { (e as any)[0] = "written"; kept.push(e[0]); }
  for (const e of m) { delete (e as any)[1]; kept.push(e[1], e.length); }
  for (const e of m) kept.push(typeof e[1] === "function" ? e[1]() : typeof e[1]);
  return kept.map((k) => (typeof k === "function" ? k() : k));
}
console.log(JSON.stringify(uses(new Map<any, any>([["f", function (this: any) { return this.length + this[0]; }], ["n", 2]]))));

function early(m: Map<string, number>): number {
  for (const e of m) if (e[1] > 1) return e[1];
  return 0;
}
function throwing(m: Map<string, number>): void {
  for (const e of m) if (e[1] === 2) throw e[0];
}
try { throwing(letters()); } catch (e) { console.log(early(letters()), e); }

async function waiting(m: Map<string, number>): Promise<string> {
  let out = "";
  for (const e of m) { await null; out += e[0] + e[1]; }
  return out;
}
function* yielding(m: Map<string, number>) { for (const e of m) { yield e[0]; yield e[1]; } }
console.log([...yielding(letters())].join());
waiting(letters()).then((r) => console.log(r));

let moduleSum = 0;
for (const e of letters()) moduleSum += e[1];
console.log(moduleSum);

const many = new Map<string, { v: string }>();
for (let i = 0; i < 300; i++) many.set("key" + i, { v: "v" + i });
let size = 0;
for (const e of many) {
  const garbage = Array.from({ length: 20 }, (_, i) => ({ i, k: "g" + i }));
  size += garbage.length + e[0].length + e[1].v.length;
}
console.log(size);
