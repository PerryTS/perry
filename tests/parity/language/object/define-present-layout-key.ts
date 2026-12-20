// A data or generic definition (Object.defineProperty, Reflect.defineProperty,
// Object.defineProperties) of a key a program store writes too. The store
// makes the key one of the literal's layout; a definition that meets it
// present changes an existing property ([[DefineOwnProperty]], ECMA-262
// 10.1.6.3 step 5 on), with the default attributes too, and the other keys
// of the object must read the same before and after.
const D = (v: number) => ({ value: v, writable: true, enumerable: true, configurable: true });

// The store, then the definition with the default attributes.
const f1: any = { q: 1 };
f1.y = 2;
Object.defineProperty(f1, "y", { value: 5, writable: true, enumerable: true, configurable: true });
f1.z = 4;
console.log("f1", f1.q, f1.y, f1.z, Object.keys(f1).join(","));

// The store, then a definition with other attributes.
const f2: any = { a: 1 };
f2.y = 2;
Object.defineProperty(f2, "y", { value: 5, writable: false, enumerable: false, configurable: true });
console.log("f2", f2.a, f2.y, Object.keys(f2).join(","));

// Every key stored after birth.
const f3: any = {};
f3.q = 1;
f3.y = 2;
Object.defineProperty(f3, "y", { value: 5, writable: true, enumerable: true, configurable: true });
f3.z = 4;
console.log("f3", f3.q, f3.y, f3.z, Object.keys(f3).join(","));

// The definition, then the store.
const f4: any = { b: 1 };
Object.defineProperty(f4, "y", { value: 5, writable: true, enumerable: true, configurable: true });
f4.y = 3;
console.log("f4", f4.b, f4.y, Object.keys(f4).join(","));

// The definition (not enumerable), then the store.
const f5: any = { c: 1 };
Object.defineProperty(f5, "y", { value: 5, writable: true, enumerable: false, configurable: true });
f5.y = 3;
console.log("f5", f5.c, f5.y, Object.keys(f5).join(","));

// Two definitions, then the store.
const f6: any = { d: 1 };
Object.defineProperty(f6, "y", { value: 5, writable: true, enumerable: true, configurable: true });
Object.defineProperty(f6, "y", { value: 6, writable: true, enumerable: true, configurable: true });
f6.y = 3;
console.log("f6", f6.d, f6.y, Object.keys(f6).join(","));

// Control: two definitions with other attributes of a key no store writes.
const f7: any = { e: 1 };
Object.defineProperty(f7, "y", { value: 5, writable: false, enumerable: false, configurable: true });
Object.defineProperty(f7, "y", { value: 6, writable: false, enumerable: false, configurable: true });
console.log("f7", f7.e, f7.y, Object.keys(f7).join(","));

// Object.defineProperties after the stores.
const f8: any = { g: 1 };
f8.y = 2;
f8.z = 3;
Object.defineProperties(f8, {
  y: { value: 5, writable: true, enumerable: true, configurable: true },
  z: { value: 6, writable: false, enumerable: false, configurable: true },
});
console.log("f8", f8.g, f8.y, f8.z, Object.keys(f8).join(","));

// Reflect.defineProperty after the store.
const f9: any = { h: 1 };
f9.y = 2;
console.log("f9", Reflect.defineProperty(f9, "y", { value: 5, writable: false, enumerable: false, configurable: true }));
console.log("f9", f9.h, f9.y, Object.keys(f9).join(","));

// One definition site run twice on one object.
const f10: any = { i: 1 };
for (let n = 0; n < 3; n++) {
  Object.defineProperty(f10, "y", { value: n, writable: true, enumerable: true, configurable: true });
}
f10.y = f10.y + 10;
console.log("f10", f10.i, f10.y, Object.keys(f10).join(","));

// One definition site, one object per run; the store on another object of
// the same literal.
function mk(): any {
  return { j: 1 };
}
const objs = [mk(), mk(), mk()];
objs[0].y = 7;
for (const o of objs) {
  Object.defineProperty(o, "y", D(8));
}
console.log("f11", objs.map((o) => o.j + ":" + o.y + ":" + Object.keys(o).join(",")).join(" "));

// A generic descriptor after the store keeps the value.
const f12: any = { k: 1 };
f12.y = 2;
Object.defineProperty(f12, "y", { enumerable: false });
console.log("f12", f12.k, f12.y, Object.keys(f12).join(","));

// The definition in a helper, the store in another.
function put(o: any) {
  o.y = 2;
}
function def(o: any) {
  Object.defineProperty(o, "y", { value: 5, writable: true, enumerable: true, configurable: true });
}
const f13: any = { l: 1 };
put(f13);
def(f13);
console.log("f13", f13.l, f13.y, Object.keys(f13).join(","));

// A key from a set of two names.
const f14: any = { m: 1 };
f14.y = 2;
const name = ["y", "w"][f14.m - 1];
Object.defineProperty(f14, name, { value: 5, writable: true, enumerable: true, configurable: true });
console.log("f14", f14.m, f14.y, f14.w, Object.keys(f14).join(","));

// Controls: a key no store writes, defined once and twice.
const c1: any = { n: 1 };
Object.defineProperty(c1, "y", { value: 5, writable: true, enumerable: true, configurable: true });
Object.defineProperty(c1, "y", { value: 6, writable: true, enumerable: true, configurable: true });
console.log("c1", c1.n, c1.y, Object.keys(c1).join(","));
const c2: any = { o: 1 };
c2.z = 2;
Object.defineProperty(c2, "y", { value: 5, writable: false, enumerable: false, configurable: true });
console.log("c2", c2.o, c2.y, c2.z, Object.keys(c2).join(","));

// A class instance: a key stored after construction, then defined.
class C {
  p = 1;
}
const k1: any = new C();
k1.y = 2;
Object.defineProperty(k1, "y", { value: 5, writable: false, enumerable: false, configurable: true });
console.log("k1", k1.p, k1.y, Object.keys(k1).join(","));
