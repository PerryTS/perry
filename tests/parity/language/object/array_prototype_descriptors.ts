// The own property descriptors of %Array.prototype% (ECMA-262 20.1.2.8, 20.1.2.9, 10.1.5): every [[Value]] is a function, a
// primitive or the @@unscopables record (23.1.3.41: an ordinary object, null [[Prototype]], Boolean data properties), and the
// record a descriptor gives is the object a plain read gives.
class Mat { visible = true; get side() { return 1; } }

function protoGetters(obj: any): string[] {
  const keys: string[] = [];
  let proto = Object.getPrototypeOf(obj);
  while (proto) {
    const descriptors = Object.getOwnPropertyDescriptors(proto);
    for (const key in descriptors) {
      const descriptor = descriptors[key];
      if (descriptor && typeof descriptor.get === "function") keys.push(key);
    }
    proto = Object.getPrototypeOf(proto);
  }
  return keys;
}

const d: any = Object.getOwnPropertyDescriptors(Array.prototype);
let getters = 0, functions = 0, numbers = 0, rest = 0;
for (const k in d) {
  const x = d[k];
  if (x && typeof x.get === "function") getters++;
  else if (typeof x.value === "function") functions++;
  else if (typeof x.value === "number") numbers++;
  else rest++;
}
console.log(getters, functions > 30, numbers, rest);

const u: any = Object.getOwnPropertyDescriptor(Array.prototype, Symbol.unscopables);
console.log(typeof u.value, Object.getPrototypeOf(u.value) === null, u.writable, u.enumerable, u.configurable);
console.log(Object.keys(u.value).sort().join(","));
console.log(u.value.flat, u.value.push, u.value.toString);
console.log(u.value === (Array.prototype as any)[Symbol.unscopables]);
console.log(d[Symbol.unscopables] === undefined ? "no symbol key" : d[Symbol.unscopables].value === u.value);

// A store on the record through one read is seen through the other.
u.value.mark = new Mat();
console.log((Array.prototype as any)[Symbol.unscopables].mark.side);
(Array.prototype as any)[Symbol.unscopables].other = new Mat();
console.log(Reflect.getOwnPropertyDescriptor(Array.prototype, Symbol.unscopables)!.value.other.visible);
delete u.value.mark;
delete u.value.other;

const it: any = Object.getOwnPropertyDescriptor(Array.prototype, Symbol.iterator);
console.log(typeof it.value, it.value === Array.prototype.values, it.enumerable);
const byKey: any = Object.getOwnPropertyDescriptor(Array.prototype, process.argv[2] ?? "length");
console.log(typeof byKey.value, byKey.writable);

// The walk three.js makes (getKeys): an object, an Array, a subclass instance.
class List extends Array { get first() { return this[0]; } }
const values: any[] = [new Mat(), [new Mat()], new List()];
for (const v of values) console.log(protoGetters(v).join(","));
