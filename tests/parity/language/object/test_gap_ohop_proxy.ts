// A Proxy receiver: the get trap for "hasOwnProperty" and the getOwnPropertyDescriptor trap are observed.
const log = [];
const target = { a: 1 };
const p = new Proxy(target, {
  get(t, k, r) { log.push("get:" + String(k)); return Reflect.get(t, k, r); },
  getOwnPropertyDescriptor(t, k) { log.push("gopd:" + String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
});
const xs = [p, { a: 2 }];
for (const o of xs) console.log(o.hasOwnProperty("a"), o.hasOwnProperty("b"));
console.log(log.join(","));
