// A function that names a class declared later in the same function, called for several evaluations.
const run = (name: string, f: (n: number) => any) => { const r: string[] = []; for (let n = 1; n <= 3; n++) { try { r.push(JSON.stringify(f(n)) ?? "undefined"); } catch (e) { r.push(String(e)); } } console.log(name, "|", r.join(" / ")); };
run("hoisted function", (n) => { function g() { return new D().v; } class D { v = n; } return g(); });
run("hoisted function, identity", (n) => { function g() { return D; } class D { } const E = D; return [g() === E, new (g())() instanceof E]; });
run("arrow", (n) => { const g = () => new D().v; class D { v = n; } return g(); });
run("member, identity", (n) => { class A { m() { return D; } } class D { } return [new A().m() === D, new (new A().m())() instanceof D]; });
run("static member", (n) => { class A { static m() { return new D(); } } class D { v = n; } return [A.m().v, A.m() instanceof D]; });
run("both directions", (n) => { class A { make() { return new B(); } n = n; } class B { make() { return new A(); } n = n * 10; } return [new A().make().n, new B().make().n, new A().make().make() instanceof A, new B().make().make() instanceof B]; });
run("three in a ring", (n) => { class A { next() { return B; } } class B { next() { return C; } } class C { next() { return A; } v = n; } return [new A().next() === B, new B().next() === C, new C().next() === A, new (new B().next())().v]; });
run("instanceof", (n) => { class A { is(x: any) { return x instanceof B; } } class B { } return [new A().is(new B()), new A().is(new A())]; });
run("static field", (n) => { class A { get() { return B.v; } set(x: number) { B.v = x; return B.v; } } class B { static v = n; } const a = new A(); return [a.get(), a.set(n + 5), B.v]; });
run("extends later member", (n) => { class A { make() { return new B(); } } class B extends A { v = n; } const b = new A().make(); return [b.v, b instanceof A, b instanceof B, b.make().v]; });
run("in a block", (n) => { const r: any[] = []; for (let i = 0; i < 2; i++) { class A { make() { return new B(); } } class B { v = [n, i]; } r.push(new A()); } return r.map((a) => a.make().v); });
run("in a constructor", (n) => { class A { b: any; constructor() { this.b = new B(this); } } class B { a: any; constructor(a: any) { this.a = a; } v = n; } const a = new A(); return [a.b.v, a.b.a === a, a.b instanceof B]; });
run("field initializer", (n) => { class A { b = new B(); } class B { v = n; } return [new A().b.v, new A().b instanceof B]; });
run("private", (n) => { class A { make() { return new B(); } } class B { #p = n; read() { return this.#p; } static has(x: any) { return #p in x; } } const b = new A().make(); return [b.read(), B.has(b)]; });
run("shadowed", (n) => { class A { m(B: any) { return B; } o() { class B { v = -n; } return new B().v; } } class B { v = n; } return [new A().m(3), new A().o(), new B().v]; });
run("written class", (n) => { class A { make() { return new B().v; } } class B { v = n; } const a = new A(); const r = a.make(); (B as any) = class { v = n * 100; }; return [r, a.make()]; });
run("early", (n) => { class A { make() { return new B(); } } const a = new A(); let r; try { a.make(); } catch (e) { r = (e as Error).message; } class B { v = n; } return [r, a.make().v]; });
run("switch", (n) => { switch (n % 2) { case 0: class A { make() { return new B().v; } } case 1: class B { v = n; } return n % 2 ? new B().v : new A().make(); } });
run("nested function", (n) => { class A { m() { return () => () => new B().v; } } class B { v = n; } return new A().m()()(); });
async function later(n: number) { class A { async m() { await null; return new B(); } } await null; class B { v = n; } const b = await new A().m(); return [b.v, b instanceof B]; }
function* gen(n: number): any { class A { m() { return new B(); } } yield 1; class B { v = n; } yield [new A().m().v, new A().m() instanceof B]; }
(async () => { for (let n = 1; n <= 3; n++) console.log("async", JSON.stringify(await later(n)), JSON.stringify([...gen(n)])); })();
export {};
