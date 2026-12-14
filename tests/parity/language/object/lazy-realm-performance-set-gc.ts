// Lazy realm step 3: the replaceable setter keeps a young big object in its
// capture (old closure -> young value); churn forces minors and fulls; the
// value must survive and be read back through the getter and the accessor.
let churn: any = null;
function pressure(n: number): void {
  for (let i = 0; i < n; i++) churn = { v: i, next: i % 16 === 0 ? null : churn, s: "c" + i, a: [i, i + 1] };
}
const g: any = globalThis;
const big: any = { tag: "big", items: [] as any[], nested: { deep: { s: "x".repeat(50) } } };
for (let i = 0; i < 20000; i++) big.items.push({ i, s: "item" + i, arr: [i, i * 2] });
g["perf" + "ormance"] = big;
pressure(300000);
const d: any = Object.getOwnPropertyDescriptor(globalThis, "performance");
pressure(300000);
console.log("kind", typeof d.get, typeof d.set, d.get.name, d.set.name, d.enumerable, d.configurable);
console.log("same", g["perf" + "ormance"] === big, performance === big);
let sum = 0;
for (let i = 0; i < 20000; i++) sum += big.items[i].arr[1] + big.items[i].s.length;
console.log("big", big.tag, big.items.length, sum, big.nested.deep.s.length);
pressure(300000);
console.log("again", g["perf" + "ormance"] === big, g["perf" + "ormance"].items[19999].s, churn.v);
