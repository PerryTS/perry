// A split local: each stretch of a binding between its writes is its own
// value. A guard of an earlier stretch says nothing about a later one, also
// where the write is nested in an expression or a loop.
function use(n: number): number { return n & 1; }
function plain(c: number, p: number, arr: number[]): string {
  const P = p & 65535;
  let d = c & 255;
  if (d > 20) return "big";
  const t = use(d);
  use(d = 1000);
  if (P >= d) return "out";
  const q = P;
  return "in:" + (q <= 20) + ":" + (q > 20) + ":" + arr[q] + ":" + (q + t);
}
function direct(c: number, p: number, arr: number[]): string {
  const P = p & 65535;
  let d = c & 255;
  if (d > 20) return "big";
  const t = use(d);
  use(d = 1000);
  if (d - P < 4) return "out";
  const q = P;
  return "in:" + (q <= 16) + ":" + (q > 16) + ":" + arr[q] + ":" + (q + t);
}
function named(c: number, p: number, arr: number[]): string {
  const P = p & 65535;
  let d = c & 255;
  if (d > 20) return "big";
  const t = use(d);
  use(d = 1000);
  const v = d - P;
  if (v < 4) return "out";
  const q = P;
  return "in:" + (q <= 16) + ":" + (q > 16) + ":" + arr[q] + ":" + (q + t);
}
function up(p: number, arr: number[]): string {
  const P = p & 65535;
  var d = 10; const t = use(d); use(d = 1000);
  const v = d - P;
  if (v < 4) return "out";
  const q = P;
  return "in:" + (q <= 6) + ":" + (q > 6) + ":" + arr[q] + ":" + (q + t);
}
function down(p: number, arr: number[]): string {
  const P = p & 65535;
  var d = 1000; const t = use(d); use(d = 10);
  const v = d - P;
  if (v < 4) return "out";
  const q = P;
  return "in:" + (q <= 6) + ":" + (q > 6) + ":" + arr[q] + ":" + (q + t);
}
function kept(c: number, p: number, arr: number[]): string {
  let d = c & 255;
  if (d > 20) return "big";
  const t = use(d);
  use(d = 1000);
  if (p > 3) { d = 5; }
  const q = d;
  return "kept:" + (q <= 20) + ":" + (q > 20) + ":" + arr[q] + ":" + (q + t);
}
function len(s: string, p: number): string {
  const P = p & 65535;
  let q = s;
  if (q.length > 3) return "long";
  const t = use(q.length);
  use((q = "abcdefghijklmnopqrstuvwxyz").length);
  if (P >= q.length) return "out";
  const r = P;
  return "in:" + (r <= 3) + ":" + (r > 3) + ":" + (r + t);
}
// the write sits in a loop
function looped(c: number, p: number, arr: number[]): string {
  const P = p & 65535;
  let d = c & 255;
  if (d > 20) return "big";
  let t = use(d);
  for (;;) { d = 1000; t += 1; if (t > 1) break; }
  const v = d - P;
  if (v < 4) return "out";
  const q = P;
  return "in:" + (q <= 16) + ":" + (q > 16) + ":" + arr[q] + ":" + (q + t);
}
// the index is guarded by the length, then written again
function index(p: number, arr: number[]): string {
  let i = p & 65535;
  if (i >= arr.length) return "out";
  const t = use(i);
  use(i = 5000 + t);
  return "at:" + arr[i];
}
function indexLoop(arr: number[], far: number): string {
  let s = "";
  for (let i = 0; i < arr.length; i++) {
    if (i > 2) break;
    s += arr[i] + ",";
    use(i = far + i);
    s += arr[i] + ";";
    i = i - far;
  }
  return s;
}
// the array is guarded, then replaced
function swapped(p: number, big: number[], small: number[]): string {
  const i = p & 65535;
  let a = big;
  if (i >= a.length) return "out";
  const t = use(a.length);
  use((a = small).length);
  return "at:" + a[i] + ":" + t;
}
const arr: number[] = [];
for (let i = 0; i < 1001; i++) arr.push(i * 3);
const few = [7, 8, 9];
for (let i = 0; i < 1100; i += (i < 30 || i > 990) ? 1 : 97)
  console.log(i, plain(i, i, arr), plain(7, i, arr), direct(7, i, arr), named(i % 40, i, arr), up(i, arr), down(i, arr),
    kept(i, i, arr), kept(9, i % 7, arr), len(String(i), i), looped(5, i, arr), index(i, arr), swapped(i, arr, few));
console.log(indexLoop(arr, 5000));

// Past int32: a bound taken from the earlier stretch would make the
// guarded value a small integer.
function bigKept(c: number, p: number): number {
  let d = c & 255;
  if (d > 20) return -1;
  const t = use(d);
  use(d = 5000000000);
  if (p > 3) { d = 5; }
  const q = d;
  return q + t;
}
function bigPlain(c: number, x: number): number {
  let d = c & 255;
  if (d > 20) return -1;
  const t = use(d);
  use(d = 12000000000);
  if (x >= d) return -2;
  if (x < 0) return -3;
  return x + t;
}
function bigDirect(c: number, x: number): number {
  let d = c & 255;
  if (d > 20) return -1;
  const t = use(d);
  use(d = 12000000000);
  if (d - x < 4) return -2;
  if (x < 0) return -3;
  return x + t;
}
function bigNamed(c: number, x: number): number {
  let d = c & 255;
  if (d > 20) return -1;
  const t = use(d);
  use(d = 12000000000);
  const v = d - x;
  if (v < 4) return -2;
  if (x < 0) return -3;
  const y = x;
  return y + t;
}
function lead(x: number, c: number): number {
  var d = 10; use(d); use(d = 12000000000);
  const v = d - x;
  if (v < 4) return -2;
  if (x < 0) return -3;
  return x + c;
}
function loopBig(c: number): number {
  let d = c & 255;
  if (d > 20) return -1;
  const t = use(d);
  use(d = 9000000000);
  let s = 0;
  for (let i = 0; i < d; i = i * 3 + 1) s = i;
  return s + t;
}
for (let i = 0; i < 40; i++) {
  const x = i * 350000000;
  console.log(i, bigKept(i, i % 6), bigPlain(i, x), bigDirect(i, x), bigNamed(i, x), lead(x, i), loopBig(i));
}

