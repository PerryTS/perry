// A function that returns a text made from its parameter: each call gets the text of its own argument.
class Builder {
  sub: any = null; last: any = null;
  prop(property: any = "d", node: any = null): any { let s; if (node !== null) { s = node.sub; } else { s = this.sub; } let r; if (s) { r = property ? (s + "_" + property) : s; } else { r = property; } this.last = r; return r; }
  out(node: any = null): any { return this.prop("outputNode", node); }
}
const b = new Builder(), v: any = { sub: "V" }, data: any = {};
const show = (...a: any[]) => console.log(a.map((x) => String(x)).join(" "));
show(b.prop(), b.prop(undefined), b.prop(void 0, v), b.prop(null), b.prop(null, v), b.prop("", v), b.prop("out"), b.prop("out", v), b.last);
show(b.prop(process.argv.length > 90 ? "many" : "few", v), b.prop(7), b.prop(7, v), b.prop({ toString: () => "obj" }, v), b.out(), b.out(v), b.last);
b.sub = "F";
for (const name of ["variable", "type", undefined, "variable"]) { const k = b.prop(name); data[k] = (data[k] || 0) + 1; }
data[b.prop("variable")] += 10;
show(JSON.stringify(data), data[b.prop("type")], data[b.prop()], data[b.prop("none")]);
// The argument changes after the first call.
function grow(p: any = "d"): any { return p + "_"; }
const o: any = { a: "a", u: undefined };
for (let i = 0; i < 4; i++) { o.a = grow(o.a); o.u = grow(o.u); }
show(o.a, o.u, o.a === "a____", o.u === "d____");
// Two parameters, a fallback, a write in the body.
function two(p: any, q: any = "e"): any { return p + "-" + q; }
function fall(p?: any): any { const q = p ?? "n"; return "x" + q; }
function write(p: any = "d", w: any = false): any { if (w) p = "w"; return "x" + p; }
function add(p: any): any { p += "!"; return "x" + p; }
show(two("a", "b"), two("c"), two("a"), two(undefined, "u"), two("a", null), fall("a"), fall(), fall(null), fall(0), fall(""));
show(write("a"), write(), write("a", true), write(undefined, true), add("a"), add("b"), add(undefined));
// Closures, `arguments`, spread calls.
const c: any = { get: null, set: null };
function keep(p: any = "d"): any { c.get = () => p; c.set = (x: any) => { p = x; return "s" + p; }; return "x" + p; }
show(keep("a"), c.get(), c.set("late"), c.get(), keep(), c.get());
function args(p: any): any { return "x" + p + arguments[0] + arguments.length; }
const s: any = ["s", "t"], e: any = [];
show(args("a"), args("a", "b"), args(...s), write(...e), write(...e, "z"), write(...s.slice(0, 1)), two("p", ...s), two(...s));
// A captured variable is no argument of the call.
function mk(pre: any): any { class C { f(): any { return "x" + pre; } } return new C(); }
show(mk("a").f("b"), mk("c").f());
// A generator and an async function.
function* gen(p: any = "d"): any { yield "x" + p; return "y" + p; }
async function later(p: any = "d"): Promise<any> { await null; return "x" + p; }
const it = gen("a"); show(it.next().value, it.next().value, [...gen()].join(), [...gen("b")].join());
// A text that grows per level.
class R { f(p: any = "a", i: any = 0): any { if (i > 3) return "x" + p; return this.g(p + "_", i + 1); } g(p: any = "b", i: any = 0): any { if (i > 3) return "y" + p; return this.f(p + "-", i + 1); } }
show(new R().f(), new R().g(), new R().f("c", 2), new R().g(undefined, 3));
Promise.all([later("a"), later(), later(undefined), later("b")]).then((r) => show(...r));
