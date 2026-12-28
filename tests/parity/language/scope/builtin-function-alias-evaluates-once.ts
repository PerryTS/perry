// The arguments of a call through a const that holds a builtin function, and the code
// around it, run once and in order, also when they suspend. Before the declaration the
// read of the const throws and no argument runs.
export {};
type Result = [string, Promise<unknown>, string];
const log: string[] = [];
const s = <T>(n: string, v: T): T => { log.push(n); return v; };
const w = async <T>(n: string, v: T): Promise<T> => { log.push("<" + n); await null; log.push(n + ">"); return v; };
const start = (name: string, f: () => unknown): Result => {
  const out = new Promise((resolve) => resolve(f())).catch((e) => (e as Error).name + ": " + (e as Error).message);
  return [name, out, log.splice(0).join(" ")];
};
const report = async (when: string, [name, out, first]: Result) => {
  const value = JSON.stringify(await out);
  console.log(when, name, value, "|", first, "|", log.splice(0).join(" "));
};

// Lowered before the declaration: the call reads the const as any other value.
const earlier = async () => assign(s("t", {}), keys(await w("o", { a: 1 })));
const forms: [string, () => unknown][] = [
  ["argument", argument], ["arguments", twoArguments], ["chain", chain], ["index", index], ["condition", condition],
  ["loop", loop], ["spread", spread], ["body", body], ["class key", classKey], ["generator", generated], ["earlier", earlier],
];
const early = forms.map(([name, f]) => start(name, f));

const keys = Object.keys;
const assign = Object.assign;
const isArray = Array.isArray;
const json = Response.json;

async function argument() { return keys(await w("o", { a: 1, b: 2 })).length; }
async function twoArguments() { return assign(s("t", {}), await w("x", { x: 1 }), s("y", { y: 2 })); }
async function chain() { return keys(await w("o", { a: 1, b: 2 })).slice(await w("i", 1)).join(s("j", "-")); }
async function index() { return keys(s("o", { a: 1 }))[await w("i", 0)]; }
async function condition() { return isArray(await w("v", [1])) ? s("yes", 1) : s("no", 2); }
async function loop() { let t = ""; for (const k of keys(await w("o", { a: 1, b: 2 }))) t += await w(k, k); return t; }
async function spread() { return [...keys(await w("o", { a: 1 })), await w("z", "z")]; }
async function body() { return (await json(await w("v", { ok: 1 })).json()).ok; }
async function classKey() { class A { [keys(await w("o", { k: 1 }))[0]]() { return s("run", 7); } } return (new A() as any).k(); }
function* parts(): Generator<unknown, unknown, any> { return [keys(yield s("first", 0)), keys(yield s("second", 0)).length]; }
function generated() { const g = parts(); g.next(); g.next({ p: 1 }); return g.next({ q: 1, r: 2 }).value; }
async function inSwitch(op: number) {
  switch (op) {
    case 0:
      const names = Object.getOwnPropertyNames;
      return names(await w("o", { a: 1 }));
    default:
      return names(await w("o", { a: 1 }));
  }
}

// One computed name in a class that is defined again, in a function that calls no alias.
async function awaitedName(n: string) { class A { [await w(n, n)]() { return n; } } return (new A() as any)[n](); }
async function awaitedStatic(n: string) { class A { static [await w(n, n)]() { return n; } } return (A as any)[n](); }
async function awaitedAccessor(n: string) { class A { get [await w(n, n)]() { return n; } } return (new A() as any)[n]; }
function plainName(n: string) { class A { [s(n, n)]() { return n; } } return (new A() as any)[n](); }
function* yieldedName(): Generator<unknown, unknown, any> { class A { [yield s("ask", 0)]() {} } return Object.getOwnPropertyNames(A.prototype); }

async function main() {
  for (const result of early) await report("before", result);
  for (const [name, f] of forms) await report("after", start(name, f));
  for (const op of [0, 1]) await report("switch", start(String(op), () => inSwitch(op)));
  for (const n of ["k", "l"]) {
    for (const f of [awaitedName, awaitedStatic, awaitedAccessor, plainName]) await report("class", start(f.name, () => f(n)));
    await report("class", start("yieldedName", () => { const g = yieldedName(); g.next(); return g.next(n).value; }));
  }
}
main();
