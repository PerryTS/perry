// @ts-nocheck
// A constructor whose super() call is in an arrow or in its own body, by path.
const T = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name); } };
class B { constructor(a = 0) { this.v = a; } }
class Either extends B { constructor(u) { const init = () => super(1); if (u) { init(); return; } super(2); } }
class EitherBlock extends B { constructor(u) { const init = () => { super(1); }; if (u) { init(); return; } super(2); } }
class EitherThis extends B { constructor(u) { const init = () => { super(1); this.w = this.v; return this; }; if (u) { const x = init(); x.same = x === this; return; } super(2); this.w = "d"; } }
class EitherElse extends B { constructor(u) { const init = () => super(1); if (u) init(); else super(2); this.w = this.v; } }
class EitherSpread extends B { constructor(...a) { const init = (...x) => super(...x); if (a[0]) { init(...a); return; } super(...a, 5); } }
class ReadThis extends B { constructor(u) { const get = () => this; const init = () => super(3); if (u) { init(); this.got = get() === this; return; } super(4); this.got = get() === this; } }
class NeitherMix extends B { constructor(a, b) { const f = () => super(); if (a) f(); else if (b) super(); } }
class NeitherDirect extends B { constructor(a) { if (a) super(0); } }
class NeitherArrow extends B { constructor(a) { const f = () => super(0); if (a) f(); } }
class ArrowThenDirect extends B { constructor() { const f = () => super(1); f(); super(2); } }
class DirectThenArrow extends B { constructor() { const f = () => super(1); super(2); f(); } }
for (const [n, C] of Object.entries({ Either, EitherBlock, EitherThis, EitherElse, EitherSpread, ReadThis })) for (const u of [true, false]) T(n + " " + u, () => JSON.stringify(new C(u)) + (new C(u) instanceof C));
T("mix 00", () => new NeitherMix(0, 0)); T("mix 10", () => new NeitherMix(1, 0).v); T("mix 01", () => new NeitherMix(0, 1).v);
T("arrow 0", () => new NeitherArrow(0).v); T("arrow 1", () => new NeitherArrow(1).v);
T("arrow then direct", () => new ArrowThenDirect().v); T("direct then arrow", () => new DirectThenArrow().v);
T("direct 0", () => new NeitherDirect(0));
// The fields the parent stores are own keys of the instance, from any arrow.
class Point { constructor(o) { this.o = o; this.p = 1; } }
class Concise extends Point { constructor(i) { const s = (o) => super(o); s({ i }); this.sum = this.o.i; } }
class Block extends Point { constructor(i) { const s = (o) => { super(o); }; s({ i }); this.sum = this.o.i; } }
class Called extends Point { constructor(i) { [{ i }].forEach((o) => { super(o); }); this.sum = this.o.i; } }
class Empty extends Point {}
class Grand extends Empty { constructor(i) { [{ i }].forEach((o) => { super(o); }); this.sum = this.o.i; } }
for (const C of [Concise, Block, Called, Grand]) T(C.name, () => { let t = 0; for (let i = 0; i < 300; i++) t += new C(i).sum; return JSON.stringify(new C(5)) + t; });
// Each field initializer of the chain runs once.
let ran = 0;
class Root { f = ++ran; constructor(a) { this.a = a; } }
class Middle extends Root { g = ++ran; constructor(a) { super(a); } }
class Once extends Middle { h = ++ran; constructor(a) { const s = (x) => { super(x); }; s(a); } }
class OnceOrBody extends Middle { h = ++ran; constructor(a) { const s = (x) => { super(x); }; if (a) { s(a); return; } super(a); } }
for (const make of [() => new Once(1), () => new OnceOrBody(1), () => new OnceOrBody(0)]) { ran = 0; T("fields", () => JSON.stringify(make()) + ran); }
// A parent that returns another object, and native ones, which make the object.
class Other { constructor() { return { other: 1 }; } }
class OfOther extends Other { constructor() { const s = () => super(); const r = s(); this.same = r === this; } }
class Arr extends Array { constructor(...a) { const s = () => super(...a); s(); this.tag = "t"; } }
class MapOf extends Map { constructor(e) { const s = () => super(e); const x = s(); this.same = x === this; } }
class Target extends EventTarget { constructor() { const s = () => super(); s(); this.addEventListener("x", () => console.log("heard")); } }
T("other", () => JSON.stringify(new OfOther()));
T("array", () => { const a = new Arr(1, 2); a.push(3); return a.length + a.tag + a.join() + (a instanceof Arr); });
T("map", () => { const m = new MapOf([[1, 2]]); return m.get(1) + " " + m.size + m.same; });
T("event target", () => new Target().dispatchEvent(new Event("x")));
export {};
