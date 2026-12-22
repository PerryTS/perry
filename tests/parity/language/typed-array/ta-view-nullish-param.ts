// R-TA-SITE-NULLISH-VIEW (F1): a `subarray` view reaches element sites through
// an array-pattern destructuring, whose bindings the facts also give
// `undefined`. The sites keep the view kind with the nullish bit: one
// receiver test, then the view's own length and its owner's storage.
function mk(n: number): [Uint8Array, number] {
  const u8 = new Uint8Array(n + 4);
  for (let i = 0; i < u8.length; i++) u8[i] = (i * 7 + 3) & 255;
  return [u8.subarray(1), 1];
}

function sum(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += d[i];
  return s;
}

function one(d: Uint8Array, i: number): number {
  return d[i];
}

function fill(d: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) d[i] = (d[i] + i) & 255;
}

function same(d: Uint8Array, a: number, b: number, n: number): number {
  let m = 0;
  while (m < n && d[a + m] === d[b + m]) m++;
  return m;
}

const N = Number(process.argv[2] || "40");
const [v, n] = mk(N);
console.log(sum(v, v.length), one(v, 3), one(v, 1000), one(v, -1), one(v, 1.5), n, v.length);
fill(v, v.length);
console.log(sum(v, v.length), one(v, 0), one(v, v.length - 1), same(v, 0, 1, 8), same(v, 2, 2, 8));
const [w] = mk(8);
w[2] = 300;
w[3]++;
w[4] += 1000;
console.log(Array.from(w).join(","), sum(w, 100));
