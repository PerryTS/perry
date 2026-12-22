// the prototype of the map itself is changed
class CC { cx = 3; }
class DD { dx = 4; }
class P { get a(): any { return new CC(); } }
class T { own = 1; }
const ds: any = Object.getOwnPropertyDescriptors(P.prototype);
class Base { }
(Base.prototype as any).more = { get() { return new DD(); }, configurable: true };
Object.setPrototypeOf(ds, Base.prototype);
const seen: string[] = [];
for (const k in ds) { seen.push(k); if (ds[k].get !== undefined) Object.defineProperty(T.prototype, k, ds[k]); }
const t: any = new T();
console.log(seen.join(), t.a.cx, t.more.dx, ds.more === (Base.prototype as any).more, Object.keys(ds).join());
const d2: any = Object.getOwnPropertyDescriptors(P.prototype);
d2.__proto__ = { third: { value: new DD(), configurable: true } };
class U { own = 2; }
for (const k in d2) { if (k !== "constructor") Object.defineProperty(U.prototype, k, d2[k]); }
const u: any = new U(); console.log(u.a.cx, u.third.dx);
const d3: any = Object.getOwnPropertyDescriptors(P.prototype); Object.setPrototypeOf(d3, null);
let n = 0; for (const k in d3) n++; console.log(n, d3.toString, typeof d3.a.get);
