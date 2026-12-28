// A rebound class value read through parameters, closures, loops, exports and itself.
class N { v = "N"; static s() { return "N.s"; } static t = "N.t"; } class O { v = "O"; static s() { return "O.s"; } static t = "O.t"; }
let v: any = N; v = O; console.log(new v().v, v.s(), v.t);
let w: any = class { v = "w"; static s() { return "w.s"; } static t = "w.t"; }; let x: any = w; x = O; console.log(new x().v, x.s(), x.t, new w().v, w.s(), w.t);
function f(z: any) { let q: any = N; if (z) q = O; return [new q().v, q.s(), q.t].join(); } console.log(f(0), f(1));
function g(a: any) { if (!a) a = class { v = "g"; static s() { return "g.s"; } static t = "g.t"; }; return [new a().v, a.s(), a.t].join(); } console.log(g(0), g(O));
let y: any = N; const chg = () => { y = O; }; chg(); console.log(new y().v, y.s(), y.t);
let k: any; const init = () => { k = class { v = "k"; static s() { return "k.s"; } static t = "k.t"; }; }; init(); console.log(new k().v, k.s(), k.t);
export let ex: any = class { v = "ex"; static s() { return "ex.s"; } static t = "ex.t"; }; ex = O; console.log(new ex().v, ex.s(), ex.t);
let sb: any = class SB { static n = 0; static { this.n = 5; } static inc() { return ++SB.n; } #p = 1; get p() { return this.#p; } }; const sb0 = sb; sb = O; console.log(sb0.inc(), sb0.n, new sb0().p, sb.n, sb0.name);
let an: any = class { static who() { return an.name; } self() { return an; } }; const an0 = an; an = O; console.log(an0.who(), an0.name, new an0().self() === O);
for (let i: any = class { v = "i0"; static s() { return 0; } }, n = 0; n < 2; n++) { console.log(new i().v, i.s()); i = O; }
const arr = [1, 2].map((n) => { let c: any = class { n = n; static s() { return n; } }; if (n === 2) c = O; return [new c().n, c.s()]; }); console.log(arr);
let ch: any = class { v = "base"; static s() { return "base"; } }; ch = class extends ch { w = "ext"; static s() { return "ext+" + super.s(); } }; const ci = new ch(); console.log(ci.v, ci.w, ch.s());
let dec: any = class { v = "d"; }; dec = ((c: any) => { c.mark = 1; return c; })(dec); console.log(new dec().v, dec.mark);
