// The key list of a function, class, Map, Set, Error or array never runs an accessor of it; Object.values / entries read
// each key once, in key order; console.log names an accessor and does not run it.
import { inspect } from "node:util";
let calls = 0;
const def = (o: any, k: string): any =>
  Object.defineProperty(o, k, { enumerable: true, configurable: true, get() { calls++; return 7; } });
const show = (name: string, v: unknown) => { console.log(name, JSON.stringify(v), calls); calls = 0; };
class K { }
const holders: [string, any][] = [
  ["function", function () { return 1; }], ["arrow", () => 1], ["bound", (function () { return 1; }).bind(null)],
  ["class", K], ["map", new Map([[1, 2]])], ["set", new Set([1])], ["date", new Date(5)], ["regexp", /a/g],
];
for (const [name, o] of holders) {
  def(o, "late"); o.data = 1; def(o, "last");
  const seen: string[] = []; for (const k in o) seen.push(k);
  show(name + " for-in", seen.sort());
  show(name + " keys", Object.keys(o).sort());
  show(name + " values", Object.values(o).sort());
  show(name + " entries", Object.entries(o).length);
  show(name + " fromEntries", Object.fromEntries(Object.entries(o)).late);
  show(name + " assign", (Object.assign({}, o) as any).last);
}
// Own-key order: indices first, then creation order, accessors among the data keys.
const f: any = function () { return 1; };
def(f, "b"); f.a = 1; f[2] = 1; def(f, "1");
show("order", [Object.keys(f), Object.values(f)]);
// A getter that deletes or hides a later key: that key is not read (7.3.23 step 3.a).
const g: any = function () { return 1; };
Object.defineProperty(g, "first", { enumerable: true, get() { delete g.gone; Object.defineProperty(g, "hid", { enumerable: false }); return 1; } });
g.gone = 2; g.hid = 3; g.kept = 4;
console.log(Object.entries(g));
// Array keys().
const a: any = [1, 2, 3]; def(a, "1");
show("keys()", [...a.keys()]); show("entries()", [...a.entries()]);
// console.log
const h: any = function named() { return 1; }; h.a = 1; def(h, "late");
class S { } Object.defineProperty(S, "st", { enumerable: true, set(v: any) { calls++; } });
const e: any = new Error("x"); e.stack = "Error: x"; def(e, "late");
console.log(h); console.log(S); console.log(String((e.late, calls)));
calls = 0; const text = inspect(e);
console.log(text.includes("late: [Getter]"), calls);
