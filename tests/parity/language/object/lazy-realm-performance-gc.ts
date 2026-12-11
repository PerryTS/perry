// Lazy realm step 3 under a moving collector: performance (with
// Performance.prototype and EventTarget.prototype) and the bags of namespace
// member functions are born at i == 10 of an allocating loop, and read back
// by fresh paths after the loop.
let keep: any = null;
let touched: any = null;
for (let i = 0; i < 50; i++) {
  keep = { v: i, next: i % 8 === 0 ? null : keep, s: "s" + i, a: [i, i + 1] };
  if (i === 10) {
    const g: any = globalThis;
    const p = g["perf" + "ormance"];
    touched = {
      p,
      k: keep,
      names: Object.getOwnPropertyNames(Math.abs).join(","),
      d: Object.getOwnPropertyDescriptor(JSON.stringify, "name"),
      proto: Object.getPrototypeOf(p),
      max: Math.max,
    };
    (Math.max as any).tagged = "t" + i;
  }
}
const g: any = globalThis;
console.log("perf", touched.p === performance, touched.proto === Performance.prototype, touched.p instanceof EventTarget, typeof touched.p.now());
console.log("chain", Object.getPrototypeOf(Performance.prototype) === EventTarget.prototype, typeof touched.p.addEventListener);
console.log("members", touched.names, touched.d.value, touched.d.writable, touched.max === Math.max, (Math.max as any).tagged);
console.log("keys", Object.getOwnPropertyNames(Math.max).join(","), Math.max.name, Math.max.length);
console.log("last", keep.v, keep.s, keep.a.join("-"), touched.k.v);
