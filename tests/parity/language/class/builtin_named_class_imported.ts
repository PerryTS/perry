// Program classes named like builtins, imported: no builtin runs in their place.
import { Map, Set, Promise, Date, URLSearchParams, URL, RegExp, WeakRef, TextDecoder, TextEncoder, Error } from "./_helpers/builtin_named_classes.ts";
const p = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "threw", String(e)); } };
class Holder { d: Date = new Date(); m: Map<string, number> = new Map<string, number>(); s: Set<number> = new Set<number>(); u: URL = new URL(); q = new URLSearchParams(); r = new RegExp(); t = new TextDecoder(); }
const mk = (): Date => new Date();
function mk2() { return new Date(); }
function f(d: Date, m: Map<string, number>, s: Set<number>, pr: Promise<number>, q: URLSearchParams, u: URL, r: RegExp, w: WeakRef<object>, t: TextDecoder, te: TextEncoder, e: Error) {
  p("d", () => [d.getTime(), d.getFullYear(), d.toLocaleString(), d.valueOf(), d.toISOString(), d.constructor === Date, new (d.constructor as any)().getTime()]);
  p("m", () => [m.get("a"), m.set("a", 1), m.has("a"), m.size, m.keys(), m.forEach(null), m.delete("a"), m.clear(), m.n]);
  p("s", () => [s.add(1), s.has(1), s.size, s.values(), s.delete(1)]);
  p("pr", () => [pr.then(null), pr.catch(), pr.finally()]);
  p("q", () => [q.size, q.get("a"), q.has(), q.forEach()]);
  p("u", () => [u.pathname, u.searchParams.get(), u.searchParams.size, u.toString(), u.toJSON(), JSON.stringify(u), JSON.stringify({ u })]);
  u.pathname = "/new"; p("u2", () => [u.pathname]);
  p("r", () => [r.lastIndex, r.source, r.flags, r.test("x"), r.exec("x")]);
  p("w", () => [w.deref()]); p("t", () => [t.decode(), t.decode(1), t.encoding, te.encode("a")]); p("e", () => [e.message, e.stack]);
}
f(new Date(), new Map<string, number>(), new Set<number>(), new Promise<number>(4), new URLSearchParams(), new URL(), new RegExp(), new WeakRef<object>(), new TextDecoder(), new TextEncoder(), new Error());
const h = new Holder();
p("holder", () => [h.d.getTime(), h.d.toISOString(), h.m.get("z"), h.m.size, h.s.has(1), h.s.size, h.u.toJSON(), h.q.size, h.q.get("b"), h.r.test("a"), h.t.decode()]);
p("made", () => [mk().getTime(), mk().toISOString(), mk2().getTime(), [new Date()][0].getTime(), [new Date()].map((x) => x.getTime())]);
p("chain", () => [new Map<string, number>().get("a"), new Set<number>().add(3), new URL().searchParams.get(), new URLSearchParams().get("r"), new URLSearchParams().size, new TextDecoder().decode(new Uint8Array([65]))]);
const lm = new Map<string, number>(); const ls = new Set<number>(); const lq = new URLSearchParams(); const lt = new TextDecoder(); const lp = new Promise<number>(1); const lu = new URL();
p("locals", () => [lm.get("a"), lm.size, ls.add(1), ls.size, lq.get("a"), lq.size, lt.decode(), lp.then(null), lu.searchParams.size, lu.toString()]);
let v; v = new Date(); p("assigned", () => [v.getTime(), v.toISOString()]);
class Sub extends Date { x = 1; } const sb = new Sub(); p("sub", () => [sb.getTime(), sb.toISOString(), sb.x, sb]);
class SubM extends Map<string, number> { x = 1; } const sm = new SubM(); p("subm", () => [sm.get("a"), sm.size, sm.x]);
class SubQ extends URLSearchParams { x = 1; } const sq = new SubQ(); p("subq", () => [sq.get("a"), sq.size, sq.x]);
class SubU extends URL { y = 1; constructor() { super(); this.y = 5; } } const su = new SubU(); p("subu", () => [su.pathname, su.y, su.toString()]);
class SubD extends Date { y = 1; constructor() { super(); this.y = 5; } } const sd = new SubD(); p("subd", () => [sd.time, sd.y, sd.getTime()]);
class SubE extends Error { y = 1; constructor() { super(); this.y = 5; } } const se = new SubE(); p("sube", () => [se.message, se.y, se.stack]);
class SubR extends RegExp { y = 1; } p("subr", () => [new SubR().source, new SubR().y, new SubR().test("a")]);
class SubP extends Promise<number> { y = 1; } p("subp", () => [new SubP(3).y, new SubP(3).then(null)]);
