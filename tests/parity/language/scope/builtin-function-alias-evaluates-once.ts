// An argument, a computed class member name and a class step around a call through a
// const that holds a builtin function run once and in order, also when they suspend.
export {};
let log: string[] = [];
const s = <T>(n: string, v: T): T => { log.push(n); return v; };
const w = async <T>(n: string, v: T): Promise<T> => { log.push("<" + n); await null; log.push(n + ">"); return v; };
const show = async (name: string, f: () => unknown) => {
  let out: unknown;
  try { out = await f(); } catch (e) { out = (e as Error).name; }
  console.log(name, JSON.stringify(out), "|", log.splice(0).join(" "));
};

const forms: [string, () => unknown][] = [
  ["argument", async () => keys(await w("o", { a: 1, b: 2 })).length],
  ["two arguments", async () => assign(s("t", {}), await w("x", { x: 1 }), s("y", { y: 2 }))],
  ["chain", async () => keys(await w("o", { a: 1, b: 2 })).slice(await w("i", 1)).join(s("j", "-"))],
  ["index", async () => keys(s("o", { a: 1 }))[await w("i", 0)]],
  ["condition", async () => (isArray(await w("v", [1])) ? s("yes", 1) : s("no", 2))],
  ["loop", async () => { let t = ""; for (const k of keys(await w("o", { a: 1, b: 2 }))) t += await w(k, k); return t; }],
  ["spread", async () => [...keys(await w("o", { a: 1 })), await w("z", "z")]],
  ["body", async () => (await json(await w("v", { ok: 1 })).json()).ok],
  ["class key", async () => { class A { [keys(await w("o", { k: 1 }))[0]]() { return s("run", 7); } } return (new A() as any).k(); }],
  ["generator", () => { const g = parts(); g.next(); g.next({ p: 1 }); return g.next({ q: 1, r: 2 }).value; }],
];
function* parts(): Generator<unknown, unknown, any> { return [keys(yield s("first", 0)), keys(yield s("second", 0)).length]; }

// One computed name in a class that can be defined again, in a function that calls no alias.
async function awaitedName(n: string) { class A { [await w(n, n)]() { return n; } } return (new A() as any)[n](); }
async function awaitedStatic(n: string) { class A { static [await w(n, n)] = s("value", n); } return (A as any)[n]; }
async function awaitedAccessor(n: string) { class A { get [await w(n, n)]() { return n; } } return (new A() as any)[n]; }
function plainName(n: string) { class A { [s(n, n)]() { return n; } } return (new A() as any)[n](); }
function* yieldedName(): Generator<unknown, unknown, any> { class A { [yield s("ask", 0)]() { return 5; } } return Object.getOwnPropertyNames(A.prototype); }

for (const [name, f] of forms) await show("before " + name, f);
const keys = Object.keys;
const assign = Object.assign;
const isArray = Array.isArray;
const json = Response.json;
for (const [name, f] of forms) await show("after " + name, f);
for (const n of ["k", "l"]) {
  await show("awaited name", () => awaitedName(n));
  await show("awaited static", () => awaitedStatic(n));
  await show("awaited accessor", () => awaitedAccessor(n));
  await show("plain name", () => plainName(n));
  await show("yielded name", () => { const g = yieldedName(); g.next(); return g.next(n).value; });
}

async function inSwitch(op: number) {
  switch (op) {
    case 0:
      const names = Object.getOwnPropertyNames;
      return names(await w("o", { a: 1 }));
    default:
      return names(await w("o", { a: 1 }));
  }
}
for (const op of [0, 1]) await show("switch", () => inSwitch(op));
