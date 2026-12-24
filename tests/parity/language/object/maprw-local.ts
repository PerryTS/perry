// @ts-nocheck
// MAPRW: a module-level Map binding read by name: set/get/clear on the builtin.
const m = new Map();
const keys = ["a", "b", 1, -0, NaN, true, null, undefined];
const obj = { k: 1 };
for (let i = 0; i < 40; i++) {
  m.set(keys[i % keys.length], i);
  m.set(obj, i * 2);
}
const r = m.set("z", 9);
console.log(r === m, m.size);
for (const k of keys) console.log(String(k), m.get(k));
console.log(m.get(0), m.get(obj), m.get("missing"), m.get({ k: 1 }));
m.set("c", 1).set("d", 2).set("c", 3);
console.log(m.get("c"), m.get("d"), m.size);
function readModule(k) { return m.get(k); }
function writeModule(k, v) { return m.set(k, v); }
console.log(writeModule("w", 5) === m, readModule("w"));
function local() {
  const l = new Map();
  let s = 0;
  for (let i = 0; i < 100; i++) { l.set("k" + (i & 7), i); s += l.get("k" + (i * 3 & 7)) | 0; }
  return s + ":" + l.size;
}
console.log(local());
console.log(m.clear(), m.size, m.get("c"));
m.set("after", 1);
console.log(m.get("after"), [...m.keys()].join(","));
