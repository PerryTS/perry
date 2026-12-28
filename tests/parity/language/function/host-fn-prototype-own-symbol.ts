// A program's Symbol.toPrimitive on the prototype object of a host function
// runs, also when it was stored through a function chosen at run time.
class Counter {
  hits = 0;
  bump(by: number): number { this.hits += by; return this.hits; }
}
const c = new Counter();
const p: any = (setTimeout as any).prototype;
console.log("before", `${p}`, c.hits);
p[Symbol.toPrimitive] = function (hint: string) { c.bump(1); return hint === "number" ? 42 : "own " + hint; };
const out = new Float32Array(1);
out[0] = p;
console.log("own", `${p}`, p + "", +p, out[0], c.hits);
p[Symbol.iterator] = function* () { yield c.bump(10); yield 2; };
console.log("iterator", [...p].join(), c.hits);
p[Symbol.toStringTag] = "Timer";
console.log("tag", Object.prototype.toString.call(p), Object.getOwnPropertySymbols(p).length);
const names = ["queueMicrotask", "fetch", "structuredClone"];
const pick: any = (globalThis as any)[names[process.argv.length % 3]];
pick.prototype[Symbol.toPrimitive] = () => { c.bump(100); return "picked"; };
console.log("picked", names.map((n) => `${(globalThis as any)[n].prototype}`).filter((s) => s === "picked").length, c.hits);
const key: any = ["prototype", "name"][process.argv.length > 99 ? 1 : 0];
(atob as any)[key][Symbol.toPrimitive] = () => { c.bump(1000); return "by key"; };
console.log("by key", `${(atob as any).prototype}`, c.hits);
