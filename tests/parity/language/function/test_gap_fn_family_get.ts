// Named reads of a bagless function object's own keys and its chain
// (FLOOR5B arm (c)).
function a() {}
const arrow = () => 1;
const m = { method() {} }.method;
async function af() {}
function* g() {}
const bound = a.bind(null);
const fns: any[] = [a, arrow, m, af, g, bound, Math.max];
function rd(f: any): string {
  const p = f.prototype;
  return [typeof f.length, f.length, f.name, typeof p, p === undefined ? "u" : typeof p.constructor, typeof f.call, typeof f.zz, typeof f.constructor].join(",");
}
for (let r = 0; r < 3; r++) for (let i = 0; i < fns.length; i++) console.log(i, rd(fns[i]));
const p = a.prototype;
console.log(a.prototype === p, p.constructor === a);
Object.defineProperty(a, "prototype", { writable: false, value: { y: 1 } });
console.log((a.prototype as any).y === 1, a.prototype === p, rd(a));
function b() {}
const pb = b.prototype;
(b as any).prototype = { z: 2 };
console.log((b.prototype as any).z, b.prototype === pb, rd(b));
function c() {}
(c as any).extra = 7;
console.log(rd(c), (c as any).extra);
function e() {}
delete (e as any).name;
console.log(rd(e), JSON.stringify(e.name));
const mixed: any[] = [a, b, c, e, arrow, g, bound];
for (let r = 0; r < 2; r++) {
  let s = "";
  for (let i = 0; i < mixed.length; i++) s += rd(mixed[i]) + "|";
  console.log("mixed", s);
}
// A bagless function off its family word: its prototype was replaced.
function sp(a: number, b: number) { return a + b; }
Object.setPrototypeOf(sp, { z: 9 });
console.log((sp as any).z, typeof (sp as any).call, sp.length, sp.name, "call" in sp);
