// The names of a `let` pattern in the head of `for...of` and `for await` can be
// assigned, in the body and in the pattern's own defaults.
const values: any[] = [{ a: 1, x: 10, 0: 5 }, { a: 2, x: 20, 0: 6 }];
const pairs: any[] = [[1, 2], [3]];
function* gen(list: any[]) { yield* list; }
async function* agen(list: any[]) { yield* list; }
class Iter {
  list: any[];
  constructor(list: any[]) { this.list = list; }
  [Symbol.iterator]() { return this.list.values(); }
}
const out: any[] = [];
const attempt = async (name: string, run: () => any) => {
  out.length = 0;
  try {
    await run();
    console.log(name, out.join());
  } catch (e: any) {
    console.log(name, e.name, out.join());
  }
};

const sources: [string, (list: any[]) => any][] = [
  ["array", (list) => list],
  ["generator", gen],
  ["class", (list) => new Iter(list)],
];
for (const [name, of] of sources) {
  await attempt(name + " shorthand", () => { for (let { a } of of(values)) { a++; out.push(a); } });
  await attempt(name + " default", () => { for (let { c = 3 } of of(values)) { c++; out.push(c); } });
  await attempt(name + " keyed", () => { for (let { x: a } of of(values)) { a++; out.push(a); } });
  await attempt(name + " array", () => { for (let [a] of of(pairs)) { a++; out.push(a); } });
  await attempt(name + " rest", () => { for (let { a, ...r } of of(values)) { r = a; out.push(r); } });
  await attempt(name + " closure", () => {
    const fs: any[] = [];
    for (let { a } of of(values)) { fs.push(() => a++, () => a); }
    for (const f of fs) out.push(f());
  });
  await attempt(name + " own default", () => { for (let { a, b = a++ } of of(values)) out.push(a, b); });
  await attempt(name + " own default, array", () => { for (let [x, y = x++] of of(pairs)) out.push(x, y); });
  await attempt(name + " default closure", () => { for (let { a, f = () => { a = 9; } } of of(values)) { f(); out.push(a); } });
  await attempt(name + " await", async () => { for await (let { a } of of(values)) { a++; out.push(a); } });
  await attempt(name + " await, keyed", async () => { for await (let { x: a } of of(values)) { a++; out.push(a); } });
  await attempt(name + " const", () => { for (const { a } of of(values)) { out.push(a); (a as any)++; } });
  await attempt(name + " const, keyed", () => { for (const { x: a } of of(values)) { out.push(a); (a as any) = 1; } });
  await attempt(name + " const default", () => { for (const { a, b = (a as any)++ } of of(values)) out.push(b); });
  await attempt(name + " const await", async () => { for await (const { a } of of(values)) { out.push(a); (a as any)++; } });
}
await attempt("async generator", async () => { for await (let { a, x: b, c = a++ } of agen(values)) { b++; out.push(a, b, c); } });

out.length = 0;
for (let { a } of gen(values)) { a++; out.push(a); }
for (let { x: a } of gen(values)) { a++; out.push(a); }
for (let [a, b = a++] of new Iter(pairs)) { a++; out.push(a, b); }
for (let { a, b = a++ } of values) out.push(a, b);
for (let [x, y = x++] of pairs) out.push(x, y);
for await (let { a } of values) { a++; out.push(a); }
for await (let [a] of pairs) { a++; out.push(a); }
for await (let { a, b = a++ } of agen(values)) out.push(a, b);
console.log("module", out.join());
export {};
