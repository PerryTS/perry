// `new` on a function declaration's value constructs.
function P(this: any, x: number, y?: number) { this.x = x; this.y = y; }
P.prototype.get = function (this: any) { return this.x; };
function R(this: any) { this.a = 1; return { b: 2 }; }
function Prim(this: any) { this.a = 1; return 5; }
function boom() { throw new Error("boom"); }
function make(C: any, a: number) { return new C(a); }
const p: any = new (P as any)(4);
const Q: any = P;
console.log(p.x, p.y, p.get(), p.constructor === P, Object.getPrototypeOf(p) === P.prototype, Object.keys(p).join(","));
console.log(new Q(5).x, make(P, 6).x, new ({ P } as any).P(7).get(), new (R as any)().b, new (Prim as any)().a);
for (const f of [() => 1, async function () {}, function* () {}] as any[]) {
  try { new f(); console.log("constructed"); } catch (e: any) { console.log(e instanceof TypeError); }
}
try { new (boom as any)(); } catch (e: any) { console.log(e.message); }
