// A homogeneous record array gets an element-shape proof from a read loop. A
// pop / splice / shift / `length = n` leaves it set; the store that brings the
// length back must not leave a non-record in a proven slot.
type R = { v: number };
function rd(a: R[]): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) {
    s += a[i].v;
  }
  return s;
}
function mk(n: number): R[] {
  const a: R[] = [];
  for (let i = 0; i < n; i++) a.push({ v: i + 1 });
  return a;
}
function out(f: () => number): string {
  try {
    return String(f());
  } catch (e) {
    return "throw " + (e as Error).constructor.name;
  }
}
function pickValue(kind: number): any {
  switch (kind) {
    case 0: return 1;
    case 1: return true;
    case 2: return "s";
    case 3: return null;
    case 4: return undefined;
    case 5: return { w: 9 };
    case 6: return { v: 7 };
    default: return 2.5;
  }
}
// pop, then the next index store
function viaPop(kind: number): number {
  const a = mk(8);
  let s = rd(a);
  a.pop();
  const k = a.length;
  (a as any)[k] = pickValue(kind);
  return s + rd(a);
}
// shrink with `length = n`, then refill the vacated slots
function viaLength(kind: number): number {
  const a = mk(8);
  let s = rd(a);
  a.length = 5;
  for (let k = 5; k < 8; k++) (a as any)[k] = pickValue(kind);
  return s + rd(a);
}
// splice off the tail, then index stores
function viaSplice(kind: number): number {
  const a = mk(8);
  let s = rd(a);
  a.splice(6, 2);
  (a as any)[a.length] = pickValue(kind);
  (a as any)[a.length] = pickValue(kind);
  return s + rd(a);
}
// shift, then an index store at the new length
function viaShift(kind: number): number {
  const a = mk(8);
  let s = rd(a);
  a.shift();
  (a as any)[a.length] = pickValue(kind);
  return s + rd(a);
}
// push instead of an index store
function viaPush(kind: number): number {
  const a = mk(8);
  let s = rd(a);
  a.pop();
  (a as any).push(pickValue(kind));
  return s + rd(a);
}
// the proof made twice: read, pop, read (re-proves over 7), append, read
function twice(kind: number): number {
  const a = mk(8);
  let s = rd(a);
  a.pop();
  s += rd(a);
  (a as any)[a.length] = pickValue(kind);
  return s + rd(a);
}
// a hole fill below the length
function viaDelete(kind: number): number {
  const a = mk(8);
  let s = rd(a);
  delete (a as any)[7];
  (a as any)[7] = pickValue(kind);
  return s + rd(a);
}
// A MATCHING record: pop, pop, then a store past the new length leaves a hole
function matchPopPop(_k: number): number {
  const a = mk(8);
  let s = rd(a);
  a.pop();
  a.pop();
  (a as any)[7] = { v: 1 };
  return s + rd(a);
}
function matchLength(_k: number): number {
  const a = mk(8);
  let s = rd(a);
  a.length = 5;
  (a as any)[7] = { v: 1 };
  return s + rd(a);
}
const fns: [string, (k: number) => number][] = [
  ["pop", viaPop],
  ["length", viaLength],
  ["splice", viaSplice],
  ["shift", viaShift],
  ["push", viaPush],
  ["twice", twice],
  ["delete", viaDelete],
  ["matchPopPop", matchPopPop],
  ["matchLength", matchLength],
];
for (const [name, f] of fns) {
  let line = name + ":";
  for (let kind = 0; kind < 8; kind++) line += " " + out(() => f(kind));
  console.log(line);
}
