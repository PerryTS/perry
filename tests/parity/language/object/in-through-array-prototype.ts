// An array on the prototype chain passes the question on to Array.prototype.
(Array.prototype as any).extra = 1;
const names = (o: any) => { const r: string[] = []; for (const k in o) r.push(k); return r.join(); };
const a: any = [1], c = Object.create(a), d = Object.create(c);
console.log(names(a), names(c), names(d), names(Object.create([])));
console.log("extra" in a, "extra" in c, "map" in d, "hasOwnProperty" in d, "none" in d, 0 in d, "length" in d);
const n: any = Object.setPrototypeOf([1], null);
console.log("extra" in n, "extra" in Object.create(n), "map" in n, "length" in n);
const p: any = Object.setPrototypeOf([1], new Proxy({}, { has(_t, k) { return k === "trap"; } }));
console.log("trap" in p, "trap" in Object.create(p), "map" in p);
class A extends Array { own() { return 1; } }
console.log("own" in new A(), "own" in Object.create(new A()), "extra" in new A());
