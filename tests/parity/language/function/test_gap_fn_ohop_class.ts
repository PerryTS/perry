// Class objects: a static hasOwnProperty, inherited by a subclass; a parent that gains it later; a static accessor.
class A { static hasOwnProperty(k: string) { return "static:" + k; } }
class B extends A {}
class C {}
class D extends C {}
const xs: any[] = [A, B, C, D];
for (const c of xs) console.log(String(c.hasOwnProperty("prototype")));
class P {}
class P2 extends P {}
class P3 extends P2 {}
const ys: any[] = [P, P2, P3, C];
for (const c of ys) console.log(String(c.hasOwnProperty("name")));
(P as any).hasOwnProperty = (k: string) => "later:" + k;
for (const c of ys) console.log(String(c.hasOwnProperty("name")));
class G { static get hasOwnProperty() { return (k: string) => "getter:" + k; } }
class G2 extends G {}
const zs: any[] = [G, G2, C];
for (const c of zs) console.log(String(c.hasOwnProperty("length")));
class F { static hasOwnProperty = (k: string) => "field:" + k; }
for (const c of [F, C] as any[]) console.log(String(c.hasOwnProperty("length")));
// A class expression evaluated per iteration: one evaluation gets a static.
const made: any[] = [];
for (let i = 0; i < 3; i++) {
  const E = class {};
  if (i === 1) (E as any).hasOwnProperty = (k: string) => "per-eval:" + k;
  made.push(E);
}
for (const c of made) console.log(String(c.hasOwnProperty("prototype")));
// Only subclasses at the site: a parent static method, and a parent that gains the key, sit on the chain.
class A2 { static hasOwnProperty(k: string) { return "pstatic:" + k; } }
class B2 extends A2 {}
class B3 extends B2 {}
for (const c of [B2, B3, C] as any[]) console.log(String(c.hasOwnProperty("name")));
class Q1 {}
class Q2 extends Q1 {}
class Q3 extends Q2 {}
(Q1 as any).hasOwnProperty = (k: string) => "plater:" + k;
for (const c of [Q2, Q3, D] as any[]) console.log(String(c.hasOwnProperty("name")));
