// Rule R-ACC-RECV: an accessor runs on the receiver of the access that reached it.
const out: string[] = [];
// (a) getter stores `this` elsewhere
const sink: any[] = [];
class A { v: any; constructor(v: any) { this.v = v; } get me(): any { sink.push(this); return this.v; } }
const a1 = new A(1), a2 = new A("two"), a3 = new A({ deep: true });
out.push(typeof a1.me, typeof a2.me, typeof a3.me);
out.push(sink.map((x) => typeof x.v).join(","));
// (b) Reflect.get with another receiver
class B { tag = "B"; get who(): any { return (this as any).tag; } }
const other = { tag: 42 };
out.push(String(Reflect.get(new B(), "who", other)), String(new B().who));
const o2: any = { tag: [1, 2] };
out.push(String((Reflect.get(B.prototype, "who", o2) as any).length));
// (c) one getter on a prototype shared by several classes
class Base {}
class C1 extends Base { f = 1; }
class C2 extends Base { f = "s"; }
class C3 extends Base { f = { n: 3 }; }
Object.defineProperty(Base.prototype, "ff", { get(this: any) { return this.f; }, configurable: true });
const c1: any = new C1(), c2: any = new C2(), c3: any = new C3();
out.push(typeof c1.ff, typeof c2.ff, typeof c3.ff, String(c1.ff + 1), c2.ff + "!", String(c3.ff.n));
// (d) setter
class D { _x: any; set x(v: any) { this._x = v; sink.push(this); } get x(): any { return this._x; } }
const d1 = new D(), d2 = new D();
d1.x = 5; d2.x = "str";
out.push(typeof d1.x, typeof d2.x, typeof d1._x, typeof d2._x, String(sink.length));
Reflect.set(D.prototype, "x", true, d1 as any);
out.push(typeof d1._x, typeof d2._x);
// (e) getter recursion
class L { next: L | null; constructor(n: L | null) { this.next = n; } get depth(): number { return this.next ? this.next.depth + 1 : 0; }
  get last(): L { return this.next ? this.next.last : this; } }
const l3 = new L(new L(new L(null)));
out.push(String(l3.depth), String(l3.last === l3.next!.next), String(l3.last.depth));
// (f) computed key reads, getter installed after the first read
const P: any = {};
const objs: any[] = [Object.create(P), Object.create(P)];
objs[0].val = 1; objs[1].val = "x";
const names = ["g1", "g2", "zz"];
for (let r = 0; r < 2; r++) {
  for (const k of names) for (const o of objs) out.push(typeof o[k]);
  for (const k of ["g1", "g2"]) Object.defineProperty(P, k, { get(this: any) { return k === "g1" ? this.val : this; }, configurable: true });
}
// (g) call through a getter: the result is called with the receiver as this
class G { n: any; constructor(n: any) { this.n = n; } get fn(): any { const self = this; return function (this: any) { return [typeof this.n, typeof self.n].join("/"); }; } }
out.push(new G(1).fn(), new G("s").fn());
// (h) primitive receivers and a getter returning this
Object.defineProperty(A.prototype, "selfie", { get(this: any) { "use strict"; return this; }, configurable: true });
out.push(typeof Reflect.get(A.prototype, "selfie", "abc"), typeof Reflect.get(A.prototype, "selfie", 7), String((a1 as any).selfie === a1), String((a2 as any).selfie === a1));
// (i) swizzle cache: per receiver cache object
const cache: any = {};
class S { _c: any; id: number; constructor(id: number) { this.id = id; } }
for (const p of ["x", "y"]) Object.defineProperty(S.prototype, p, { get(this: any) { this._c = this._c || {}; let s = this._c[p]; if (s === undefined) { s = { of: this, p }; this._c[p] = s; } return s; } });
const s1: any = new S(1), s2: any = new S(2);
out.push(String(s1.x.of === s1), String(s2.x.of === s2), String(s1.x === s1.x), String(s1.x === s2.x), String(s1._c === s2._c), String(s1.y.of.id + s2.y.of.id), Object.keys(s1._c).join(""));
// (j) getter replaced later, and getter inherited through two levels with super
class H1 { get k(): any { return "h1"; } }
class H2 extends H1 { get k(): any { return [super.k, (this as any).w]; } }
class H3 extends H2 { w = 9; }
out.push(JSON.stringify(new H3().k));
Object.defineProperty(H2.prototype, "k", { get(this: any) { return this.w * 2; } });
out.push(String(new H3().k));
// (k) a getter that births an object of its own class and reads the getter on it
let left = 5;
class R { p: any; constructor(p: any) { this.p = p; } get kid(): any { return left-- > 0 ? new R(this).kid : this; } }
let rk: any = new R(null).kid, rd = 0;
while (rk.p) { rk = rk.p; rd++; }
out.push(String(rd));
// (l) setter and getter pair through a computed key, receiver by receiver
class T { _m: any; }
for (const nm of ["u", "v"]) Object.defineProperty(T.prototype, nm, { get(this: any) { return this._m; }, set(this: any, x: any) { this._m = [nm, x]; } });
const t1: any = new T(), t2: any = new T();
for (const nm of ["u", "v"]) { t1[nm] = 1; t2[nm] = "s"; }
out.push(typeof t1.u[1], typeof t2.v[1], t1.v[0] + t2.u[0]);
console.log(out.join(" "));
