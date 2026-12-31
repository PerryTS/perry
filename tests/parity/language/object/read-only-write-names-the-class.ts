"use strict";
// The TypeError of a write to a read-only property names the receiver by its
// class or constructor, at a direct write as through a helper.
class Account {
  constructor() {
    Object.defineProperty(this, "id", { value: 1, writable: false });
  }
}
class Savings extends Account {}
function Old(this: any) {
  Object.defineProperty(this, "id", { value: 1 });
}
const text = (run: () => void) => {
  try {
    run();
    return "no throw";
  } catch (e) {
    return String(e);
  }
};
const put = (o: any, k: string) => text(() => { o[k] = 2; });

console.log(text(() => { (new Account() as any).id = 2; }));
console.log(text(() => { (new Savings() as any).id = 2; }));
console.log(text(() => { (new (Old as any)() as any).id = 2; }));
console.log(text(() => { (new Account() as any).id += 2; }));
console.log(put(new Account(), "id"), put(new Savings(), "id"), put(new (Old as any)(), "id"));

// A read-only property that the receiver inherits.
const heir: any = Object.create(new Account());
console.log(text(() => { heir.id = 2; }));

// Many own keys.
const wide: any = new Account();
for (let i = 0; i < 40; i++) wide["k" + i] = i;
console.log(text(() => { wide.id = 2; }), wide.id);

const plain: any = Object.defineProperty({}, "id", { value: 1 });
console.log(text(() => { plain.id = 2; }));

// Frozen instances, a prototype, an own `constructor` and a namespace.
console.log(put(Object.freeze(new (Old as any)()), "id"), put(Object.freeze(Object.create(heir, { id: { value: 1 } })), "id"));
console.log(put(Object.defineProperty(Account.prototype, "fixed", { value: 1 }), "fixed"));
console.log(put(Object.freeze({ id: 1, constructor: function Zed() {} }), "id"), put(Math, "PI"));

const own = { id: { value: 1 } };
// Without a constructor of its own or inherited, the object is named by its tag.
const nameless = [
  Object.create(null, own),
  Object.create(null, { ...own, [Symbol.toStringTag]: { value: "Tag" } }),
];
class Text { toString() { return "text"; } }
// Neither data that is no function, nor a class with a `toString` of its own, names it.
nameless.push(
  Object.create({ constructor: { name: "Decoy" }, [Symbol.toStringTag]: "Record" }, own),
  Object.defineProperties(new Text(), own),
  Object.create(Text.prototype, own),
);
for (const o of nameless) console.log(put(o, "id"));

// Naming the receiver runs no getter and no Proxy trap.
const kind = (run: () => void) => {
  try {
    run();
    return "no throw";
  } catch (e: any) {
    return e.name;
  }
};
const guarded: any = {};
Object.defineProperty(guarded, "constructor", {
  get() {
    console.log("ran");
    throw new RangeError("mine");
  },
});
const below: any = Object.create(guarded, own);
console.log(kind(() => { below.id = 2; }));

const trap = () => {
  throw new RangeError("trap");
};
const proxied: any = Object.create(new Proxy({}, { set: () => false, get: trap }), own);
console.log(kind(() => { proxied.id = 2; }));

function Named() {}
Object.defineProperty(Named, "name", {
  get() {
    console.log("ran");
    throw new RangeError("name");
  },
});
const named: any = Object.create(Named.prototype, own);
console.log(kind(() => { named.id = 2; }));
