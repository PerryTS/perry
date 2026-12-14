// subclassing builtins, literal key order with numeric keys, __proto__ in literals
class MyArr extends Array { first() { return this[0]; } }
const a = new MyArr(); a.push(4, 5);
console.log(a.first(), a.length, a instanceof Array, a instanceof MyArr, Array.isArray(a), MyArr.length);
class MyErr extends Error { constructor(m) { super(m); this.name = "MyErr"; } code() { return 7; } }
const e = new MyErr("boom");
console.log(e.message, e.name, e instanceof Error, e.code(), String(e), MyErr.length);
class MyMap extends Map { getOr(k, d) { return this.has(k) ? this.get(k) : d; } }
const m = new MyMap([["x", 1]]);
console.log(m.getOr("x", 0), m.getOr("y", 9), m.size, (MyMap.prototype as any).getOr.length);
const lit = { b: 1, 2: "two", a: 3, 1: "one", "10": "ten", c: 4 };
console.log(Object.keys(lit).join(","), JSON.stringify(lit));
const proto = { hi() { return "hi"; } };
const withProto = { __proto__: proto, x: 1 } as any;
console.log(withProto.hi(), Object.keys(withProto).join(","), Object.getPrototypeOf(withProto) === proto);
const own = { ["__proto__"]: 5, y: 2 } as any;
console.log(Object.keys(own).join(","), own.__proto__);
