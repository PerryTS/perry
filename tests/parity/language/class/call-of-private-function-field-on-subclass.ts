// A call of a private field that holds a function, on instances of subclasses.
class B { #f: any = function (this: any, x: any) { return [this instanceof B, x]; }; #g = (x: any) => x + 1; static call(o: any, x: any) { return o.#f(x); } static callg(o: any, x: any) { return o.#g(x); } callIt(x: any) { return this.#f(x); } get f() { return this.#f; } set f(v) { this.#f = v; } opt(o: any) { return o.#f?.(1); } spread(o: any, a: any[]) { return o.#f(...a); } }
class S extends B { y = 1; } class S2 extends S { z = 2; }
const t = (l: string, f: () => any) => { try { console.log(l, f()); } catch (e: any) { console.log(l, e.constructor.name, e.message); } };
for (const [n, o] of [["B", new B()], ["S", new S()], ["S2", new S2()]] as [string, any][]) {
  t(n + " call", () => B.call(o, 1)); t(n + " callg", () => B.callg(o, 1)); t(n + " this", () => o.callIt(2)); t(n + " opt", () => o.opt(o)); t(n + " spread", () => o.spread(o, [4]));
  t(n + " via", () => { o.f = (x: any) => "new" + x; return [B.call(o, 1), o.callIt(1)]; }); t(n + " nonfn", () => { o.f = 5; return B.call(o, 1); });
}
t("foreign", () => B.call({}, 1)); 
class St { static #h: any = (x: any) => "sh" + x; static go(c: any) { return c.#h(1); } } class St2 extends St {} t("static", () => St.go(St)); t("static sub", () => St.go(St2));
class Q { #f: any; constructor(f: any) { this.#f = f; } go() { const o: Q = this; return o.#f(1); } static st(o: Q) { return o.#f(1); } static st2(o: Q) { return o.#f.call(o, 1); } static st3(o: Q) { return (o.#f)(1); } }
class QS extends Q { constructor() { super((x: any) => "q" + x); } }
class QT extends Q {}
t("1", () => new QS().go()); t("2", () => Q.st(new QS())); t("3", () => Q.st2(new QS())); t("4", () => Q.st3(new QS())); t("5", () => new QT((x: any) => "t" + x).go()); t("6", () => Q.st(new QT((x: any) => "t" + x)));
class R { #f = (x: any) => "r" + x; run(o: R) { return o.#f(2); } } class RS extends R { } t("7", () => new R().run(new RS())); t("8", () => new RS().run(new R())); t("9", () => new RS().run(new RS()));
class V { #f; constructor() { this.#f = function (this: any, x: any) { return this.k + x; }; } k = 5; static call(o: V) { return o.#f(2); } } class VS extends V { k = 7; } t("10", () => V.call(new VS())); t("11", () => V.call(new V()));
function mk() { class W { #f = (x: any) => "w" + x; static call(o: any) { return o.#f(3); } } class WS extends W { } return [W.call(new WS()), W.call(new W())]; } t("12", mk);
class Y { #cb: (() => string) | null = null; set(cb: any) { this.#cb = cb; return this; } fire() { return this.#cb!(); } fire2(o: Y) { if (o.#cb) return o.#cb(); } } class YS extends Y { a = 1; b = 2; } t("13", () => new YS().set(() => "cb").fire()); t("14", () => { const y = new YS().set(() => "cb"); return y.fire2(y); });
class Z<T> { #h: Map<string, any> = new Map(); #f = (x: any) => x; eq(o: Z<T>) { return o.#f(o.#h.size); } } class ZS extends Z<string> { } t("15", () => new ZS().eq(new ZS()));
