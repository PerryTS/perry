// JSON.stringify reads an inherited toJSON getter once, also for an object without keys.
let n = 0;
const proto = {}; Object.defineProperty(proto, "toJSON", { get() { n++; return undefined; } });
console.log(JSON.stringify(Object.create(proto)), n); n = 0;
console.log(JSON.stringify([Object.create(proto)]), n); n = 0;
console.log(JSON.stringify({ a: Object.create(proto) }), n); n = 0;
const full = Object.create(proto); full.x = 1;
console.log(JSON.stringify(full), n); n = 0;
console.log(JSON.stringify(Object.create(proto), null, 2), n); n = 0;
console.log(JSON.stringify(Object.create(proto), (k, v) => v), n); n = 0;
console.log(JSON.stringify(Object.create(proto), ["a"]), n); n = 0;
class C { get toJSON() { n++; return undefined; } }
console.log(JSON.stringify(new C()), n); n = 0;
console.log(JSON.stringify([new C()]), n); n = 0;
const p2 = {}; Object.defineProperty(p2, "toJSON", { get() { n++; return () => "J" + n; } });
console.log(JSON.stringify(Object.create(p2)), n); n = 0;
const own: any = { get toJSON() { n++; return undefined; } };
console.log(JSON.stringify(own), n); n = 0;
