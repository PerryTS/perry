// Growing keys and prefixes of a method that calls itself.
const o: any = { a: 1, b: 2, b_: 3, b__: 4 };
class T {
  f(k: any, q: any, i: any): any { const v = o[k]; if (i > 2) return v; return [v, this.f(q, q + "_", i + 1)].join("/"); }
  g(k: any, q: any, i: any): any { const v = o[k]; if (i > 2) return v; return [v, this.g(q + process.argv.length, `${q}_`, i + 1)].join("/"); }
}
console.log(new T().f("a", "b", 0), new T().g("a", "b", 0));
function s(p: any, i: any): any { let r = ""; switch (p) { case "a": r = "A"; break; case "a_": r = "B"; break; case "a__": r = "C"; break; default: r = "?"; } return i > 4 ? r : r + s(p + "_", i + 1); }
console.log(s("a", 0), s("b", 0));
// Functions that call nothing and make the next string: a result, a field, a thrown value.
function n(p: any): any { switch (p) { case "a": return p + "_"; case "a_": return "b" + p; } return p + "_"; }
class R { s: any = "a"; f(p: any) { switch (p) { case "a": this.s = p + "_"; break; case "a_": this.s = p + "b"; break; default: this.s = `${p}-`; } } }
function h(p: any): any { switch (p) { case "a": throw p + "_"; case "a_": throw p + "b"; } throw p + "_"; }
let x: any = "a", y: any = "a"; const w = new R();
for (let i = 0; i < 5; i++) { x = n(x); w.f(w.s); try { h(y); } catch (e) { y = e; } }
console.log(x, w.s, y);
