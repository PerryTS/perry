// late accessor name; every reader is monomorphic
class CC { cx = 3; }
class P { get a(): any { return 1; } }
class T { n = 1; constructor() { (this as any).c = 5; } get() { return (this as any).c; } }
class U extends T { u = 2; getU() { return (this as any).c; } }
const t0 = new T(); const u0 = new U();
console.log((t0 as any).c + 1, t0.get() + 1, u0.getU() + 1, (u0 as any).c + 1);
let log = "";
const box: any = { f: null };
function arm() { box.f = function () { Object.defineProperty(P.prototype, "c", { get() { log += "g"; return new CC(); }, set(v: any) { log += "s" + v; }, configurable: true }); }; }
arm(); box.f();
const ds: any = Object.getOwnPropertyDescriptors(P.prototype);
for (const k in ds) { const d = ds[k]; if (d.get) Object.defineProperty(T.prototype, k, d); }
const t1 = new T(); const u1 = new U();
const s = (x: any) => typeof x === "number" ? "n" + x : "CC" + x.cx;
console.log(s((t0 as any).c), s(t0.get()), s(u0.getU()));
console.log(s((t1 as any).c), s(t1.get()), s(u1.getU()), s((u1 as any).c), Object.keys(t1).join(), Object.keys(u1).join(), log);
