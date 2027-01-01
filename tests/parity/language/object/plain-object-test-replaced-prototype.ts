// A constructor given another `prototype` value while a loop runs the
// plain-object test on its instances: a primitive one gives `Object.prototype`.
class Cell { witness = 1; }
class C { a = 1; k: any = () => "plain"; }
const o: any = { a: 0, k: () => new Cell() };
function pick(v: any): any { if (Object.getPrototypeOf(v) === Object.prototype) return v; return o; }
function show(q: any) { const r = q.k("abc"); return typeof r === "string" ? r : "cell" + r.witness; }
const n = process.argv.length + 1;
function F(this: any) { this.a = 1; this.k = () => "inst"; }
for (let i = 0; i < n; i++) { const x: any = new (F as any)(); console.log(i, show(pick(x))); if (i === 1) F.prototype = Object.prototype; if (i === 2) (F as any).prototype = 5; }
