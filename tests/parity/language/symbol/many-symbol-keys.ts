// Thousands of symbol keys on one object: order, delete, redefinition,
// attributes and copies answer as for a few.
const count = 3000;
const keys: symbol[] = [];
const object: any = { first: 1 };
for (let i = 0; i < count; i++) {
  const key = Symbol("k" + i);
  keys.push(key);
  object[key] = i;
  if (i % 500 === 0) object["name" + i] = i;
}
const names = () => Object.getOwnPropertySymbols(object).map((key) => key.description);
const total = () => keys.reduce((sum, key) => sum + (object[key] ?? 0), 0);
console.log(total(), names().length, Object.keys(object).join());

for (let i = 0; i < count; i += 3) delete object[keys[i]];
console.log(total(), names().length, names().slice(0, 5).join(), keys[3] in object, keys[4] in object);

object[keys[3]] = "back";
object[keys[4]] = "same place";
console.log(names().slice(0, 4).join(), names().at(-1), object[keys[3]], object[keys[4]]);

Object.defineProperty(object, keys[5], { value: "hidden", enumerable: false });
Object.defineProperty(object, keys[7], { get: () => "got", configurable: true });
Object.defineProperty(object, keys[8], { value: 8, writable: false, configurable: false });
console.log(object[keys[5]], object[keys[7]], Reflect.set(object, keys[8], 9), object[keys[8]]);
console.log(Reflect.deleteProperty(object, keys[8]), Reflect.deleteProperty(object, keys[7]));
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(object, keys[5])), object[Symbol("k9")]);

const copy = { ...object };
console.log(Object.getOwnPropertySymbols(copy).length, keys[5] in copy, copy[keys[10]]);

// Allocation between the reads moves the symbols.
let garbage: any[] = [];
for (let i = 0; i < 50_000; i++) garbage.push({ i });
garbage = [];
console.log(names().length, object[keys[2999]], object[keys[1]], Reflect.ownKeys(object).length);
