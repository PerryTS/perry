// A builtin constructor is reached without its name; the store names the member.
// Each line uses another member, because the stores stay.
const k: any = process.argv[2] ?? "constructor";
const zero: any = 0;

// Run-time key.
zero[k].isInteger = 5;
console.log("key", typeof Number.isInteger);

// Reflect.get.
const R: any = Reflect.get(Object(0), "constructor");
R.isFinite = 5;
console.log("Reflect.get", typeof Number.isFinite);

// The prototype of a class that extends the constructor.
class X extends Array {}
const A: any = Object.getPrototypeOf(X);
A.isArray = 5;
console.log("getPrototypeOf", typeof Array.isArray);

// The value of a descriptor.
const d: any = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(new Map()), "constructor");
d.value.groupBy = 5;
console.log("descriptor", typeof Map.groupBy);
const ds: any = Object.getOwnPropertyDescriptors(Object.getPrototypeOf(new Date()));
ds[k].value.now = 5;
console.log("descriptors", typeof Date.now);

// Computed destructuring.
const { [k]: S } = Object("") as any;
S.fromCharCode = 5;
console.log("destructured", typeof String.fromCharCode);

// Through an array and a Map.
const list: any[] = [zero[k]];
const map = new Map<string, any>([["c", list[0]]]);
map.get("c").isSafeInteger = 5;
console.log("array and Map", typeof Number.isSafeInteger);

// Deleted, defined, assigned, in a destructuring, from a method's `this`.
delete zero[k].isNaN;
console.log("delete", typeof Number.isNaN);
Object.defineProperty(zero[k], "parseInt", { value: 5 });
console.log("defineProperty", typeof Number.parseInt);
Object.assign(zero[k], { parseFloat: 5 });
console.log("assign", typeof Number.parseFloat);
[(""[k as any] as any).raw] = [5];
console.log("pattern", typeof String.raw);
class M {
  m(this: any) {
    this.fromCodePoint = 5;
  }
}
Reflect.apply(M.prototype.m, ""[k as any], []);
console.log("this", typeof String.fromCodePoint);
