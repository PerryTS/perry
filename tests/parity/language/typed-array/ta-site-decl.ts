// R-TA-SITE-DECL: element reads and stores through a binding declared
// `Uint8Array` (the HIR's byte spelling) take the facts' proven path where
// every receiver value is a `new Uint8Array(n)` owner, and keep the checked
// path for views, other kinds and detached buffers.
const N = Number(process.argv[2] ?? "16") | 0;

function fill(d: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) d[i] = (i * 37 + 11) & 0xff;
}
function sum(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s += d[i];
  return s;
}
function edges(d: Uint8Array): string {
  const k = 1.5;
  const neg = -1;
  return [d[d.length], d[k], d[neg], d[NaN as any], d["2" as any], d[0] == ("11" as any)].join(",");
}
function stores(d: Uint8Array): string {
  d[0] = 300;
  d[1] = -1;
  d[2] = 2.9;
  d[3] = NaN;
  d[4] = "7" as any;
  d[5] = { valueOf() { return 42; } } as any;
  d[d.length] = 9;
  d[1.5] = 9;
  d[-1] = 9;
  return Array.from(d.subarray(0, 6)).join(",") + " " + (d as any)[1.5] + " " + (d as any)[-1];
}
function diff(out: Uint8Array, a: Uint8Array, b: Uint8Array, bpp: number): void {
  for (let i = 0; i < a.length; i++) {
    const left = i >= bpp ? a[i - bpp] : 0;
    out[i] = (a[i] - ((left + b[i]) >> 1)) & 0xff;
  }
}

const a = new Uint8Array(N);
const b = new Uint8Array(N);
const o = new Uint8Array(N);
fill(a, N);
fill(b, N >> 1);
diff(o, a, b, 3);
console.log(sum(a), sum(b), sum(o), edges(a), stores(new Uint8Array(8)));

// Controls: one declared parameter receiving a view, another kind, a
// detached owner. The checked path must read the right element of each.
function readAt(v: Uint8Array, i: number): number | undefined {
  return v[i];
}
function writeAt(v: Uint8Array, i: number, x: number): void {
  v[i] = x;
}
const base = new Uint8Array(N);
fill(base, N);
const view = base.subarray(4, 10);
const wide = new Int16Array([-2, 1000, 3]);
console.log(readAt(base, 5), readAt(view, 1), readAt(view, 6), readAt(wide as any, 1));
writeAt(view, 0, 77);
writeAt(wide as any, 0, 70000);
console.log(base[4], wide[0]);
const owned = new Uint8Array(4);
fill(owned, 4);
const moved = owned.buffer.transfer();
writeAt(owned, 0, 5);
console.log(readAt(owned, 0), owned.length, new Uint8Array(moved)[0]);

// GC-safety: a valueOf that allocates (~1 MB of small objects) runs between
// the receiver load and the store, on a young receiver. The byte and the
// length must be intact afterwards (Uint8Array and Buffer).
function churn(): number {
  const keep: object[] = [];
  for (let k = 0; k < 16384; k++) keep.push({ k, s: "x" + k });
  return keep.length === 16384 ? 7 : 0;
}
function gcStore(d: Uint8Array, i: number): void {
  d[i] = { valueOf() { return churn(); } } as any;
}
// Same store through a binding only ever given a `new Uint8Array` owner:
// the proven path must survive the GC inside valueOf.
function gcStoreOwned(d: Uint8Array, i: number, v: any): void {
  d[i] = v;
}
const young = new Uint8Array(32);
gcStore(young, 3);
const young2 = new Uint8Array(32);
gcStoreOwned(young2, 6, { valueOf() { return churn(); } });
console.log(young2[6], young2.length, young2[5]);
const yb = Buffer.alloc(32);
gcStore(yb, 5);
console.log(young[3], young.length, yb[5], yb.length, young[2], yb[4]);

// Proven-site loop whose body allocates: the poll in the loop can move the
// young receiver; every access after it must use the moved object.
function allocLoop(d: Uint8Array, n: number): number {
  let s = 0;
  const trash: object[] = [];
  for (let i = 0; i < n; i++) {
    d[i] = (i * 7 + 3) & 0xff;
    trash.push({ i, a: [i, i + 1] });
    if (trash.length > 512) trash.length = 0;
    s = (s + d[i] * (i + 1)) >>> 0;
  }
  return s;
}
const big = new Uint8Array(20000);
const cs = allocLoop(big, big.length);
let tot = 0;
for (let i = 0; i < big.length; i++) tot = (tot + big[i]) >>> 0;
console.log(cs, tot, big.length);
