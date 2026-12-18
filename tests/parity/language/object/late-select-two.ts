// R-WORD-UNSTABLE: two late-key literals hold the key at different slots.
// Neither has a class id, so no selector tells them apart: the read and the
// store are the complete generic operations. A third site has them at one
// slot beside a literal with a class id.
function site(o: any) { return o.pv; }
function put(o: any, v: string) { o.pv = v; }
function same(o: any) { return o.h; }
function f1(): any { return { h: 7, pv: "a" }; }
function f2(): any { return { h: 8, g: 0, pv: "b" }; }
function lateX(o: any) { o.x = 1; }
function lateY(o: any) { o.y = 2; }
function lateS(o: any) { o.s = 3; }
function lateT(o: any) { o.t = 4; }
const fixed: any = { g: 0, g2: 0, g3: 0, pv: "c", h: 9 };
const p = f1(), q = f1(), r = f2(), u = f2();
lateX(p); lateY(p);
lateY(q); lateX(q);
lateS(r); lateT(r);
lateT(u); lateS(u);
let acc = "";
let n = 0;
for (let i = 0; i < 40; i++) {
  acc = site(p) + site(q) + site(r) + site(u) + site(fixed);
  n += same(p) + same(q) + same(r) + same(u) + same(fixed);
  if (i === 20) { put(q, "A"); put(u, "B"); put(fixed, "C"); }
}
console.log(acc, n);
console.log(Object.keys(p).join(","), Object.keys(q).join(","), Object.keys(r).join(","), Object.keys(u).join(","));
console.log(JSON.stringify([p, q, r, u, fixed]));
