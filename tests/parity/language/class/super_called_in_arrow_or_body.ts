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
export {};
