// Compiled classes that extend run-time ones, and the reverse.
const w = "//" + process.argv.length;
const A: any = new Function("return class A { f = 1; #p = 5; constructor(x) { this.x = x; this.t = new.target.name } p() { return this.#p } }\n" + w)();
const B: any = new Function("A", "return class B extends A { g = 2; constructor(x) { super(x + 1) } p() { return super.p() + 1 } }\n" + w)(A);
class C extends A { h = 3; constructor() { super(1) } p() { return super.p() + 10 } }
class D extends B { h = 3; constructor() { super(1) } p() { return super.p() + 10 } }
class E extends B { k = 4 }
for (const K of [A, B, C, D, E]) { try { const o = new (K as any)(1); console.log(JSON.stringify(o), o.p(), o instanceof A, o.constructor.name); } catch (e: any) { console.log(K.name, e.name, e.message); } }
class Base { b = 1; #q = 2; z: any; constructor(z: any) { this.z = z } q() { return this.#q } }
const F: any = new Function("Base", "return class F extends Base { y = this.b + 1; constructor() { super(8); } q() { return super.q() + 1 } }\n" + w)(Base);
const f = new F(); console.log(JSON.stringify(f), f.q(), f instanceof F, f instanceof Base);
console.log(Reflect.construct(A, [1], F) instanceof F, typeof A, A.name, B.length, String(B).slice(0, 20));
const BA = A.bind(null, 3); console.log(JSON.stringify(new BA()));
try { A(); } catch (e: any) { console.log(e.name, e.message); } try { A.call({}); } catch (e: any) { console.log(e.name, e.message); }
