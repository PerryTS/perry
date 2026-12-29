// A parent constructor deletes a property that is not there; the fields of the
// class below are still defined on the instance.
const seen: any = { zz: 1 }; delete seen.zz;
let del = 0;
const mix = (X: any) => class extends X { mx = 1; my = "s"; } as any;
class A { d: any; constructor(v: any) { this.d = v; if (del) delete (this as any).zz; } }
class B extends A { y = 1; }
class C extends mix(B) { }
class D extends mix(A) { }
const p = (n: string, o: any) => { let k = ""; for (const x in o) k += x + ","; console.log(n, JSON.stringify(o), o.mx, o.my, o.y, k, "mx" in o, Object.hasOwn(o, "mx")); };
for (const [n, K] of [["C", C], ["D", D]] as any[]) {
  del = 0; for (let i = 0; i < 4; i++) p(n, new K(i));
  del = 1; for (let i = 0; i < 4; i++) p(n + " deleted", new K(i));
  const o = new K(9); o.mx = { heap: [1] }; o.q = 2; p("written", o); delete o.mx; p("removed", o); o.mx = 3; p("again", o);
  del = 0; p(n, new K(5));
}
