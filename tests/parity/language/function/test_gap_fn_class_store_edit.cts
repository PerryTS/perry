// Edits of a class function object's own keys (delete, define, add,
// setPrototypeOf) are its store's and its parent link's.
const has = (o: any, k: any): string =>
  [Object.prototype.hasOwnProperty.call(o, k), k in o, Object.hasOwn(o, k)]
    .map((b) => (b ? 1 : 0))
    .join("");

class Q {
  static s = 1;
  static m() {
    return 1;
  }
  static get g() {
    return 2;
  }
}
const q: any = Q;
console.log("start", has(q, "s"), has(q, "m"), has(q, "g"), has(q, "name"), has(q, "length"));
delete q.s;
delete q.m;
console.log("deleted", has(q, "s"), has(q, "m"), Object.getOwnPropertyNames(q).join(","));
delete q.name;
console.log("name", has(q, "name"), JSON.stringify(q.name));
delete q.length;
console.log("length", has(q, "length"), q.length);
delete q.g;
console.log("g", has(q, "g"));
Object.defineProperty(q, "s", { value: 9, enumerable: false, configurable: true });
console.log("defined", has(q, "s"), q.s);
Object.defineProperty(q, "acc", {
  get() {
    return 1;
  },
  configurable: true,
});
console.log("acc", has(q, "acc"), q.acc);
try {
  Object.defineProperty(q, "prototype", { value: {} });
  console.log("no throw");
} catch (e) {
  console.log("prototype", e instanceof TypeError);
}
console.log("prototype own", has(q, "prototype"), delete q.prototype);
q.dyn = 1;
console.log("dyn", has(q, "dyn"), Object.getOwnPropertyNames(q).join(","));
q.s = undefined;
console.log("undef", has(q, "s"));

class A {
  static a = 1;
}
class B extends A {}
const b: any = B;
console.log("B0", has(b, "a"), has(b, "z"));
Object.setPrototypeOf(b, { z: 1 });
console.log("B1", has(b, "a"), has(b, "z"), has(b, "call"));
Object.setPrototypeOf(b, null);
console.log("B2", has(b, "a"), has(b, "z"), has(b, "call"), has(b, "prototype"));
Object.setPrototypeOf(b, Array);
console.log("B3", has(b, "isArray"), has(b, "call"), has(b, "a"));
Object.setPrototypeOf(b, A);
console.log("B4", has(b, "a"), has(b, "isArray"));

class P {
  static p = 1;
}
class C extends P {}
const p: any = P;
console.log("C0", has(C, "p"));
delete p.p;
console.log("C1", has(C, "p"));
p.p = 2;
console.log("C2", has(C, "p"));

class P2 {
  static m() {
    return 1;
  }
}
class C2 extends P2 {
  static m() {
    return 2;
  }
}
const c2: any = C2;
delete c2.m;
console.log("C2m", has(c2, "m"), c2.m());

class D {}
Object.setPrototypeOf(D, Map);
console.log("D", has(D, "groupBy"), has(D, "call"));

class F {
  static x = 1;
}
Object.freeze(F);
console.log("frozen", has(F, "x"), has(F, "y"), Object.isFrozen(F));

let n = 0;
for (let i = 0; i < 3000; i++) {
  if (i === 1500) delete (A as any).a;
  if ("a" in B) n++;
  if (A.hasOwnProperty("a")) n += 2;
}
console.log("loop", n);
