// R-LATE-SLOTS: an accessor defined on the object before a late key's first
// store: the key is added to an object that carries descriptors, off the
// family layout, so the literal has no late slots.
const a: any = {};
Object.defineProperty(a, "lazy", { get() { return "C:" + (a.n || 0); }, enumerable: true, configurable: true });
a.n = 7;
console.log(a.lazy, a.n, Object.keys(a).join(","));
function mk(i: number): any {
  const o: any = {};
  Object.defineProperty(o, "twice", { get() { return (o.v | 0) * 2; }, configurable: true });
  if (i & 1) o.v = i;
  o.w = "w" + i;
  return o;
}
let t = 0;
for (let i = 0; i < 200; i++) { const o = mk(i); t += o.twice + o.w.length + (o.v === undefined ? 1 : 0); }
console.log(t);
