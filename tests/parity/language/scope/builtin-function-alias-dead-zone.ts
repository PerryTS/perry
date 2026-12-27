// A const that holds a builtin function is read by each call through it, before the
// arguments are evaluated: in its dead zone the read throws.

const attempt = (f: () => unknown): string => {
  try { return String(f()); } catch (e) { return (e as Error).name + ": " + (e as Error).message; }
};
const evaluated: string[] = [];
const arg = <T>(name: string, value: T): T => { evaluated.push(name); return value; };

const uses: [string, () => unknown][] = [
  ["keys", () => countKeys({ a: 1, b: 2 })],
  ["slice", () => firstKeys({ a: 1, b: 2, c: 3 })],
  ["join", () => joinedKeys({ a: 1, b: 2 })],
  ["indexOf", () => keyIndex({ a: 1, b: 2 }, "b")],
  ["includes", () => hasValue({ a: 1, b: 2 }, 2)],
  ["assign", () => merged({ a: 1 }, { b: 2 })],
  ["isArray", () => isList([1])],
  ["json", () => status({ ok: true })],
  ["method", () => new Reader().read({ a: 1 })],
  ["default", () => withDefault()],
  ["retyped", () => retyped()],
];
const run = (when: string) => {
  for (const [name, use] of uses) console.log(when, name, attempt(use));
  console.log(when, "arguments", evaluated.splice(0).join());
};
class Reader {
  read(o: object) { return keys(arg("method", o)).length; }
}
run("before");

const keys = Object.keys;
const values = Object.values;
const assign = Object.assign;
const isArray = Array.isArray;
const json = Response.json;

function countKeys(o: object) { return keys(arg("keys", o)).length; }
function firstKeys(o: object) { return keys(o).slice(0, 2); }
function joinedKeys(o: object) { return keys(o).join("+"); }
function keyIndex(o: object, k: string) { return keys(o).indexOf(k); }
function hasValue(o: object, v: unknown) { return values(o).includes(v); }
function merged(a: object, b: object) { return JSON.stringify(assign(a, b)); }
function isList(v: unknown) { return isArray(arg("isArray", v)); }
function status(v: unknown) { const r = json(arg("json", v)); return r.status; }
function withDefault(n = keys({ a: 1 }).length) { return n; }
// The declared type does not hold: the variable is an ordinary object after the store.
function retyped() { let a: number[] = [1]; a = assign({}, { x: 1 }) as any; return a.length; }
run("after");

function inSwitch(op: number): unknown {
  switch (op) {
    case 0:
      const ownKeys = Object.keys;
      return ownKeys({ a: 1 }).length;
    case 1:
      return ownKeys(arg("switch", { a: 1 })).length;
    case 2:
      return (() => ownKeys({ a: 1 }).length)();
    case 3:
      const copy = Object.assign;
    default:
      let a: number[] = [1];
      a = copy({}, { x: 1 }) as any;
      return a.length;
  }
}
for (const op of [0, 1, 2, 3, 4]) console.log("switch", op, attempt(() => inSwitch(op)));
console.log("switch arguments", evaluated.splice(0).join());

function inFunction(): string {
  const early = attempt(() => names({ a: 1 }));
  const ownNames = Object.getOwnPropertyNames;
  function names(o: object) { return ownNames(o).join(); }
  const late = () => ownNames({ b: 1 }).join();
  return [early, names({ a: 1 }), late(), ownNames({ c: 1 }).join()].join(" | ");
}
console.log(inFunction());

function perIteration(): string {
  const seen: string[] = [];
  for (let i = 0; i < 2; i++) {
    const read = () => list({ a: i })[0];
    seen.push(attempt(read));
    const list = Object.values;
    seen.push(attempt(read));
  }
  return seen.join(" | ");
}
console.log(perIteration());