// The key is below the length where the guard tested it; the write in the
// argument stores a value past the end.
function sink(n: number): number { return n & 7; }
function make(n: number): number[] {
  const src: number[] = [];
  for (let k = 0; k < n; k++) src.push((k * 7) & 1023);
  return src;
}
function readPast(n: number): string {
  const xs = make(n);
  let k = n & 7;
  if (k >= xs.length) return "out";
  sink(k);
  sink(k = (n & 7) + 5000);
  const v = xs[k];
  return "past:" + v + ":" + (v === undefined);
}
function sumPast(n: number): number {
  const xs = make(n);
  let s = 0;
  let k = n & 7;
  if (k < xs.length) { sink(k); sink(k = (n & 7) + 5000); s += xs[k]; }
  return s;
}
function derivedPast(n: number): string {
  const xs = make(n);
  let s = "";
  let k = n & 7;
  if (k < xs.length) {
    sink(k);
    sink(k = (n & 7) + 40);
    let j = k;
    while (j >= 38) { s += xs[j] + ","; j--; }
  }
  return s;
}
function storePast(n: number): string {
  const xs = make(n);
  let k = n & 7;
  if (k < xs.length) { sink(k); sink(k = (n & 7) + 60); xs[k] = 1; }
  let holes = 0;
  for (let i = 0; i < xs.length; i++) if (xs[i] === undefined) holes++;
  return xs.length + ":" + holes + ":" + (50 in xs);
}
// the array is replaced between the guard of the key and the read or store
const N = process.argv.length > 90 ? 9 : 3;
function swapRead(a: number[], b: number[], n: number): any {
  let xs = a;
  const k = n & 7;
  if (k >= xs.length) return "out";
  const t = seen(xs);
  seen(xs = b);
  const v = xs[k];
  return String(v) + t;
}
function swapStore(a: number[], b: number[], n: number): any {
  let xs = a;
  const k = n & 7;
  if (k >= xs.length) return "out";
  const t = seen(xs);
  seen(xs = b);
  xs[k] = 42;
  return b.length + ":" + String(b[k]) + ":" + (1 in b) + t;
}
console.log(swapRead([1, 2, 3, 4, 5], [7], N), swapStore([1, 2, 3, 4, 5], [7], N));
function codePast(s: string): string {
  let o = "";
  for (let i = 0; i < s.length; i++) {
    o += s.charCodeAt(i) + ",";
    if (i === 2) { sink(i = 5000); o += s.charCodeAt(i) + ";"; }
  }
  return o;
}
// one test reads two values of the local
function twoValues(n: number): string {
  const xs = make(n);
  let k = n & 3;
  if (sink(k) + sink(k = (n & 3) + 2) >= 0 && k < xs.length) {
    const a = xs[k];
    sink(k = (n & 7) + 5000);
    return a + ":" + xs[k];
  }
  return "out";
}
function twoBounds(c: number): number {
  let d = c & 255;
  if (d > 20) return -1;
  const t = use(d);
  if (use(d) + use(d = 9000000000) >= 0 && d > 5) { const q = d; return q + t; }
  return t;
}
// the keys walked are those of the object the loop reads
function seen(o: any): number { return o === null ? 1 : 0; }
function keys(q: any): string {
  const t: any = { a: 1, b: 500, c: 7 };
  let o: any = { a: 7 };
  if (o === q) return "same";
  let s = "" + seen(o);
  seen(o = { b: 8, c: 9 });
  for (const k of Object.keys(o)) { s += k + t[k] + o[k]; }
  const d: any = {};
  for (const k of Object.keys(o)) d[k] = o[k];
  for (const k in o) s += k + o[k];
  return s + JSON.stringify(d);
}
function keySum(q: any): number {
  const t: any = { a: 1, b: 500 };
  let o: any = { a: 7 };
  if (o === q) return 0;
  let s = seen(o);
  seen(o = { b: 8 });
  for (const k of Object.keys(o)) { const h = t[k]; s += h; }
  return s;
}
function keyBig(q: any): string {
  const t: any = { a: 1, b: 5000000000 };
  let o: any = { a: 7 };
  if (o === q) return "";
  let s = seen(o);
  seen(o = { b: 8 });
  let r = "";
  for (const k of Object.keys(o)) { const h = t[k]; s += h; r += (h > 3) + ":" + (h | 0) + ":" + h + ","; }
  return r + s;
}
console.log(keySum(null), keyBig(null));
for (let n = 0; n < 24; n++)
  console.log(n, readPast(n), sumPast(n), derivedPast(n), storePast(n), twoValues(n), twoBounds(n), keys(n));
console.log(codePast("abcdef"), codePast("ab"));
