// Regression tests: Object enumeration + expando properties on Map/Set receivers.
const m: any = new Map([["a", 1]]);
m.foo = 42;
console.log("get:", m.foo);
console.log("keys:", JSON.stringify(Object.keys(m)));
console.log("hasOwn:", m.hasOwnProperty("foo"), Object.hasOwn(m, "foo"));
console.log("data intact:", m.get("a"), m.size);
const ks: string[] = []; for (const k in m) ks.push(k);
console.log("forin:", JSON.stringify(ks));
const s: any = new Set([7]);
s.tag = "x";
console.log("set expando:", s.tag, s.size, s.has(7), JSON.stringify(Object.keys(s)));
