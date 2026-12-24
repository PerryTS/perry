// A parent class that reads variables of the function it is declared in, constructed through a child class.
const t = (f: () => any) => { try { return JSON.stringify(f(), (_k, v) => (typeof v === "function" ? "fn:" + JSON.stringify(v()) : typeof v === "bigint" ? v + "n" : v)); } catch (e: any) { return e.name + ": " + e.message; } };
const makers: Record<string, (n: number) => any> = {
  "super()": (n) => { const v = "v" + n; class P { m = [n, v]; } class C extends P { constructor() { super(); } } return C; },
  "super(arg)": (n) => { const v = "v" + n; class P { m = [n, v]; a; constructor(a: any) { this.a = a; } } class C extends P { constructor(x: any) { super(x + v); } } return C; },
  "super(arg), fewer": (n) => { const v = "v" + n; class P { m = [n, v]; a; b; constructor(a?: any, b?: any) { this.a = a; this.b = b; } } class C extends P { constructor() { super(1); } } return C; },
  "super(arg), more": (n) => { const v = "v" + n; class P { m = [n, v]; a; constructor(a?: any) { this.a = a; } } class C extends P { constructor() { super(...([1, 2, 3] as [any])); } } return C; },
  "no constructor": (n) => { const v = "v" + n; class P { m = [n, v]; } class C extends P { } return C; },
  "no constructor, own field": (n) => { const v = "v" + n; class P { m = [n, v]; } class C extends P { x = v + "x"; } return C; },
  "three levels": (n) => { const v = "v" + n; class A { m = [n, v]; } class B extends A { constructor() { super(); } } class C extends B { constructor() { super(); } } return C; },
  "three levels, middle without": (n) => { const v = "v" + n; class A { m = [n, v]; } class B extends A { } class C extends B { constructor() { super(); } } return C; },
  "three levels, all read": (n) => { const v = "v" + n, w = "w" + n; class A { m = [n, v]; } class B extends A { b = [w]; constructor() { super(); this.b.push(v); } } class C extends B { c = v + w; constructor() { super(); this.b.push("c"); } } return C; },
  "parent constructor reads": (n) => { const v = "v" + n; class P { m: any; constructor() { this.m = [n, v]; } } class C extends P { constructor() { super(); } } return C; },
  "parent constructor calls a method": (n) => { const v = "v" + n; class P { m: any; constructor() { this.m = this.get(); } get() { return [n, v]; } } class C extends P { constructor() { super(); } } return C; },
  "parent constructor calls the child": (n) => { const v = "v" + n, w = "w" + n; class P { m: any; constructor() { this.m = [v, this.get()]; } get() { return v; } } class C extends P { constructor() { super(); } get() { return w; } } return C; },
  "different variables": (n) => { const v = "v" + n, w = "w" + n; class P { m = v; } class C extends P { c = w; constructor() { super(); } } return C; },
  "same name in blocks": (n) => { const v = "outer" + n; class P { m = v; } { const v = "inner" + n; class C extends P { c = v; constructor() { super(); } } return C; } },
  "parameter of the child": (n) => { const v = "v" + n; class P { m = v; } class C extends P { c; constructor(v: any) { super(); this.c = v; } } return C; },
  "arrow fields": (n) => { const v = "v" + n; class P { m = () => [n, v]; q = () => () => v; } class C extends P { constructor() { super(); } } return C; },
  "arrow with this": (n) => { const v = "v" + n; class P { a = 1; m = () => [this.a, v]; } class C extends P { constructor() { super(); this.a = 2; } } return C; },
  "private field": (n) => { const v = "v" + n; class P { #p = v; #q = () => v + n; get p() { return [this.#p, this.#q()]; } m = this.p; } class C extends P { #p = "c" + v; c; constructor() { super(); this.c = [this.#p, this.p]; } } return C; },
  "static fields and a block": (n) => { const v = "v" + n; class P { static s = v; static r: any; static { this.r = [v, n]; } m = [P.s, P.r, v]; } class C extends P { static c = v + "c"; m2 = [C.s, C.c]; constructor() { super(); } } return C; },
  accessor: (n) => { const v = "v" + n; class P { a = v; get m() { return [this.a, v]; } set m(x) { this.a = x + v; } } class C extends P { c; constructor() { super(); this.m = "set"; this.c = this.m; } } return C; },
  "computed key": (n) => { const v = "v" + n; class P { ["k" + 1] = v; } class C extends P { constructor() { super(); } } return C; },
  "class expressions": (n) => { const v = "v" + n; const P = class { m = [n, v]; }; const C = class extends P { constructor() { super(); } }; return C; },
  "named class expression": (n) => { const v = "v" + n; const P = class Q { m = [n, v, Q.name]; }; return class extends P { constructor() { super(); } }; },
  "child in another function": (n) => { const v = "v" + n; class P { m = [n, v]; } const make = (B: typeof P) => { const w = "w" + n; return class extends B { c = w; constructor() { super(); } }; }; return make(P); },
  "conditional super": (n) => { const v = "v" + n; class P { m = v; } class C extends P { constructor() { if (n) super(); else { super(); } } } return C; },
  "super in an arrow": (n) => { const v = "v" + n; class P { m = v; } class C extends P { constructor() { const s = () => super(); s(); } } return C; },
  "parent used too": (n) => { const v = "v" + n; class P { m = [n, v]; } class C extends P { constructor() { super(); } } return class { both = [new P().m, new C().m, new C() instanceof P]; }; },
  "constructor returns an object": (n) => { const v = "v" + n; class P { constructor() { return { m: v } as any; } } class C extends P { c = v; constructor() { super(); } } return C; },
  "built-in parent": (n) => { const v = "v" + n; class P extends Array { m = v; } class C extends P { constructor() { super(); this.push(v); } } return class { a = [new C().m, new C().length, new C()[0]]; }; },
  "error parent": (n) => { const v = "v" + n; class P extends Error { m = v; } class C extends P { constructor() { super("text " + v); } } return class { a = [new C().m, new C().message, new C() instanceof P]; }; },
};
const mixin = (Base: any, tag: string) => { const w = tag + "!"; return class extends Base { constructor() { super(); this[tag] = w; } own = [...(this.own ?? []), w]; }; };
makers["mixin"] = (n) => { const v = "v" + n; class P { m = [n, v]; } return mixin(mixin(P, "a" + n), "b"); };
const factory = (n: number) => { const v = "f" + n; return class { m = [n, v]; }; };
makers["factory parent"] = (n) => { class C extends factory(n) { constructor() { super(); } } return C; };
for (const [name, make] of Object.entries(makers)) {
  const kept: any[] = [];
  for (const n of [1, 2, 3]) { const K = make(n); const o = t(() => new K("arg")); kept.push(K); console.log(name, n, o); }
  for (const K of kept) console.log(name, "later", t(() => new K("again")));
}
async function later(n: number) { const v = "v" + n; await null; class P { m = [n, v]; } class C extends P { constructor() { super(); } } await null; return C; }
function* steps(n: number) { let v = "v" + n; class P { m = [n, v]; } class C extends P { constructor() { super(); } } yield new C().m; v += "!"; yield new C().m; return C; }
const instance = { make(n: number) { const v = "v" + n; class P { m = [n, v]; } class C extends P { constructor() { super(); } } return new C(); } };
const once = (() => { const v = "once"; class P { m = [v]; k: any; constructor() { this.k = v; } } class C extends P { constructor() { super(); } } return C; })();
const onceBody = (() => { const v = "once", w = "w"; class A { k: any; constructor(a: any) { this.k = [a, v]; } } class B extends A { b: any; constructor(b: any) { super(b + w); this.b = w; } } class C extends B { constructor(...r: any[]) { super(r[0]); } } return C; })();
console.log("once, constructor only", t(() => new onceBody("x")), t(() => new onceBody("y")));
console.log("once", t(() => new once()), t(() => new once()));
console.log("instances", t(() => [1, 2, 3].map((n) => instance.make(n)).map((o) => o.m)));
for (const n of [1, 2]) { const g = steps(n); console.log("generator", t(() => [g.next().value, g.next().value]), t(() => new (g.next().value as any)())); }
(async () => { const [A, B] = await Promise.all([later(1), later(2)]); console.log("async", t(() => new A()), t(() => new B())); })();
{ const v = "module block"; class P { m = v; } class C extends P { constructor() { super(); } } console.log("block", t(() => new C())); }
export {};
