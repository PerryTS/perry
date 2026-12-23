// @ts-nocheck
// Every way a field stored after `super()` can still be absent or not the
// stored value, each class with an imported parent.
import { IpEv, IpCall, IpSet, IpRO, IpRead, IpSink, IpFrozen, seen } from "./base.ts";
const out = [];
const probe = (o) => (o.flag === true ? "T" : String(o.flag));
class P0 extends IpEv { constructor() { super(); this.a = 1; this.flag = true; } }
class A1 extends IpEv { constructor() { super(); out.push("A1" + String(this.flag)); this.flag = true; } }
class B2 extends IpEv { constructor() { super(); this.m(); this.flag = true; } m() { out.push("B2" + probe(this)); } }
let leaked = null;
class C3 extends IpEv { constructor(t) { super(); leaked = this; if (t) throw new Error("x"); this.flag = true; } }
class D4 extends IpCall { constructor() { super(); this.flag = true; } init() { out.push("D4" + probe(this)); } }
class E5 extends IpSet { constructor() { super(); this.flag = true; } }
class F6 extends IpRO { constructor() { super(); try { this.flag = true; } catch (e) { out.push("F6throw"); } } }
class G7 extends IpEv { constructor(c) { super(); if (c) this.flag = true; } }
class H8 extends IpEv { constructor() { super(); this.flag = true; } }
class I9 extends IpEv { constructor() { super(); this.flag = true; } }
function NT() {}
Object.defineProperty(NT.prototype, "flag", { set(v) {}, get() { return "nt"; } });
class J10 extends IpFrozen { constructor() { super(); try { this.flag = true; } catch (e) { out.push("J10throw"); } } }
class K11 extends IpEv { constructor() { super(); this.flag = true; return { other: 1 }; } }
class L12 extends IpEv { constructor(c) { super(); if (c) return; this.flag = true; } }
class M13 extends IpEv { constructor() { super(); this.flag = true; } }
class N14 extends IpRead { constructor() { super(); this.flag = true; } }
class O15 extends IpSink { constructor() { super(); out.push("O15" + probe(seen[seen.length - 1])); this.flag = true; } }
class Q16 extends P0 { constructor() { super(); this.q = 2; } }
// One read site per receiver: a claim about the class's own objects must
// not cover an object built for another `new.target`.
class R17 extends IpEv { constructor() { super(); this.flag = true; } }
function NT2() {}
Object.defineProperty(NT2.prototype, "flag", { set(v) {}, get() { return "nt2"; } });
const foreign = () => { const r = Reflect.construct(R17, [], NT2); return String(r.flag) + (r instanceof R17 ? "i" : "n"); };
const own = () => { const r = new R17(); return String(r.flag); };
export const run = () => {
  out.push("P0" + probe(new P0()));
  out.push("A1" + probe(new A1()));
  out.push("B2" + probe(new B2()));
  try { new C3(true); } catch (e) { out.push("C3" + probe(leaked)); }
  out.push("C3" + probe(new C3(false)));
  out.push("D4" + probe(new D4()));
  out.push("E5" + probe(new E5()));
  out.push("F6" + probe(new F6()));
  out.push("G7" + probe(new G7(false)) + probe(new G7(true)));
  const h = new H8(); delete h.flag; out.push("H8" + probe(h));
  out.push("I9" + probe(Reflect.construct(I9, [], NT)) + probe(new I9()));
  out.push("J10" + probe(new J10()));
  out.push("K11" + probe(new K11()));
  out.push("L12" + probe(new L12(true)) + probe(new L12(false)));
  out.push("M13" + probe(Object.create(M13.prototype)) + probe(new M13()));
  out.push("N14" + probe(new N14()) + seen[0]);
  out.push("O15" + probe(new O15()));
  out.push("Q16" + probe(new Q16()));
  out.push("R17" + foreign() + own());
  return out.join(" ");
};
