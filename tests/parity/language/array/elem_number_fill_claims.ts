"use strict";
// Numeric loops over arrays whose header says something about the elements:
// a proven record array, arrays born from pointers, and numeric arrays that
// receive objects later, with collections in between.
class Rec { v: number; constructor(v: number) { this.v = v; } }
function total(a: any[]): number { let s = 0; for (let i = 0; i < a.length; i++) s += a[i].v; return s; }
function records(n: number): any[] { const a: any[] = []; for (let i = 0; i < n; i++) a.push(new Rec(i)); return a; }
function kinds(a: any[]): string {
  let s = a.length + ":";
  for (let i = 0; i < a.length; i++) s += !(i in a) ? " hole" : a[i] instanceof Rec ? " R" + a[i].v : " " + String(a[i]);
  return s;
}
let junk: any = null;
function churn(n: number): void { for (let i = 0; i < n; i++) junk = { i, p: i % 50 ? junk : null, t: [i, i + 1] }; }

// Cut a proven record array, then fill the tail from a numeric loop.
function cutThenAppend(): any[] {
  const a = records(8); let t = total(a);
  a.length = 4;
  for (let j = 4; j < 8; j++) a[j] = j * 0.5;
  console.log("append", t, total(a)); return a;
}
function cutThenFill(): any[] {
  const a = records(8); let t = total(a);
  a.length = 4; a.length = 8;
  for (let j = 4; j < 8; j++) a[j] = j * 0.5;
  console.log("fill", t, total(a)); return a;
}
function cutFillProve(): any[] {
  const a = records(8); let t = total(a);
  a.length = 4; a.length = 8;
  a[4] = new Rec(40); a[5] = new Rec(50);
  for (let j = 6; j < 8; j++) a[j] = j * 0.5;
  console.log("part", t, total(a));
  for (let j = 4; j < 8; j++) a[j] = new Rec(j);
  console.log("again", total(a));
  for (let j = 4; j < 8; j++) a[j] = j + 1;
  console.log("over", total(a)); return a;
}
function cutThenPushes(): any[] {
  const a = records(8); let t = total(a);
  a.length = 4; a.push(1); a.push(2); a.push(3); a.push(4);
  for (let j = 4; j < 8; j++) a[j] = a[j] + 0.5;
  console.log("push", t, total(a)); return a;
}
for (const f of [cutThenAppend, cutThenFill, cutFillProve, cutThenPushes]) console.log(kinds(f()));

// Arrays born from pointers, overwritten with numbers in a loop.
function over(tag: string, a: any[]): void {
  const n = a.length; const t = total(a);
  for (let j = 0; j < n; j++) a[j] = j * 0.25;
  console.log(tag, t, total(a), kinds(a));
  for (let j = 0; j < n; j += 2) a[j] = new Rec(j);
  churn(20000);
  console.log(tag, total(a), kinds(a));
}
const src = records(6);
over("literal", [new Rec(1), new Rec(2), new Rec(3), new Rec(4)]);
over("slice", src.slice(1, 5));
over("map", src.map((r) => new Rec(r.v * 2)));
over("spread", [...src, new Rec(9)]);
over("concat", src.concat(records(3)));
over("from", Array.from(src));
over("filter", src.filter((r) => r.v % 2 === 0));
over("fill", new Array(5).fill(src[3]));
over("splice", records(9).splice(2, 5));
function tails(): void {
  const a = [...src]; const t = total(a); const n = a.length;
  for (let j = 1; j < n; j++) a[j] = j + 0.5;
  console.log("tail", t, total(a), kinds(a));
}
tails();

// Numbers first, objects later, collections in between.
function mixed(n: number, round: number): number {
  const a = new Array(n);
  for (let j = 0; j < n; j++) a[j] = round + j;
  churn(3000);
  for (let j = 0; j < n; j += 3) a[j] = new Rec(round * j);
  churn(3000);
  for (let j = 1; j < n; j += 3) a[j] = j * 0.5;
  churn(3000);
  let s = 0;
  for (let j = 0; j < n; j++) s += a[j] instanceof Rec ? a[j].v : a[j];
  for (let j = 0; j < n; j++) a[j] = j;
  for (let j = 0; j < n; j++) a[j] = { v: a[j] + round };
  churn(3000);
  for (let j = 0; j < n; j++) s += a[j].v;
  return s;
}
const held: any[] = [];
for (let r = 0; r < 60; r++) {
  const a = new Array(64);
  for (let j = 0; j < 64; j++) a[j] = r + j;
  for (let j = r % 5; j < 64; j += 5) a[j] = r % 2 ? new Rec(j) : "s" + j + r;
  held.push(a); console.log(r, mixed(200 + r, r));
}
let h = 0;
for (const a of held) for (let j = 0; j < 64; j++) h += a[j] instanceof Rec ? a[j].v : typeof a[j] === "string" ? a[j].length : a[j];
console.log(h);
