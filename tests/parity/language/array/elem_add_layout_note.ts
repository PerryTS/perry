// An element ADD through the rep-keyed store (a hole fill or an append at the
// length) must leave the array's layout claims right: the all-pointer claim
// (0x2000) and the element-shape proof (0x0800) are cleared when a scalar or
// a non-object lands. A pop, shift or length shrink leaves them set, so the
// add that brings the length back is the case that needs the note.
class C {
  v: number;
  constructor(v: number) {
    this.v = v;
  }
}
function read(a: any[]): string {
  let s = "";
  for (let j = 0; j < a.length; j++) {
    s += String(a[j].v) + ",";
  }
  return s;
}
function sum(a: any[]): number {
  let s = 0;
  for (let j = 0; j < a.length; j++) {
    s += a[j].v;
  }
  return s;
}
function putAny(a: any[], i: number, v: any): void {
  a[i] = v;
}
function putBool(a: any[], i: number, b: boolean): void {
  a[i] = b;
}
function putNum(a: any[], i: number, n: number): void {
  a[i] = n;
}
function mk(n: number): any[] {
  const a: any[] = [];
  for (let i = 0; i < n; i++) a.push(new C(i + 1));
  return a;
}
function churn(): number {
  // Allocate and drop objects so collections run between the stores and the reads.
  let keep: any[] = [];
  let t = 0;
  for (let i = 0; i < 20000; i++) {
    const o = { i, s: "x" + i };
    t += o.s.length;
    if (i % 997 === 0) keep.push(o);
  }
  return t + keep.length;
}

// 1 pop, then append a boolean: the proof from the first read is stale.
function t1(): string {
  const a = mk(2);
  const r = read(a);
  a.pop();
  putBool(a, 1, true);
  return r + "|" + read(a);
}
// 2 the same through a loop, repeated, with allocation pressure
function t2(): string {
  let o = "";
  for (let k = 0; k < 40; k++) {
    const a = mk(4);
    o = read(a);
    a.pop();
    putBool(a, 3, true);
    churn();
    o += "|" + read(a);
  }
  return o;
}
// 3 delete + hole fill
function t3(): string {
  const a = mk(2);
  const r = read(a);
  delete a[1];
  putBool(a, 1, false);
  return r + "|" + read(a);
}
// 4 length shrink, then booleans
function t4(): string {
  const a = mk(6);
  const r = read(a);
  a.length = 3;
  for (let i = 3; i < 6; i++) putBool(a, i, i > 4);
  return r + "|" + read(a);
}
// 5 length shrink, then doubles
function t5(): string {
  const a = mk(6);
  const r = read(a);
  a.length = 3;
  for (let i = 3; i < 6; i++) putNum(a, i, i + 0.5);
  return r + "|" + read(a);
}
// 6 shift, then append a number
function t6(): string {
  const a = mk(3);
  const r = sum(a);
  a.shift();
  putNum(a, 2, 7.25);
  return r + "|" + read(a);
}
// 7 an empty array (declared all-pointer at birth) takes scalars through the add
function t7(): string {
  const a: any[] = [];
  for (let i = 0; i < 8; i++) putAny(a, i, i % 2 === 0 ? i + 0.5 : i % 3 === 0);
  churn();
  return a.join(",");
}
// 8 an empty array takes a boolean first, then objects, then reads
function t8(): string {
  const a: any[] = [];
  putBool(a, 0, true);
  putAny(a, 1, new C(5));
  putAny(a, 2, new C(6));
  churn();
  return String(a[0]) + "," + String(a[1].v) + "," + String(a[2].v);
}
// 9 objects after a pop, with a different object (the twin: no failure expected)
function t9(): string {
  const a = mk(3);
  const r = read(a);
  a.pop();
  putAny(a, 2, new C(9));
  return r + "|" + read(a);
}
// 10 a typed numbers array: shrink, append, read
function t10(): string {
  const a: number[] = [];
  for (let i = 0; i < 5; i++) a.push(i * 1.5);
  a.length = 2;
  for (let i = 2; i < 5; i++) a[i] = i + 0.25;
  return a.join(",");
}
// 11 CWN sketch: local array, a read loop proves the shape, pop truncates, the
// next store (a Number, then a boolean) brings the length back to the proof's
function t11(): string {
  const a: any[] = [];
  for (let i = 0; i < 8; i++) a.push(new C(i));
  let s = 0;
  for (const o of a) s += o.v;
  a.pop();
  const k = a.length;
  a[k] = 1;
  for (const o of a) s += o.v;
  const b: any[] = [];
  for (let i = 0; i < 8; i++) b.push(new C(i));
  let u = 0;
  for (const o of b) u += o.v;
  b.pop();
  const m = b.length;
  b[m] = true;
  for (const o of b) u += o.v;
  return s + "|" + u;
}
console.log(t1());
console.log(t2());
console.log(t3());
console.log(t4());
console.log(t5());
console.log(t6());
console.log(t7());
console.log(t8());
console.log(t9());
console.log(t10());
console.log(t11());
