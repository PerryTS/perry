// The parameter behind a leading guard when something else can write it: a
// mapped `arguments` object (this file is a sloppy script), a closure, the
// test, a declaration of the run, a statement after it. Every read sees the
// value the parameter holds then.
const tbl = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
function mapped(n: number, pos: number): string {
  const r = n - pos;
  if (r < 4) return "small" + pos;
  arguments[1] = 99;
  return pos + ":" + (pos | 0) + ":" + (pos <= 8) + ":" + tbl[pos] + ":" + arguments[1];
}
function mappedBefore(n: number, pos: number): string {
  arguments[1] = 50;
  const r = n - pos;
  if (r < 4) return "small" + pos;
  return pos + ":" + (pos | 0);
}
function mappedBetween(n: number, pos: number): string {
  const r = n - pos;
  const w = (arguments[1] = 70);
  if (r < 4) return "small" + pos;
  return pos + ":" + (pos | 0) + ":" + (pos <= 8) + ":" + w;
}
function poke(a: any): boolean {
  a[1] = 60;
  return false;
}
function mappedCall(n: number, pos: number): string {
  if (n - pos < 4 || poke(arguments)) return "small" + pos;
  return pos + ":" + (pos | 0) + ":" + (pos <= 8) + ":" + tbl[pos];
}
function mappedArrow(n: number, pos: number): string {
  if (n - pos < 4) return "small" + pos;
  const f = () => {
    arguments[1] = 80;
  };
  f();
  return pos + ":" + (pos | 0) + ":" + (pos <= 8) + ":" + tbl[pos];
}
function mappedLoop(n: number, pos: number): string {
  if (n - pos < 4) return "small" + pos;
  let o = "";
  for (let i = 0; i < 3; i++) {
    o += pos + ":" + (pos <= 8) + ";";
    arguments[1] += 20;
  }
  return o;
}
function strictArgs(n: number, pos: number): string {
  "use strict";
  if (n - pos < 4) return "small" + pos;
  arguments[1] = 90;
  return pos + ":" + (pos | 0) + ":" + arguments[1];
}
function writeAfter(n: number, pos: number): string {
  const r = n - pos;
  if (r < 4) return "small" + pos;
  pos = pos + 40;
  return pos + ":" + (pos | 0) + ":" + (pos <= 8) + ":" + tbl[pos];
}
function writeInLet(n: number, pos: number): string {
  const r = n - pos;
  const z = (pos = 30);
  if (r < 4) return "small" + pos;
  return pos + ":" + (pos | 0) + ":" + (pos <= 8) + ":" + z;
}
function writeInTest(n: number, pos: number): string {
  if (n - pos < 4 || (pos = 33) < 0) return "small" + pos;
  return pos + ":" + (pos | 0) + ":" + (pos <= 8);
}
function writeInLeave(n: number, pos: number): string {
  const r = n - pos;
  if (r < 4) {
    pos = 500;
    return "small" + pos;
  }
  return pos + ":" + (pos | 0) + ":" + (pos <= 8);
}
function writeInClosure(n: number, pos: number): string {
  const set = () => {
    pos = 44;
    return false;
  };
  if (n - pos < 4 || set()) return "small" + pos;
  return pos + ":" + (pos | 0) + ":" + (pos <= 8) + ":" + tbl[pos];
}
function writeNested(n: number, pos: number): string {
  if (n - pos < 4) return "small" + pos;
  const t = String(pos) + String((pos = 21));
  return t + ":" + pos + ":" + (pos | 0) + ":" + (pos <= 8);
}
function writeInFinally(n: number, pos: number): string {
  if (n - pos < 4) return "small" + pos;
  try {
    if (pos === 5) throw new Error("e");
  } catch {
    pos += 1;
  } finally {
    pos += 60;
  }
  return pos + ":" + (pos | 0) + ":" + (pos <= 8);
}
function readsOnly(n: number, pos: number): string {
  const r = n - pos;
  if (r < 4) return "small" + pos;
  let s = 0;
  for (let k = 0; k < 3; k++) s += tbl[pos + k] + pos;
  return s + ":" + pos + ":" + (pos | 0);
}
const vals: any[] = [0, 3, 5, 8, 9, 100];
for (let i = 0; i < vals.length; i++) {
  const v = vals[i];
  console.log(v, mapped(12, v), mappedBefore(12, v), mappedBetween(12, v), mappedCall(12, v), mappedArrow(12, v));
  console.log(v, mappedLoop(12, v), strictArgs(12, v), writeAfter(12, v), writeInLet(12, v), writeInTest(12, v));
  console.log(v, writeInLeave(12, v), writeInClosure(12, v), writeNested(12, v), writeInFinally(12, v), readsOnly(12, v));
}
