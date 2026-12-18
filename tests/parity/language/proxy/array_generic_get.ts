const p = new Proxy([1, , 3], {
  has(t, k) { console.log("has", String(k)); return Reflect.has(t, k); },
  get(t, k, r) { console.log("get", String(k)); return Reflect.get(t, k, r); },
});
console.log(Array.prototype.join.call(p, "-"));
console.log(Array.prototype.toString.call(p));
console.log(Array.prototype.at.call(p, -1));
console.log(Array.prototype.includes.call(p, undefined));
console.log(Array.prototype.indexOf.call(p, 3));

const changing = new Proxy({
  length: 2,
  0: { toString() { console.log("element"); return "a"; } },
  1: "b",
}, {
  has() { throw new Error("unexpected HasProperty"); },
  get(t, k, r) { console.log("get", String(k)); return Reflect.get(t, k, r); },
});
const sep = { toString() { console.log("separator"); return "+"; } };
console.log(Array.prototype.join.call(changing, sep as any));
