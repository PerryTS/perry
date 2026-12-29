// parity-compile-argv: --allow-computed-proto-writes
// DECISIONS 217: with --allow-computed-proto-writes a computed or copied key
// "__proto__" sets the prototype as in Node.
const P = { tag: "P" };
const k = ["__pro", "to__"].join("");

const a: any = {};
a[k] = P;
console.log("computed", a.tag, Object.getPrototypeOf(a) === P);

const parsed = JSON.parse('{"__proto__": {"x": 1}, "y": 2}');
const b: any = {};
for (const key in parsed) b[key] = parsed[key];
console.log("for-in copy", b.x, b.y, Object.keys(b).join(","));

const c: any = Object.assign({}, parsed);
console.log("assign", c.x, c.y, Object.keys(c).join(","));

const d: any = {};
Reflect.set(d, k, P);
console.log("Reflect.set", d.tag);

const e: any = {};
e.__proto__ = P;
console.log("literal", e.tag);
