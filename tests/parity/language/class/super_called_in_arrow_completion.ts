// An arrow's `super()` runs a base constructor that has its own `this`; a constructor whose arrow never ran has none.
const T = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, e.name); } };
const off = (globalThis as any).perryUnsetName;
class NoThis { constructor(a: any) { if (a === 99) console.log("99"); } }
class Field { v = 4; }
class FieldOfThis { v = 4; w = (this as any).v + 1; }
class None {}
class Uses { v: any; constructor(a: any) { this.v = a; } }
class Mid extends Uses {}
class Mid2 extends Uses { constructor(a: any) { super(a); this.v++; } }
class Mid3 extends Uses { constructor(a: any) { const s = () => super(a); s(); this.v += 2; } }
T("base without this", () => { class C extends NoThis { r: any; constructor() { const s = () => { super(5); }; if (off) super(0); s(); this.r = 1; } } return new C().r; });
T("base field", () => { class C extends Field { r: any; constructor() { const s = () => { super(); }; if (off) super(); s(); this.r = this.v; } } return new C().r; });
T("base field of this", () => { class C extends FieldOfThis { r: any; constructor() { const s = () => { super(); }; s(); this.r = this.w; } } return new C().r; });
T("base empty", () => { class C extends None { r: any; constructor() { const s = () => { super(); }; if (off) super(); s(); this.r = 1; } } return new C().r; });
T("base uses this", () => { class C extends Uses { r: any; constructor() { const s = () => { super(5); }; if (off) super(0); s(); this.r = this.v; } } return new C().r; });
T("base uses this, arrow only", () => { class C extends Uses { r: any; constructor() { const s = (n: any) => { super(n); }; [6].forEach(s); this.r = this.v; } } return new C().r; });
T("grandparent", () => { class C extends Mid { r: any; constructor() { const s = () => { super(5); }; if (off) super(0); s(); this.r = this.v; } } return new C().r; });
T("derived parent", () => { class C extends Mid2 { r: any; constructor() { const s = () => { super(5); }; if (off) super(0); s(); this.r = this.v; } } return new C().r; });
T("arrow in both", () => { class C extends Mid3 { r: any; constructor() { const s = () => { super(5); }; s(); this.r = this.v; } } return new C().r; });
class Top extends Uses { r: any; constructor() { const s = () => { super(5); }; if (off) super(0); s(); this.r = this.v; } }
class TopD extends Mid2 { r: any; constructor() { const s = () => { super(5); }; if (off) super(0); s(); this.r = this.v; } }
T("top level", () => [new Top().r, new TopD().r].join());
// Completion without `super()`.
class Caught extends Uses { constructor() { const s = () => super(1); if (off) s(); try { this.v = 1; } catch {} } }
class Unread extends Uses { constructor(a: any) { const s = () => super(1); if (off) s(); if (a) this.v = 1; } }
class Bare extends Uses { constructor(a: any) { const s = () => super(7); if (a) return; s(); } }
class Maybe extends Uses { constructor(a: any) { const s = () => super(8); if (a === 1) s(); if (a === 2) return { v: "own" } as any; } }
class NoSuper extends Uses { constructor(a: any) { if (a) return { v: "own" } as any; } }
class Leaf extends Unread {}
class Below extends Unread { constructor(a: any) { super(a); } }
class BelowSpread extends Maybe { constructor(...a: any[]) { super(...(a as [any])); } }
T("caught", () => new Caught().v); T("not reached", () => new Unread(0).v); T("reached", () => new Unread(1).v);
T("return before", () => new Bare(1).v); T("return after", () => new Bare(0).v);
for (const a of [0, 1, 2]) { T("maybe " + a, () => new Maybe(a).v); if (a < 2) T("maybe spread " + a, () => new BelowSpread(a).v); }
T("no super", () => new NoSuper(1).v); T("no super, no value", () => new NoSuper(0).v);
T("inherited", () => new Leaf(0).v); T("below", () => new Below(0).v);
const made = (C: any, ...a: any[]) => Reflect.construct(C, a).v;
T("constructed", () => made(Unread, 0)); T("constructed maybe", () => made(Maybe, 1) + made(Maybe, 2)); T("constructed no value", () => made(Maybe, 0));
T("in a function", () => ["a", "b"].map((u) => { class C extends Uses { constructor(b: any) { const s = () => super(u); if (b) s(); } } let r = new C(1).v; try { new C(0); r += "!"; } catch (e: any) { r += e.name; } return r; }).join());
// `this` is evaluated before the key and the value of a store.
class Key extends Uses { constructor() { const s = () => super(1); const o = { get a() { s(); return "k"; } }; (this as any)[o.a] = 2; } }
class Val extends Uses { constructor() { const s = () => super(1); const o = { get a() { s(); return "k"; } }; (this as any).k = o.a; } }
class KeyLater extends Uses { constructor() { const s = () => super(1); const o = { get a() { return "k"; } }; s(); (this as any)[o.a] = 2; } }
class InKey extends Uses { constructor() { (this as any)[(super(1) as any, "k")] = 2; } }
T("key", () => (new Key() as any).k); T("value", () => (new Val() as any).k); T("key later", () => (new KeyLater() as any).k); T("super in key", () => (new InKey() as any).k);
