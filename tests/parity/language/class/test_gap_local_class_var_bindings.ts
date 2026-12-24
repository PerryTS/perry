// Bindings with several declarations, and the class's own name.
const run = (name: string, f: (n: number) => any) => { const r: string[] = []; for (let n = 1; n <= 3; n++) { try { r.push(JSON.stringify(f(n)) ?? "undefined"); } catch (e) { r.push(String(e)); } } console.log(name, "|", r.join(" / ")); };
run("var in both branches", (n) => { class C { get() { return v; } } const c = new C(); if (n % 2) { var v: any = "odd" + n; } else { var v: any = "even" + n; } return [c.get(), new C().get()]; });
run("var in branches, class between", (n) => { if (n > 1) { var v: any = "a" + n; } class C { get() { return v; } up() { v = [v]; } } const c = new C(); const x = c.get(); if (n > 0) { var v: any = "b" + n; } c.up(); return [x, c.get(), v]; });
run("var in a loop", (n) => { const r: any[] = []; for (let i = 0; i < 3; i++) { class C { get() { return v; } } var v: any = n * 10 + i; r.push(new C()); } return r.map((c) => c.get()); });
run("var twice in a loop", (n) => { const r: any[] = []; for (let i = 0; i < 3; i++) { class C { get() { return v; } up() { return ++v; } } var v: any = n * 10 + i; r.push(new C()); if (i === 1) { var v: any = 7; } } r[0].up(); return r.map((c) => c.get()); });
run("var in try and catch", (n) => { class C { get() { return v; } } try { var v: any = n; if (n > 1) throw 0; } catch (e) { var v: any = -n; } finally { var v: any = [v]; } return new C().get(); });
run("var in a switch", (n) => { class C { get() { return v; } } switch (n) { case 1: var v: any = "one"; break; case 2: var v: any = "two"; default: var v: any = [v]; } return new C().get(); });
run("var over a parameter", (n) => { const f = (p: any) => { class C { get() { return p; } } const c = new C(); const a = c.get(); var p: any = [p, n]; return [a, c.get()]; }; return f("p"); });
run("var over a parameter with a default", (n) => { const f = (p: any = () => 1) => { class C { get() { return typeof p; } } const c = new C(); const a = c.get(); var p: any = n; return [a, c.get()]; }; return f(); });
run("var for head", (n) => { class C { get() { return i; } } const c = new C(); const r: any[] = [c.get()]; for (var i = 0; i < 2; i++) r.push(c.get()); for (var i = n; i < n + 2; i++) r.push(c.get()); return [...r, c.get()]; });
run("var for-of and for-in", (n) => { class C { get() { return k; } } const c = new C(); const r: any[] = []; for (var k of [n, n + 1] as any[]) r.push(c.get()); for (var k in { a: 1, b: 2 } as any) r.push(c.get()); return r; });
run("var in a pattern", (n) => { class C { get() { return [a, b]; } } const c = new C(); var { a, b = 2 }: any = { a: n }; const x = c.get(); var [b, a]: any = [n, "z"]; return [x, c.get()]; });
run("function and var", (n) => { class C { get() { return typeof g === "function" ? g() : g; } } const c = new C(); const x = c.get(); function g(): any { return n; } var g: any = [n]; return [x, c.get()]; });
run("own name", (n) => { class C { v = n; make() { return new C(); } static make() { return new C(); } self() { return C; } static n = n; count() { return ++C.n; } } const c = new C(); return [c.make().v, C.make().v, c.self() === C, c.count(), C.n, c.make() instanceof C]; });
run("own name, outer written", (n) => { class C { v = n; self() { return C; } } const D = C; const c = new C(); (C as any) = null; return [c.self() === D, C === null]; });
run("own name of an expression", (n) => { const X = class C { v = n; self() { return C; } }; return [new X().self() === X, new (new X().self())().v]; });
run("own name in statics", (n) => { class C { static a = n; static b = () => C.a; static { C.a += 1; } static #p = n; static p() { return C.#p; } } return [C.a, C.b(), C.p()]; });
run("own name in an extends chain", (n) => { class A { static k = n; who() { return A.k; } } class B extends A { static k = n * 2; own() { return [B.k, A.k, super.who()]; } } A.k += 5; return [new B().own(), new B().who()]; });
run("own name, private", (n) => { class C { #p = n; static read(x: C) { return #p in x ? x.#p : "no"; } twin() { const t = new C(); t.#p = this.#p + 1; return t; } } return [C.read(new C()), C.read(new C().twin()), C.read({} as any)]; });
run("own name, frozen", (n) => { class C { static made = 0; get() { return [C.name, late]; } static make() { return new C(); } } Object.freeze(C); const late = n; return [C.make().get(), new C() instanceof C]; });
run("own name and a later binding", (n) => { class C { static at = () => C.make().get(); static make() { return new C(); } get() { return late; } } const late = [n]; return C.at(); });
const twice = (n: number) => { const r: any[] = []; for (let i = 0; i < 2; i++) { class C { v = [n, i]; make() { return new C(); } } r.push(new C()); } return r; };
run("own name per iteration", (n) => { const [a, b] = twice(n); return [a.make().v, b.make().v, a.make() instanceof b.constructor, a.make() instanceof a.constructor]; });
function* gen(n: number): any { class C { get() { return v; } } const c = new C(); yield c.get(); if (n > 1) { var v: any = n; } else { var v: any = [n]; } yield c.get(); }
async function later(n: number) { class C { get() { return v; } } const c = new C(); await null; if (n > 1) { var v: any = n; } else { var v: any = [n]; } await null; return c.get(); }
(async () => { for (let n = 1; n <= 3; n++) console.log("async", JSON.stringify([...gen(n)]), JSON.stringify(await later(n))); })();
export {};
