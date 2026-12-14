// An arguments object's own @@iterator (10.4.4.6 step 7) is an ordinary
// writable, configurable data property: every iteration of the object reads
// it, whether it still holds %Array.prototype.values%, was replaced, deleted
// or made an accessor.
const show = (run: () => any): string => {
  try {
    return JSON.stringify(run(), (_k, v) => (v === undefined ? "<u>" : v));
  } catch (e: any) {
    return e.constructor.name;
  }
};
const collect = (...xs: any[]): any[] => xs;
function all(tag: string, a: any): void {
  console.log(tag,
    "forof", show(() => { const r: any[] = []; for (const x of a) r.push(x); return r; }),
    "spread", show(() => [...a]),
    "mixed", show(() => [0, ...a, 9]),
    "call", show(() => collect(...a)),
    "from", show(() => Array.from(a)),
    "map", show(() => Array.from(a, (x: any, i: number) => [x, i])),
    "destr", show(() => { const [p, q, ...z] = a; return [p, q, z]; }),
    "set", show(() => [...new Set(a)]),
    "member", show(() => { const it = a[Symbol.iterator](); return [it.next(), it.next()]; }),
    "slice", show(() => Array.prototype.slice.call(a)));
}
function born(this: any): void { all("born", arguments); }
(born as any)(1, 2, 3);
(born as any)();
function replaced(this: any): void {
  (arguments as any)[Symbol.iterator] = function* (this: any) { yield "I"; yield this.length; };
  all("replaced", arguments);
}
(replaced as any)(1, 2, 3);
function strictReplaced(this: any): void {
  "use strict";
  (arguments as any)[Symbol.iterator] = function* () { yield "S"; };
  all("strict", arguments);
}
(strictReplaced as any)(1, 2, 3);
function deleted(this: any): void { delete (arguments as any)[Symbol.iterator]; all("deleted", arguments); }
(deleted as any)(1, 2, 3);
for (const v of [undefined, null, 5, "s", {}] as any[]) {
  (function (this: any): void { (arguments as any)[Symbol.iterator] = v; all("value " + String(v), arguments); } as any)(1, 2);
}
function getter(this: any): void {
  let reads = 0;
  Object.defineProperty(arguments, Symbol.iterator, { configurable: true, get() { reads++; return function* () { yield "G"; }; } });
  const a: any = arguments;
  const n: number[] = [];
  const count = (f: () => void): void => { const b = reads; f(); n.push(reads - b); };
  count(() => { for (const _x of a) { /* empty */ } });
  count(() => { void [...a]; });
  count(() => { const [p] = a; void p; });
  count(() => { Array.from(a); });
  count(() => { Array.from(a, (x: any) => x); });
  console.log("getter reads", n.join());
  all("getter", arguments);
}
(getter as any)(1, 2);
function getterThrows(this: any): void {
  Object.defineProperty(arguments, Symbol.iterator, { get() { throw new RangeError("g"); } });
  all("getter throws", arguments);
}
(getterThrows as any)(1, 2);
// Restored, or replaced by the same function: the walk is the Array one.
function restored(this: any): void {
  const a: any = arguments;
  const values = a[Symbol.iterator];
  console.log("values", values === Array.prototype.values, values === [][Symbol.iterator]);
  a[Symbol.iterator] = 1;
  a[Symbol.iterator] = values;
  all("restored", a);
  delete a[Symbol.iterator];
  a[Symbol.iterator] = [].values;
  all("re-added", a);
  a[Symbol.iterator] = [].entries;
  all("entries", a);
}
(restored as any)(1, 2);
// Other edits of the object leave its @@iterator alone.
function edited(x: any): void {
  const a: any = arguments;
  a.extra = 1;
  all("extra", a);
  delete a[0];
  all("hole", a);
  a.length = 1;
  all("length 1", a);
  a.length = 4;
  all("length 4", a);
  Object.setPrototypeOf(a, null);
  all("null proto", a);
  void x;
}
(edited as any)(1, 2, 3);
function frozen(this: any): void { all("frozen", Object.freeze(arguments)); }
(frozen as any)(1, 2);
// Modified but still born-iterator objects take the general path and give the
// Array result: index overwritten, element past length, named property,
// deleted index, changed length, accessor index, mapped parameter, frozen.
function modified(this: any, p: any, q: any): void {
  const a: any = arguments;
  a[0] = "w";
  all("overwritten", a);
  a[5] = "far";
  all("past length", a);
  a[3] = "next";
  a.length = 4;
  all("past length used", a);
  a.name = "n";
  all("named", a);
  delete a[1];
  all("deleted index", a);
  a.length = 2;
  all("length 2", a);
  a.length = 0;
  all("length 0", a);
  a.length = 3;
  Object.defineProperty(a, 1, { configurable: true, enumerable: true, get() { return "acc"; } });
  all("accessor index", a);
  p = "mapped";
  all("mapped param", a);
  q = "q2";
  all("mapped param 2", a);
  void p; void q;
}
(modified as any)(1, 2, 3);
function modFrozen(this: any, p: any): void {
  const a: any = arguments;
  a[0] = "w";
  a.extra = 1;
  all("modified frozen", Object.freeze(a));
}
(modFrozen as any)(1, 2);
// Live walk: the body changes the object, and an early exit calls return.
function live(a0: any): void {
  const r: any[] = [];
  for (const x of arguments as any) { r.push(x); if (r.length === 1) { arguments[1] = "w"; arguments.length = 2; } }
  console.log("live", r.join());
  const log: string[] = [];
  (arguments as any)[Symbol.iterator] = () => ({ next() { log.push("next"); return { done: false, value: 1 }; }, return() { log.push("return"); return {}; } });
  for (const _x of arguments as any) break;
  const [p] = arguments as any;
  console.log("close", log.join(), p);
  (arguments as any)[Symbol.iterator] = () => 1;
  all("not an object", arguments);
  void a0;
}
(live as any)(1, 2, 3);
// A young iterator factory survives the walk's allocations.
function young(this: any, n: number): number {
  const a: any = arguments;
  a[Symbol.iterator] = function* () { for (let i = 0; i < 3; i++) yield { v: n + i, pad: new Array(50).fill(i) }; };
  let s = 0;
  for (const x of a) s += x.v;
  for (const x of [...a]) s += (x as any).v;
  for (const x of Array.from(a)) s += (x as any).v;
  return s;
}
let sum = 0;
for (let i = 0; i < 3000; i++) sum += (young as any)(i, i);
console.log("young", sum);
