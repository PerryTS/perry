// The constructor of a base class stores into instances of subclasses that
// other modules declare. The prototypes above such an instance change while the
// program runs: a setter, a read-only property and another parent must be seen.
import { Base, Bare } from "./fixtures/subclass_run_check/base.ts";
import { S1, S2, S3, Setter, wide, B1, B2, O1 } from "./fixtures/subclass_run_check/below.ts";
const p = (l: string, o: any) => console.log(l, o.constructor?.name, JSON.stringify(o), Object.keys(o).join());
class Here extends S1 { h: any; constructor(x: any) { super(x); this.h = x; } }
for (let i = 0; i < 3; i++) { p("s1", new S1(i)); p("s2", new S2(i)); console.log(new S2(i).sum); p("s3", new S3(i)); p("setter", new Setter(i)); p("here", new Here(i)); }
for (const K of wide) p("wide", new K(1));
p("reflect", Reflect.construct(S1, [1], S3));
class Frozen extends Base { constructor(x: any) { super(x); Object.freeze(this); } }
const f: any = new Frozen(1); try { f.a = 2; } catch (e: any) { console.log(e.name); } p("frozen", f);
Object.defineProperty(S1.prototype, "b", { set(v) { (this as any)._b = v * 2; }, get() { return (this as any)._b; }, configurable: true });
p("setter on S1", new S1(5)); p("setter above S3", new S3(5)); p("s2 as before", new S2(5)); console.log(new S1(6).b);
delete (S1.prototype as any).b; p("setter gone", new S1(5));
Object.defineProperty(Base.prototype, "a", { value: 1, writable: false, configurable: true });
for (const K of [Base, S1, S2, S3]) try { p("ro", new (K as any)(8)); } catch (e: any) { console.log(K.name, e.name, e.message); }
try { new S1(1); } catch (e: any) { console.log(e.name); } delete (Base.prototype as any).a; p("ro gone", new S1(1));
const old = Object.getPrototypeOf(S2.prototype); Object.setPrototypeOf(S2.prototype, { set b(v: any) { (this as any).got = v; } }); p("proto swapped", new S2(3)); Object.setPrototypeOf(S2.prototype, old); p("proto back", new S2(3));
let n = 0; for (let i = 0; i < 200000; i++) { const s: any = i % 3 ? new S1(i) : new S3(i); n += s.a + s.b + s.c; if (i % 50000 === 0) p("loop", s); } console.log(n);
// the same with plain stores
const bare = (l: string) => { for (const K of [Bare, B1, B2, O1] as any[]) for (let i = 0; i < 2; i++) try { p(l, new K(i)); } catch (e: any) { console.log(l, K.name, e.name); } };
bare("plain");
Object.defineProperty(B1.prototype, "b", { set(v) { this._b = v * 2; }, get() { return this._b; }, configurable: true }); bare("setter on B1"); console.log((new B2(4) as any).b);
delete (B1.prototype as any).b; bare("setter gone");
Object.defineProperty(Bare.prototype, "a", { value: 1, writable: false, configurable: true }); bare("read-only on Bare");
delete (Bare.prototype as any).a; bare("writable again");
Object.setPrototypeOf(B2.prototype, { set a(v: any) { (this as any).got = v; } }); bare("other parent"); Object.setPrototypeOf(B2.prototype, B1.prototype); bare("parent back");
(B2.prototype as any).b = 7; bare("data on B2"); delete (B2.prototype as any).b;
let m = 0; for (let i = 0; i < 20000; i++) { const s: any = i % 3 ? new B1(i) : new B2(i); m += s.a + s.b + s.c; if (i === 10000) Object.defineProperty(B1.prototype, "a", { set(v) { m += 1; }, get() { return 0; }, configurable: true }); } console.log(m);
