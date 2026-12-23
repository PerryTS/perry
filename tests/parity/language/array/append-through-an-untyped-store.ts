// `u[i] = value` where the compiler does not know that `u` is an array: here
// one variable holds the receiver and then a `for...in` key, as minifiers
// write it. An append to a plain array and every case that must not be one.
// (An indexed key on `Array.prototype` is a unit test: a compiled program
// cannot add one.)
function fill(receiver: any, from: number, values: any[]) {
  "use strict";
  var u: any = [], i: any, out: any[] = [];
  u = receiver;
  for (i = 0; i < values.length; i++) {
    try { out.push((u[from + i] = values[i]) === values[i]); } catch (error: any) { out.push(error.name); }
  }
  for (u in { a: 1 }) out.push(u);
  return out.join();
}
const sloppy = new Function("receiver", "from", "values",
  "var u = receiver, i; for (i = 0; i < values.length; i++) u[from + i] = values[i]; for (u in { a: 1 }); return receiver;");
const show = (label: string, result: string, a: any) =>
  console.log(label, result, a.length, JSON.stringify(a), Object.keys(a).join());

for (const values of [[1, 2, 3], ["a", "b"], [{ x: 1 }, [2]], [1, "a", null, undefined, 2n === 2n, -0, NaN], [undefined]]) {
  const a: any[] = [];
  show("plain", fill(a, 0, values), a);
}
const many: any[] = [];
fill(many, 0, Array.from({ length: 5000 }, (_, i) => (i % 3 ? { i } : i)));
console.log("growth", many.length, many[4999].i, many[4998], many.every((v, i) => (i % 3 ? v.i === i : v === i)));
const alias: any[] = [0], other = alias;
fill(alias, 1, Array.from({ length: 100 }, (_, i) => i + 1));
console.log("alias", other === alias, other.length, other[100]);
const self: any[] = [];
fill(self, 0, [self, self]);
console.log("itself", self[0] === self, self[1] === self, self.length);

const holes: any[] = [, 1, ,];
show("holes", fill(holes, 3, ["end"]), holes);
show("fills a hole", fill(holes, 0, ["start"]), holes);
const gap = [1];
show("above length", fill(gap, 3, ["far"]), gap);
const sparse: any[] = [];
sparse[3000000] = "far";
fill(sparse, 3000001, ["next"]);
console.log("sparse", sparse.length, sparse[3000001], Object.keys(sparse).join());
const keys = [1];
show("not an index", [fill(keys, -1, ["m"]), fill(keys, 1.5, ["h"]), fill(keys, NaN, ["n"])].join(" "), keys);
const top: any[] = [];
top.length = 2 ** 32 - 1;
console.log("top", fill(top, 2 ** 32 - 1, ["t"]), top.length, Object.keys(top).join());
const named: any = [1];
named.extra = "e";
show("named property", fill(named, 1, [2]), named);

for (const lock of [Object.freeze, Object.seal, Object.preventExtensions]) {
  const a: any = lock([1]);
  show(lock.name, fill(a, 1, [2, 3]), a);
  console.log("  sloppy", sloppy(a, 1, [2]).length);
}
const fixed: any = Object.defineProperty([1], "length", { writable: false });
show("length not writable", fill(fixed, 1, [2]), fixed);
const defined: any = Object.defineProperty([1], "0", { value: 5, writable: false, configurable: true });
show("element not writable", fill(defined, 1, [2]), defined);

class Sub extends Array { get tag() { return "sub"; } }
const sub: any = new Sub();
console.log("subclass", fill(sub, 0, ["a", "b"]), sub.length, sub.tag, JSON.stringify(sub));
const log: string[] = [];
const proxy = new Proxy([] as any[], {
  set(t, k, v, r) { log.push(`set ${String(k)}`); return Reflect.set(t, k, v, r); },
  defineProperty(t, k, d) { log.push(`define ${String(k)}`); return Reflect.defineProperty(t, k, d); },
});
console.log("proxy", fill(proxy, 0, ["p", "q"]), proxy.length, log.join());
const like: any = { length: 0 };
show("array-like", fill(like, 0, ["x"]), like);
console.log("arguments", (function (..._rest: any[]) { const a: any = arguments; return [fill(a, a.length, ["z"]), a.length, a[1]].join(); })(1));
const bytes = new Uint8Array(1);
console.log("typed array", fill(bytes, 1, [7]), bytes.length, bytes[1]);

let setting = "";
const own: any[] = [];
Object.setPrototypeOf(own, Object.create(Array.prototype, { 0: { set(v) { setting += `own prototype ${v}`; }, configurable: true } }));
console.log("own prototype", fill(own, 0, ["v"]), own.length, setting);
