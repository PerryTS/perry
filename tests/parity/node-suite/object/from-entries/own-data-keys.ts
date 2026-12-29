// parity-compile-argv: --allow-computed-proto-writes
// DECISIONS 217: this case writes "__proto__" through a computed or copied key,
// which stops a default build (exit 70); the flag gives the Node treatment tested here.
// Object.fromEntries defines every entry as an own data property
// (CreateDataPropertyOnObject, ECMA-262 20.1.2.7), never through [[Set]].
const P = { q: 1 };

const a: any = Object.fromEntries([["__proto__", P]]);
console.log(
  "proto-key",
  JSON.stringify(Object.keys(a)),
  a.q,
  Object.getPrototypeOf(a) === Object.prototype,
  Object.getOwnPropertyDescriptor(a, "__proto__")?.value === P,
);

const m: any = Object.fromEntries(new Map<any, any>([["__proto__", P], ["k", 2]]));
console.log("map", JSON.stringify(Object.keys(m)), m.q, m.k, Object.getPrototypeOf(m) === Object.prototype);

const d: any = Object.fromEntries([["a", 1], ["b", 2], ["a", 3]]);
console.log("duplicates", JSON.stringify(Object.entries(d)));

const dupProto: any = Object.fromEntries([["__proto__", P], ["__proto__", 5]]);
console.log("dup-proto", JSON.stringify(Object.keys(dupProto)), dupProto.q, Object.getOwnPropertyDescriptor(dupProto, "__proto__")?.value);

const sym = Symbol("s");
const s: any = Object.fromEntries([[sym, 4], [1, "one"]]);
console.log("keys", s[sym], Object.getOwnPropertySymbols(s).length, JSON.stringify(Object.keys(s)));

const copy: any = { ...a };
console.log("spread", JSON.stringify(Object.keys(copy)), copy.q, Object.getPrototypeOf(copy) === Object.prototype);

const target: any = {};
Object.assign(target, a);
console.log("assign", target.q, Object.getPrototypeOf(target) === P);

const parsed: any = JSON.parse('{"__proto__":{"q":1}}');
console.log("json", JSON.stringify(Object.keys(parsed)), parsed.q);
