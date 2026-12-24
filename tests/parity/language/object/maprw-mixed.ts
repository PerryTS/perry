// @ts-nocheck
// MAPRW: one binding holds a Map or an ordinary object with get/set: each runs its own method.
const fake = { store: {}, get(k) { return "fake:" + this.store[k]; }, set(k, v) { this.store[k] = v; return "fake-set"; } };
let r = new Map();
const out = [];
for (let i = 0; i < 6; i++) {
  if (i === 3) r = fake;
  out.push(String(r.set("k", i)), r.get("k"));
}
console.log(out.join(" "));
const arr = [new Map(), { get() { return 7; }, set() { return 8; } }, new WeakMap()];
const wk = {};
for (const x of arr) {
  const key = x instanceof WeakMap ? wk : "k";
  const s = x.set(key, 1);
  console.log(s === x, String(x.get(key)));
}
// A site whose receivers are only WeakMaps: the member is native, the receiver is no Map.
const wm = new WeakMap();
const wkeys = [{}, {}, {}];
for (let i = 0; i < 6; i++) { wm.set(wkeys[i % 3], i); }
console.log(wm.get(wkeys[0]), wm.get(wkeys[2]), wm.get({}), wm.set(wkeys[1], 9) === wm);
// Sites whose receivers are another realm-born kind with the same method name and arity.
const st = new Set([1, 2, 3]);
st.clear();
st.add(4);
console.log(st.size, st.has(4), st.has(1));
const fa = new Float64Array(4);
fa.set([7, 8], 1);
console.log(fa.join(","), fa.set([9], 3), fa[3]);
