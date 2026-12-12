// Lazy realm step 3: the first read of performance happens while a full
// collection is open (a large old allocation just before it); the born
// singleton, Performance.prototype and EventTarget.prototype must be sound.
let churn: any = null;
const olds: any[] = []; let kept: any = null;
for (let i = 0; i < 400000; i++) churn = { v: i, next: i % 16 === 0 ? null : churn, s: "c" + i };
for (let r = 0; r < 6; r++) {
  const big: number[] = [];
  for (let i = 0; i < 1500000; i++) big.push(i + r);
  olds.push(big);
  if (r === 3) {
    const g: any = globalThis;
    const p = g["perf" + "ormance"];
    for (let i = 0; i < 200000; i++) churn = { v: i, next: i % 16 === 0 ? null : churn, s: "d" + i };
    console.log("perf", typeof p.now(), p === performance, Object.getPrototypeOf(p) === Performance.prototype,
      Object.getPrototypeOf(Performance.prototype) === EventTarget.prototype, p instanceof EventTarget);
    kept = [p, Performance.prototype, EventTarget.prototype];
  }
}
for (let i = 0; i < 400000; i++) churn = { v: i, next: i % 16 === 0 ? null : churn, s: "e" + i };
const o: any = kept;
console.log("after", o[0] === performance, o[1] === Performance.prototype, o[2] === EventTarget.prototype, typeof performance.addEventListener);
console.log("sum", olds.length, olds[0][1499999], olds[5][7], churn.v);
