// A packed loop tests its arrays and its running totals once, before the loop.
// These bodies write one of the locals that test was about.
function nums(n: number): any { const a: number[] = []; for (let i = 0; i < n; i++) a.push(i + 0.5); return a; }
let calls = 0;
// Converting it empties and refills the array with strings.
function spoiler(a: any[], n: number): any {
  return { valueOf() { calls++; a.length = 0; for (let i = 0; i < n; i++) a.push("s" + i); return 3; } };
}

// The array itself.
function rebind(a: number[], b: number[]): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) { s += a[i]; if (i === 2) a = b; }
  return s;
}
function rebindRange(a: any, b: any, n: number): any {
  let s = 0;
  for (let i = 0; i < n; i++) { s = s + a[i & 7] + a[(i + 1) & 7]; a = b; }
  return s;
}
console.log("rebind", rebind(nums(6), [10, 20, 30, 40, 50, 60, 70, 80] as any));
console.log("rebind range", rebindRange(nums(8), ["a", "b", "c", "d", "e", "f", "g", "h"], 6));

// A running total that becomes an object.
function total(a: number[], o: any): any {
  let acc: any = 0, s = 0;
  for (let i = 0; i < a.length; i++) { acc = a[i] > 2 ? o : 1; s = s + acc * 2 + a[i]; }
  return s;
}
function totalRange(a: any, o: any, n: number): any {
  let acc: any = 0, s = 0;
  for (let i = 0; i < n; i++) { acc = a[i & 7] > 2 ? o : 1; s = s + acc * 2 + a[(i + 1) & 7]; }
  return s;
}
// The declared type says number; nothing checks it.
function declared(a: number[], p: number): number {
  let acc = 0, s = 0;
  for (let i = 0; i < a.length; i++) { acc = p; s = s + acc * 2 + a[i]; }
  return s;
}
function declaredLast(a: number[], p: number): any {
  let acc = 0;
  for (let i = 0; i < a.length; i++) { acc = acc + a[i]; acc = p; }
  return acc;
}
{ const a = nums(8); console.log("total", total(a, spoiler(a, 8)), calls, a.length, a[7]); }
{ const a = nums(8); console.log("total range", totalRange(a, spoiler(a, 8), 8), calls, a.length, a[7]); }
{ const a = nums(8); console.log("declared", declared(a, spoiler(a, 8)), calls, a.length, a[7]); }
{ const a = nums(8); const o = spoiler(a, 8); console.log("declared last", declaredLast(a, o) === o, calls, a.length, a[7]); }

// The counter.
function counter(a: number[], x: any): number {
  let s = 0;
  for (let i: any = 0; i < a.length; i++) { s += a[i]; if (s > 100) break; if (i === 1) i = x; }
  return s;
}
{ const a = nums(8); console.log("counter", counter(a, { valueOf() { calls++; a[6] = 1000; return 4; } }), calls); }

// A binding of the body.
function binding(a: number[], o: any): any {
  let s = 0;
  for (let i = 0; i < a.length; i++) { const t = a[i] > 2 ? o : 1; s = s + t * 2 + a[i]; }
  return s;
}
function elementBinding(a: number[], o: any): any {
  let s = 0;
  for (let i = 0; i < a.length; i++) { let t: any = a[i]; if (i === 3) t = o; s = s + t * 2 + a[i]; }
  return s;
}
{ const a = nums(8); console.log("binding", binding(a, spoiler(a, 8)), calls, a.length, a[7]); }
{ const a = nums(8); console.log("element binding", elementBinding(a, spoiler(a, 8)), calls, a.length, a[7]); }

