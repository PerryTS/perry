// the source escapes AFTER the call, then gains a key there, then is described again
class CC { cx = 3; }
class P { get a(): any { return new CC(); } }
class T { own = 1; }
function grab() { const ds: any = Object.getOwnPropertyDescriptors(P.prototype); for (const k in ds) { if (ds[k].get !== undefined) Object.defineProperty(T.prototype, k, ds[k]); } return ds; }
const d1 = grab();
const t: any = new T();
console.log(t.a.cx, t.late, "late" in d1);
const key = "k" + Math.floor(Math.random() * 10);
(globalThis as any)[key] = P.prototype;
const back: any = (globalThis as any)[key];
const nm = ["la", "te"].join("");
Object.defineProperty(back, nm, { get() { return new CC(); }, configurable: true });
const d2 = grab();
console.log(t.late.cx, typeof d2.late.get, "late" in d1, Object.keys(d2).sort().join());
