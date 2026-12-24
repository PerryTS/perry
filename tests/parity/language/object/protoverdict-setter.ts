// Adds on realm-default receivers while %Object.prototype% is unbuilt, then
// after the program reaches it (it is built and sealed), and adds whose
// prototype is a user object that gains a setter, a getter-only accessor or
// a non-writable key between adds. A compiled program cannot change a
// built-in prototype (DEC 250), so those keys live on user prototypes.
function add(o: any, i: number): void {
  o.a = i;
  o.b = i + 1;
  o.c = i + 2;
  o.d = i + 3;
}
function show(tag: string, o: any): void {
  console.log(tag, JSON.stringify(o), Object.keys(o).join(","));
}
let sum = 0;
for (let i = 0; i < 1000; i++) {
  const t: any = {};
  add(t, i);
  sum += t.a + t.d;
}
console.log("unbuilt", sum);
const early: any = {};
add(early, 1);

const OP = Object.getPrototypeOf(early);
console.log("built", OP === Object.prototype, typeof OP.hasOwnProperty);
sum = 0;
for (let i = 0; i < 1000; i++) {
  const t: any = {};
  add(t, i);
  sum += t.b + t.c;
}
console.log("sealed", sum, early.hasOwnProperty("c"), "c" in early);
show("early", early);

const P: any = {};
const kids: any[] = [];
for (let i = 0; i < 3; i++) {
  const k = Object.create(P);
  add(k, i);
  kids.push(k);
}
const seen: string[] = [];
Object.defineProperty(P, "c", {
  set(v: any) {
    seen.push("set c " + v);
  },
  get() {
    return "inherited c";
  },
  configurable: true,
});
for (let i = 0; i < 3; i++) {
  const k = Object.create(P);
  add(k, 10 + i);
  show("setter" + i, k);
}
console.log("seen", seen.join("|"));
show("kid-before", kids[0]);
kids[0].c = 99;
show("kid-own-overwrite", kids[0]);
delete P.c;
const afterDelete = Object.create(P);
add(afterDelete, 20);
show("after-delete", afterDelete);

Object.defineProperty(P, "b", { value: "ro", writable: false, configurable: true });
const ro = Object.create(P);
add(ro, 30);
show("nonwritable", ro);
console.log("b", ro.b, Object.hasOwn(ro, "b"));
try {
  (function () {
    "use strict";
    const s = Object.create(P);
    s.b = 5;
    console.log("strict no throw", s.b);
  })();
} catch (e: any) {
  console.log("strict", e instanceof TypeError);
}
delete P.b;

let gets = 0;
Object.defineProperty(P, "d", {
  get() {
    gets++;
    return "g";
  },
  configurable: true,
});
const g = Object.create(P);
add(g, 40);
show("getter-only", g);
console.log("gets", gets, g.d);
delete P.d;

class Base {
  set a(v: any) {
    seen.push("Base.a " + v);
  }
}
class Kid extends Base {}
const inst: any = new Kid();
add(inst, 50);
show("class-setter", inst);
console.log("seen2", seen.join("|"));
const mid: any = {};
add(mid, 60);
Object.setPrototypeOf(mid, P);
Object.defineProperty(P, "e", { set(v: any) { seen.push("e " + v); }, configurable: true });
mid.e = 7;
const fresh: any = {};
add(fresh, 70);
fresh.e = 8;
show("mid", mid);
show("fresh", fresh);
console.log("seen3", seen.join("|"));
