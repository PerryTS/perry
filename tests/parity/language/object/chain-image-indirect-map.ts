// CHAINIMG: a builtin prototype born on its declared layout is filled only in a
// program whose realm reaches that layout. Here the family is born indirectly,
// through a computed global name and a realm-core touch, never written in the
// source: its prototype takes the generic birth and keeps every member.
const name = ["M", "a", "p"].join("");
const C: any = (globalThis as any)[name];
const m: any = new C([[1, "one"], [2, "two"]]);
console.log(m.size, m.get(2), m.has(1), m.has(3), [...m.keys()].join(","));
const p: any = Object.getPrototypeOf(m);
const own = ["constructor", "size", "clear", "delete", "entries", "forEach", "get", "has", "keys", "set", "values"];
console.log(own.filter((k) => Object.prototype.hasOwnProperty.call(p, k)).length, own.length);
console.log(p[Symbol.iterator] === p.entries, p[Symbol.toStringTag], Object.prototype.toString.call(m));
const d = Object.getOwnPropertyDescriptor(p, "size")!;
console.log(typeof d.get, d.enumerable, d.configurable);
p.extra = 7;
console.log(m.extra, Object.getPrototypeOf(p) === Object.prototype);
