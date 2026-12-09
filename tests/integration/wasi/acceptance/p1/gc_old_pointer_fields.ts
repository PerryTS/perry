// Old parents whose young children hang off a machine-pointer field rather
// than a JS value slot: an object's meta record (computed-key and global
// properties), a closure's property bag, a class expression's statics and a
// Map's entry store. On wasm32 those fields are four bytes, so a minor
// collection must reach them through the parent's descriptor, never through
// the eight-byte remembered-slot bitmap. The churn allocates enough for many
// minors after the parents are old.
const keep: any[] = [];
function churn(n: number): void {
  for (let i = 0; i < n; i++) {
    const o = { i, s: "x" + i, a: [i, i + 1] };
    if (i % 97 === 0) keep.push(o);
  }
}
function key(name: string): string { return name; }

const Expr = class { static r() { return "static"; } };
const computed: any = {};
const fn: any = function () { return 1; };
const map = new Map<number, any>();
churn(200000);

computed[key("late")] = { label: "computed" };
fn.extra = { label: "closure" };
(globalThis as any).marker = { label: "global" };
(globalThis as any).count = 7;
for (let i = 0; i < 64; i++) map.set(i, { label: "map" + i });
churn(600000);

console.log(typeof Expr.r, Expr.r());
console.log(computed.late.label, fn.extra.label, fn());
console.log((globalThis as any).marker.label, (globalThis as any).count);
console.log(map.size, map.get(0).label, map.get(63).label, keep.length);
