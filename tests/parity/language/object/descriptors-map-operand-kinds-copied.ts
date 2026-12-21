// operand kinds, with a class prototype, at ONE call; copies every accessor and value to a target
class CC { cx = 3; }
class P { get a(): any { return new CC(); } m() { return 1; } }
class K { static get sa(): any { return new CC(); } static sb = 2; }
function f1(a: any, b: any) { return a; }
function copy(o: any): any { const t: any = {}; const d: any = Object.getOwnPropertyDescriptors(o); for (const k in d) { if (k === "prototype" || k === "callee" || k === "constructor") continue; Object.defineProperty(t, k, d[k]); } return t; }
const list: any[] = [P.prototype, [10, 20], new Uint8Array([7, 8]), new String("ab"), f1, K, Object.freeze({ fz: 1, get fg() { return 2; } }), Object.assign(Object.create(null), { z: 1 })];
for (const o of list) { const t = copy(o); console.log(Object.getOwnPropertyNames(t).sort().join(), t[0], t[1], t.length, t.name, t.sb, t.fz, t.fg, t.z, t.a ? t.a.cx : "-", t.sa ? t.sa.cx : "-", t.m ? t.m() : "-"); }
