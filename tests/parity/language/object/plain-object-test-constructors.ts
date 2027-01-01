class C { q: any; constructor(q: any) { this.q = q; } }
function walk(o: any): string { let s = ""; if (o && Object.getPrototypeOf(o) === Object.prototype) { for (const k in o) s += k + "=" + typeof o[k] + ":" + String(o.q) + ";"; } return s; }
// the prototype a constructor gives: replaced, a primitive, a foreign or bound new target
function F(this: any) { this.q = "f"; }
function G(this: any) { this.q = "g"; } G.prototype = Object.prototype;
function H(this: any) { this.q = "h"; } (H as any).prototype = 5;
class K extends C { constructor() { super("k"); return { q: "ret" } as any; } }
const all: any[] = [new (F as any)(), new (G as any)(), new (H as any)(), Reflect.construct(C, ["o"], Object),
  Reflect.construct(C, ["hh"], H as any), Reflect.construct(C, ["b"], (F as any).bind(null)), Reflect.construct(C, ["ff"], F as any), new K(), new C("c")];
console.log(all.map(walk).join("|"));
