// `super()` called by an arrow of the constructor binds the constructor's own `this`; a read before it throws.
const T = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, e.name); } };
class B { v: any; constructor(a: any = 1) { this.v = a; } who() { return "w" + this.v; } }
class Spread extends B { f = "f"; r: any; constructor() { const s = (...a: any[]) => { super(...(a as [any])); }; s(7); this.r = this.v + this.f; } }
class Plain extends B { r: any; constructor() { const s = () => { super(5); return this.v; }; const x = s(); this.r = x + super.who(); } }
class Expression extends B { r: any; constructor() { const s = () => super(3); s(); this.r = this.v; } }
class Both extends B { r: any; constructor(a: any) { const s = (...x: any[]) => { super(...(x as [any])); return this; }; if (a) s(a); else s("none"); this.r = this.who(); } }
class Callback extends B { r: any; constructor() { [1].forEach((n) => { super(n); }); this.r = this.v; } }
class Nested extends B { r: any; constructor() { (() => (() => super(9))())(); this.r = this.v; } }
class Early extends B { constructor() { const s = () => super(); (this as any).x = 1; s(); } }
class Twice extends B { r: any; constructor() { const s = () => super(); s(); try { s(); this.r = "no throw"; } catch (e: any) { this.r = e.name; } } }
class Never extends B { constructor() { const s = () => super(); if (s.length) s(); (this as any).x = 1; } }
class Order extends B { #p: any; constructor() { const s = () => super(); const o = { get a() { s(); return 1; } }; this.#p = o.a; } get p() { return this.#p; } }
T("spread", () => new Spread().r); T("plain", () => new Plain().r); T("expression", () => new Expression().r);
T("both", () => new Both(3).r + new Both(0).r); T("callback", () => new Callback().r); T("nested", () => new Nested().r);
T("early", () => new Early().v); T("twice", () => new Twice().r); T("never", () => new Never().v); T("order", () => new Order().p);
T("in a function", () => ["a", "b"].map((u) => { class C extends B { r: any; constructor() { const s = () => super(u); s(); this.r = this.v; } } return new C().r; }).join());
// The value of `super()` is `this`.
class Kept { constructor() { return { kept: true } as any; } }
class Value extends B { r: any; constructor() { const x = super() as any; this.r = x === this; } }
class ValueSpread extends B { r: any; constructor(...a: any[]) { const x = super(...(a as [any])) as any; this.r = (x === this) + "" + x.v; } }
class ValueArrow extends B { r: any; constructor() { const s = () => super(4) as any; const x = s(); this.r = (x === this) + "" + x.v; } }
class ValueKept extends Kept { constructor() { const x = super() as any; x.same = x === this; } }
class ValueUsed extends B { r: any; constructor(a: any) { (a ? (super(a) as any) : (super("n") as any)).r = "set"; } }
class Comma extends B { r: any; constructor(a: any) { super(a), this.r = this.v; } }
class Statement extends B { constructor() { super(); } }
T("value", () => [new Value().r, new ValueSpread(8).r, new ValueArrow().r, JSON.stringify(new ValueKept()), new ValueUsed(2).r + new ValueUsed(0).v, new Comma(6).r, new Statement().v].join());
