// CHAINIMG: a declared-layout family born indirectly (computed global name and a
// realm-core touch, never written in the source) takes the generic birth.
const name = ["S", "e", "t"].join("");
const C: any = (globalThis as any)[name];
const s: any = new C([3, 1, 3, 2]);
console.log(s.size, s.has(3), s.has(4), [...s].join(","));
const p: any = Object.getPrototypeOf(s);
console.log(Object.getOwnPropertyNames(p).sort().join(","));
console.log(p.values === p.keys, p[Symbol.iterator] === p.values, p[Symbol.toStringTag]);
console.log([...s.union(new C([9]))].join(","), s.isSubsetOf(new C([1, 2, 3, 4])));
console.log(Object.prototype.toString.call(s), Object.getPrototypeOf(p) === Object.prototype);