// Straight-line masked reads: the same test stands before a run of statements.
// `t` is tested; `o` holds objects whose conversion refills `t` with strings.
let table: any, answer = 0;
class Num { q = 1; valueOf() { calls++; const t = table; t.length = 0; for (let i = 0; i < 8; i++) t.push(String(i * 3)); return answer; } }
function straight(t: any, o: Num[], k: number): any {
  let x = 0, y = 0, z = 0;
  x = t[k & 7] ^ t[(k + 1) & 7];
  y = (o[k & 3] as any) * 2;
  z = t[(k + 2) & 7] ^ t[(k + 3) & 7];
  x = x ^ t[(k + 4) & 7] ^ t[(k + 5) & 7] ^ t[(k + 6) & 7] ^ t[(k + 7) & 7];
  x = x ^ t[(k + 1) & 7] ^ t[(k + 5) & 7] ^ t[(k + 6) & 7] ^ t[(k + 7) & 7];
  return [x, y, z].join();
}
// A typed array converts what is stored into it.
function viewStore(t: any, o: any, k: number): any {
  const out = new Int32Array(4);
  let x = 0, z = 0;
  x = t[k & 7] ^ t[(k + 1) & 7];
  out[1] = o;
  z = t[(k + 2) & 7] ^ t[(k + 3) & 7];
  x = x ^ t[(k + 4) & 7] ^ t[(k + 5) & 7] ^ t[(k + 6) & 7] ^ t[(k + 7) & 7];
  x = x ^ t[(k + 1) & 7] ^ t[(k + 5) & 7] ^ t[(k + 6) & 7] ^ t[(k + 7) & 7];
  return [out.join(), x, z].join();
}
for (let k = 0; k < 3; k++) {
  answer = k + 7;
  const o = new Num();
  table = [1, 2, 3, 4, 5, 6, 7, 8];
  console.log("straight", straight(table, [o, o, o, o], k), calls);
  table = [1, 2, 3, 4, 5, 6, 7, 8];
  console.log("view store", viewStore(table, o, k), calls);
}
// Two views of one buffer: a store through one is seen by the next read of the
// other, in the same iteration and in the next one.
function aliasLoop(t: any, v: Int32Array, n: number): string {
  let s = 0, seen = 0;
  for (let i = 0; i < n; i++) { s = s + t[i & 7]; v[(i & 7) * 2 + 1] = 1073741824 + i * 65536; seen = seen + t[i & 7] + t[(i + 7) & 7]; }
  return s + " " + seen;
}
function aliasRegion(t: any, k: number): string {
  const out = new Int32Array(8);
  const w: any = t === null ? new Int32Array(out.buffer) : t;
  return aliasRun(w, out, k) + " " + out.join();
}
function aliasRun(t: any, out: Int32Array, k: number): string {
  let x = 0, y = 0;
  x = t[k & 7] ^ t[(k + 1) & 7];
  out[1] = k + 5;
  y = t[k & 7] ^ t[(k + 1) & 7] ^ t[(k + 2) & 7];
  out[2] = y + 3;
  x = x ^ t[k & 7] ^ t[(k + 1) & 7] ^ t[(k + 2) & 7] ^ t[(k + 3) & 7];
  return x + " " + y;
}
// The view is the function's own, its storage proven; the reader comes from it.
function aliasOwn(pick: (a: Int32Array) => any, k: number): string {
  const out = new Int32Array(8);
  const t = pick(out);
  let x = 0, y = 0;
  x = t[k & 7] ^ t[(k + 1) & 7];
  out[1] = 5;
  y = t[k & 7] ^ t[(k + 1) & 7] ^ t[(k + 2) & 7];
  out[2] = 9;
  x = x ^ t[k & 7] ^ t[(k + 1) & 7] ^ t[(k + 2) & 7] ^ t[(k + 3) & 7];
  return x + " " + y + " " + out.join();
}
{
  const f = Float64Array.from([1, 2, 3, 4, 5, 6, 7, 8]);
  console.log("alias loop", aliasLoop(f, new Int32Array(f.buffer), 20), f.join());
  console.log("alias region", aliasRegion(null, 0), aliasRegion(null, 1));
  for (let k = 0; k < 2; k++) console.log("alias own", aliasOwn((a) => new Int32Array(a.buffer), k), aliasOwn((a) => a, k), aliasOwn((a) => a.subarray(0), k));
}
