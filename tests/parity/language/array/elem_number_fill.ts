"use strict";
// A number stored into an array that may also hold objects: over a hole, at
// the length, past it, and over every kind of old element.
class Rec { v: number; constructor(v: number) { this.v = v; } }
type El = any;

function show(tag: string, a: El[]): void {
  const out: string[] = [];
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    if (!(i in a)) out.push("hole");
    else if (x instanceof Rec) out.push("R" + x.v);
    else if (typeof x === "number") out.push(Object.is(x, -0) ? "-0" : String(x));
    else out.push(typeof x + ":" + String(x));
  }
  console.log(tag, a.length, out.join(","));
}

// new Array(n): every slot a hole, then numbers, then objects, then numbers.
function fill(n: number, i: number): El[] {
  const arr: El[] = new Array(n);
  for (let j = 0; j < n; j++) arr[j] = i + j;
  return arr;
}
function fillHalf(n: number): El[] {
  const arr: El[] = new Array(n);
  for (let j = 0; j < n; j++) arr[j] = j * 0.5;
  for (let j = 0; j < n; j += 2) arr[j] = new Rec(j);
  for (let j = 0; j < n; j += 3) arr[j] = j * 0.25;
  return arr;
}
show("fill", fill(7, 10));
show("half", fillHalf(13));
show("zero", fill(0, 1));

// One site, every old word.
function put(a: El[], k: number, x: number): void { a[k] = x * 0.5; }
const olds: El[] = [1, 1.5, -0, NaN, true, null, undefined, "s", "a longer string", 10n, new Rec(3), [1], () => 1];
for (let k = 0; k < olds.length; k++) put(olds, k, k);
show("olds", olds);
olds[2] = new Rec(9);
show("olds2", olds);

// Sparse fill, append at the length, store past the length.
const sp: El[] = new Array(6);
put(sp, 4, 8); put(sp, 1, 2);
show("sparse", sp);
put(sp, 6, 20); put(sp, 9, 30);
show("grown", sp);
sp[0] = new Rec(1);
put(sp, 0, -0); put(sp, 2, NaN); put(sp, 3, -NaN); put(sp, 5, 1 / 0);
show("special", sp);
console.log(sp.includes(NaN), sp.indexOf(NaN as any), Object.is(sp[2], NaN), Object.is(sp[3], NaN));

// Keys that name no element.
put(sp, -1, 4); put(sp, 1.5, 6); put(sp, -0, 12);
show("keys", sp);
console.log(Object.keys(sp).join(","), (sp as any)[-1], (sp as any)["1.5"]);

// Records proven by a read loop, then a number over a record, at a shrunk
// tail and at the length.
function total(a: El[]): number { let s = 0; for (let i = 0; i < a.length; i++) s += a[i].v; return s; }
function records(n: number): El[] { const a: El[] = []; for (let i = 0; i < n; i++) a.push(new Rec(i)); return a; }
let r = records(8);
console.log(total(r)); put(r, 3, 1); console.log(total(r));
r = records(8);
console.log(total(r)); r.pop(); put(r, 7, 1); console.log(total(r)); show("tail", r);
r = records(8);
console.log(total(r)); r.length = 5; put(r, 5, 1); put(r, 6, 1); put(r, 7, 1); console.log(total(r));
r = records(8);
console.log(total(r)); r.push(new Rec(1)); put(r, 9, 1); console.log(total(r));

// Numbers first, then pointers: the pointers must survive collections.
const keep: El[] = fill(2000, 0);
for (let j = 0; j < 2000; j += 5) keep[j] = new Rec(j);
let junk: any = null;
for (let i = 0; i < 300000; i++) junk = { i, prev: i % 100 ? junk : null };
for (let j = 1; j < 2000; j += 5) put(keep, j, j);
for (let i = 0; i < 300000; i++) junk = { i, prev: i % 100 ? junk : null };
let sum = 0;
for (let j = 0; j < 2000; j++) sum += keep[j] instanceof Rec ? keep[j].v * 1000 : keep[j];
console.log(sum, junk.i);

// The same store in a loop twice, and the window above a shorter proven part.
function twice(n: number): number {
  const arr: El[] = new Array(n);
  for (let j = 0; j < n; j++) arr[j] = j + 1;
  for (let j = 0; j < n; j++) arr[j] = arr[j] + 0.5;
  arr[n - 1] = new Rec(5);
  let s = 0;
  for (let j = 0; j < n - 1; j++) s += arr[j];
  return s + arr[n - 1].v;
}
console.log(twice(100), twice(5));

// Values that are not numbers in a counted fill.
function fillWith(n: number, v: El): El[] { const a: El[] = new Array(n); for (let j = 0; j < n; j++) a[j] = v; return a; }
for (const v of [1, true, null, undefined, "str", new Rec(2)]) show("with", fillWith(3, v));

// Frozen, sealed and non-extensible arrays.
for (const lock of [Object.freeze, Object.seal, Object.preventExtensions] as any[]) {
  const a: El[] = [new Rec(1), 2, , 4]; lock(a);
  for (const k of [1, 2, 4]) { try { put(a, k, 50); console.log("ok", k); } catch (e) { console.log((e as Error).name, k); } }
  show("locked", a);
}
