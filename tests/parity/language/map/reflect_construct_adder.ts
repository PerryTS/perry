// Reflect.construct of a collection with another new target fills the object
// through the `set` / `add` of the new target's prototype.
class Box { v: any = 1; get() { return this.v; } }
const box = new Box();
const show = (what: string) => {
  console.log(what, box.get() + 1, typeof box.v);
  box.v = 1;
};
const adder = { set(k: any, v: any) { box.v = "set"; return this; }, add(v: any) { box.v = "add"; return this; } };
function F() {}
F.prototype = adder;
class C { set(k: any, v: any) { box.v = "class set"; return this; } add(v: any) { box.v = "class add"; return this; } }
const P = new Proxy(function () {}, { get: (t: any, k: any) => (k === "prototype" ? adder : t[k]) });
for (const [name, NT] of [["function", F], ["class", C], ["proxy", P]] as [string, any][]) {
  Reflect.construct(Map, [[[1, 2]]], NT);
  show(name + " Map");
  Reflect.construct(WeakMap, [[[{}, 2]]], NT);
  show(name + " WeakMap");
  Reflect.construct(Set, [[1]], NT);
  show(name + " Set");
  Reflect.construct(WeakSet, [[{}]], NT);
  show(name + " WeakSet");
  Reflect.construct(Map, [], NT);
  Reflect.construct(Set, [null], NT);
  show(name + " no iterable");
}

// An adder that throws closes the iterator, and the constructor throws.
function T() {}
T.prototype = { add() { throw new Error("adder"); } };
const items = {
  [Symbol.iterator]() {
    return { next: () => ({ value: 1, done: false }), return() { box.v = "closed"; return {}; } };
  },
};
try {
  Reflect.construct(Set, [items], T as any);
} catch (e: any) {
  console.log(e.message);
}
show("close");
