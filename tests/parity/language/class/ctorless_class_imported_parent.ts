// A class without a constructor over a class of another module, made in one of
// its own methods: the parent gets its arguments and every field is installed.
import { Rest, Fields, Args, Mixed, Both, Plain, Private, Target, Failure, Returns, Empty } from "./fixtures/ctorless_parents.ts";
import { RestField, RestField2, RestEmpty, FieldsField, FieldsEmpty, ArgsEmpty } from "./fixtures/ctorless_middle.ts";
import * as All from "./fixtures/ctorless_parents.ts";
const log = (name: string, value: any) => console.log(name, JSON.stringify(value));
const order: string[] = [];
const mark = (s: string) => { order.push(s); return s; };

class A1 extends Rest { o = mark("o"); #p = 5; get p() { return this.#p + this.n; } two() { return new A1(3, "x"); } none() { return new A1(); } all(...x: any[]) { return new A1(...x); } }
class A2 extends A1 { q = this.n * 10; make() { return new A2(1, 2, 3); } }
class A3 extends A2 { make3() { return [new A3(7), new A3(), new A3(1, 2)]; } }
log("rest", [new A1(1).two(), new A1(1).none(), new A1(1).all(1, 2, 3), new A1(1).two().p]);
log("rest, two levels", [new A2(1).make(), new A2(1).two(), new A2(0).make().make()]);
log("rest, three levels", new A3(1).make3());
class S1 extends A1 { constructor(...r: any[]) { super(5, ...r); } }
class S2 extends A3 { z = 1; constructor(...r: any[]) { super(...r, 6); } }
class S3 extends A2 { constructor() { super(8, 9); } }
class S4 extends Rest {}
class S5 extends S4 { constructor(...z: any[]) { super(...z); } }
class S6 extends Both {}
class S7 extends S6 { constructor(...z: [any, ...any[]]) { super(...z); } }
log("super", [new S1(1, 2), new S2(1), new S3(), new S5(1, "b", 3), new S5(), new S7(1, 2, 3)]);

class B1 extends Fields { o = 1; }
class B2 extends B1 { p = 1; make() { return new B2(); } }
class B3 extends B2 { r = this.p + this.o; make3() { return new B3(); } }
log("fields", [new B2().make(), new B3().make3(), new B3().make()]);
class C1 extends Args { o = 1; make() { return new (C1 as any)(2, 3); } one() { return new C1(1); } }
class C2 extends C1 { make2() { return new (C2 as any)(2, 3, 4); } }
log("arguments", [new C1().make(), new C1().one(), new C2().make2()]);
class D1 extends Mixed { x = 1; make() { return [new D1(1), new D1(1, 2), new D1(1, undefined, 3, 4)]; } }
class D2 extends Both { x = 1; make() { return [new D2(1), new D2(1, 2, 3)]; } }
class D3 extends D2 { constructor(...a: [any, ...any[]]) { super(...a); } }
class D4 extends Plain { x = this.v[1]; make() { return [new D4(1), new D4([1, 2], 3)]; } }
log("mixed", [new D1(0).make(), new D2(0).make(), new D3(0, 1, 2), new D4(0).make()]);
class E1 extends Private { make() { return new E1(1, 2); } }
class E2 extends E1 { w = 1; make() { return new E2(1, 2, 3); } }
const e = new E2().make(); e.y += 5;
log("private", [new E1().make().y, e.y, e.w]);

class F1 extends RestField { h = this.f + this.n; make() { return new F1(1, 2); } }
class F2 extends RestField2 { h = this.g; make() { return new F2(1, 2); } }
class F3 extends F2 { i = 1; make() { return new F3(4); } }
class F4 extends RestEmpty { make() { return new F4(1, 2); } }
class F5 extends F4 { i = this.n; make() { return new F5(1, 2, 3); } }
log("middle, rest", [new F1(1).make(), new F2(1).make(), new F3(1).make(), new F4().make(), new F5().make()]);
class G1 extends FieldsField { g = 1; make() { return new G1(); } }
class G2 extends G1 { h = 1; make() { return new G2(); } }
class G3 extends FieldsEmpty { x = 1; }
class G4 extends G3 { y = this.x + 1; make() { return new G4(); } }
class G5 extends ArgsEmpty { make() { return new (G5 as any)(1, 2, 3); } }
log("middle, fields", [new G1().make(), new G2().make(), new G4().make(), new G5().make()]);

class H1 extends Target { make() { return new H1(1, 2); } }
class H2 extends H1 { make() { return new H2(1); } }
class H3 extends Failure { c = 1; make() { return new H3("m", 1, 2); } }
class H4 extends Returns { w = 2; make(a?: any) { return new H4(a); } }
const h = new H3("a").make();
log("construct", [new H1().make().t, new H2().make().t, h.message, h.extra, h.c, new H4().make(), (new H4() as any).make(1).tag]);
class I1 extends All.Rest { i = 1; make() { return new I1(1, 2); } }
class I2 extends Rest { f = () => new I2(1, 2); static make() { return new I2(1, 2); } }
log("namespace, closure, static", [new I1().make(), new I2().f(), I2.make()]);
function scope(k: number) { class Q extends Rest { k = k; make() { return new Q(k, k); } } class R extends Q { s = k + 1; make() { return new R(k); } } return [new Q().make(), new R().make()]; }
log("nested", [scope(1), scope(2)]);

class J1 extends Empty { e = 1; } class J2 extends J1 { f = 1; make() { return new J2(); } }
class K1 { a = 1; } class K2 extends K1 { b = 2; } class K3 extends K2 { c = 3; make() { return new K3(); } }
log("no constructor at all", [new J2().make(), new K3().make()]);
log("by value", ([A1, C1, D2, F1, B3] as any[]).map((k) => [new k(1, 2), Reflect.construct(k, [4, 5, 6])]));
log("order", order.length);
const kept: any[] = []; const seed = new A2(0);
for (let i = 0; i < 20000; i++) { const o = seed.make(); if (i % 2000 === 0) kept.push(o); }
log("collected", kept.map((o) => o.a.length + o.q));
