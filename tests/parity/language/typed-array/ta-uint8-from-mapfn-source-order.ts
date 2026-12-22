// #17148: `Uint8Array.from(source, mapFn)` reads an iterable source fully before the first callback,
// and an array-like one index by index, between callbacks.
const b = [1, 2];
console.log(Uint8Array.from(b, (x, i) => { if (i === 0) b[1] = 9; return x; }).join(","));
const grow = [1, 2];
console.log(Uint8Array.from(grow, (x) => { grow.push(7); return x * 2; }).join(","));
const t = { k: 3 };
console.log(Uint8Array.from([1, 2], function (this: any, x) { return x + this.k; }, t).join(","));
console.log(Uint8Array.from({ length: 2, 0: 5, 1: 6 } as any, (x: number, i) => x + i).join(","));
console.log(Uint8Array.from(new Set([300, 4]), (x) => x).join(","));
class Sub extends Int16Array {}
function Custom(this: any, n: number) { return new Float64Array(n); }
const from: any = (Object.getPrototypeOf(Uint8Array) as any).from;
for (const C of [Uint8Array, Int16Array, Sub, Custom] as any[]) {
  const src: any = { length: 2, 0: 1, 1: 2 };
  console.log(from.call(C, src, (x: number, i: number) => { if (i === 0) src[1] = 9; return x; }).join(","));
  const log: string[] = [];
  const proto = { get 1() { log.push("get 1"); return 4; } };
  const lazy: any = Object.create(proto, { length: { get() { log.push("length"); return 3; } }, 0: { get() { log.push("get 0"); return 3; } } });
  console.log(from.call(C, lazy, (x: any, i: number) => { log.push("map " + i); return x ?? 7; }).join(","), log.join());
}
const direct: any = { length: 2, 0: 1, 1: 2 };
console.log(Uint8Array.from(direct, (x: number, i) => { if (i === 0) direct[1] = 9; return x; }).join(","));
for (const C of [Uint8Array, Int16Array, Custom] as any[]) {
  const target: any = { length: 2, 0: 1, 1: 2 };
  const traps: string[] = [];
  const seen = { get(t: any, k: any) { traps.push(String(k)); return t[k]; } };
  console.log(from.call(C, new Proxy(target, seen), (x: number, i: number) => { if (i === 0) target[1] = 9; return x; }).join(","), traps.join());
  const list = [1, 2];
  console.log(from.call(C, new Proxy(list, {}), (x: number, i: number) => { if (i === 0) list[1] = 9; return x; }).join(","));
}
