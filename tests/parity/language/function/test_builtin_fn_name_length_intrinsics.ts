// A builtin function's `name` and `length` are intrinsic own data properties
// ({ writable: false, enumerable: false, configurable: true }), whether or not
// the runtime holds them in a per-function bag: reads, reflection, deletes,
// redefinitions, bound names and Function.prototype.toString agree with node.

const show = (label: string, f: any) => {
  console.log(label, JSON.stringify(f.name), f.length);
};

show("Object.assign", Object.assign);
show("Object.keys", Object.keys);
show("Object.getOwnPropertyNames", Object.getOwnPropertyNames);
show("Array.from", Array.from);
show("Array.of", Array.of);
show("String.fromCharCode", String.fromCharCode);
show("Array.prototype.splice", Array.prototype.splice);
show("Array.prototype.push", Array.prototype.push);
show("Object.prototype.hasOwnProperty", Object.prototype.hasOwnProperty);
show("Object.prototype.__defineGetter__", (Object.prototype as any).__defineGetter__);
show("Object.prototype.__lookupSetter__", (Object.prototype as any).__lookupSetter__);
show("Function.prototype.call", Function.prototype.call);
show("Function.prototype.bind", Function.prototype.bind);
show("Function.prototype[@@hasInstance]", (Function.prototype as any)[Symbol.hasInstance]);
show("RegExp.prototype.exec", RegExp.prototype.exec);
show("RegExp.prototype[@@split]", (RegExp.prototype as any)[Symbol.split]);
show("get flags", Object.getOwnPropertyDescriptor(RegExp.prototype, "flags")!.get);
show("get [Symbol.species]", Object.getOwnPropertyDescriptor(Array, Symbol.species)!.get);
show("Promise.prototype.then", Promise.prototype.then);

const t: any = setTimeout(() => {}, 0);
const tp = Object.getPrototypeOf(t);
show("Timeout.prototype.ref", tp.ref);
show("Timeout.prototype.hasRef", tp.hasRef);
clearTimeout(t);

console.log(JSON.stringify(Object.getOwnPropertyNames(Object.assign)));
console.log(JSON.stringify(Reflect.ownKeys(Function.prototype.call)));
console.log(JSON.stringify(Object.keys(Object.freeze)));
for (const k in Object.seal) console.log("for-in key", k);
for (const k of ["name", "length"]) {
  console.log(k, JSON.stringify(Object.getOwnPropertyDescriptor(Object.is, k)));
}
console.log("hasOwn name", Object.prototype.hasOwnProperty.call(Object.create, "name"));

// Assignment to a read-only intrinsic throws in strict code and changes nothing.
(function () {
  "use strict";
  try {
    (Object.values as any).name = "changed";
    console.log("assigned");
  } catch (e) {
    console.log("assign name throws", e instanceof TypeError);
  }
})();
console.log("after assign", Object.values.name);

// defineProperty redefines it in place; its other attributes stay.
Object.defineProperty(Object.entries, "name", { value: "renamed" });
console.log("defined", Object.entries.name, JSON.stringify(Object.getOwnPropertyDescriptor(Object.entries, "name")));
console.log(JSON.stringify(Object.getOwnPropertyNames(Object.entries)));
Object.defineProperty(Object.fromEntries, "length", { value: 7 });
console.log("defined length", Object.fromEntries.length, JSON.stringify(Object.getOwnPropertyNames(Object.fromEntries)));

// delete removes the own key; the inherited Function.prototype.name ("") shows.
console.log("delete name", delete (Object.getPrototypeOf as any).name);
console.log("after delete", JSON.stringify(Object.getPrototypeOf.name), Object.prototype.hasOwnProperty.call(Object.getPrototypeOf, "name"));
console.log(JSON.stringify(Object.getOwnPropertyNames(Object.getPrototypeOf)));
console.log("toString after delete", String(Object.getPrototypeOf));
console.log("delete length", delete (Object.setPrototypeOf as any).length, Object.setPrototypeOf.length);
console.log(JSON.stringify(Object.getOwnPropertyNames(Object.setPrototypeOf)));

// A later own property comes after length and name.
(Object.isFrozen as any).extra = 1;
console.log(JSON.stringify(Object.getOwnPropertyNames(Object.isFrozen)), Object.isFrozen.name, Object.isFrozen.length);
console.log(JSON.stringify(Object.keys(Object.isFrozen)));

// Bound functions take the target's name and length.
const b0 = Object.is.bind(null);
const b1 = Object.is.bind(null, 1);
console.log("bound", JSON.stringify(b0.name), b0.length, JSON.stringify(b1.name), b1.length);
const bd = (Object.defineProperty as any).bind(null, {}, "k");
console.log("bound 2 args", JSON.stringify(bd.name), bd.length);

// toString names the initial name.
console.log(String(Object.hasOwn));
console.log(String(Object.prototype.propertyIsEnumerable));
console.log(String((RegExp.prototype as any)[Symbol.match]));
console.log(String(Object.getOwnPropertyDescriptor(RegExp.prototype, "source")!.get));

// Not constructors, so no own prototype.
console.log("prototype", "prototype" in Object.assign, Object.prototype.hasOwnProperty.call(Array.from, "prototype"));
try {
  new (Object.keys as any)({});
  console.log("constructed");
} catch (e) {
  console.log("new throws", e instanceof TypeError);
}
