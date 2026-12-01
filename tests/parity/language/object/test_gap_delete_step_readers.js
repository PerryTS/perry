// F9 F11 F17: readers across user code that deletes a sibling, for-in during delete
const out = [];
function fi(mk, act) {
  const o = mk(); const seen = [];
  for (const k in o) { seen.push(k + "=" + o[k]); act(o, k); }
  return seen.join(",") + " / " + JSON.stringify(o);
}
const mk = () => ({ a: 1, b: 2, c: 3, d: 4 });
for (let i = 0; i < 3; i++) {
  out.push(fi(mk, (o, k) => { if (k === "a") delete o.c; }));
  out.push(fi(mk, (o, k) => { if (k === "c") delete o.a; }));
  out.push(fi(mk, (o, k) => { if (k === "b") delete o.b; }));
  out.push(fi(mk, (o, k) => { if (k === "a") { delete o.b; o.b = 9; } }));
  out.push(fi(mk, (o, k) => { if (k === "b") delete o.d; }));
}
// Object.assign: a target setter deletes from the source
for (let i = 0; i < 3; i++) {
  const src = { a: 1, b: 2, c: 3, d: 4 };
  const log = [];
  const tgt = { set a(v) { log.push("a" + v); delete src.b; }, set c(v) { log.push("c" + v); delete src.a; } };
  Object.assign(tgt, src);
  out.push(log.join(","), JSON.stringify(src), Object.keys(tgt).join(","), String(tgt.d), String(tgt.b));
}
// getter on the source deletes a later sibling
for (let i = 0; i < 2; i++) {
  const src = { a: 1, get b() { delete this.c; return 2; }, c: 3, d: 4 };
  const r = Object.assign({}, src); out.push(JSON.stringify(r));
  const src2 = { a: 1, get b() { delete this.c; return 2; }, c: 3, d: 4 };
  const sp = { ...src2 }; out.push(JSON.stringify(sp));
  const src3 = { a: 1, get b() { delete this.a; return 2; }, c: 3, d: 4 };
  out.push(Object.entries(src3).map(e => e.join(":")).join(","));
}
// JSON.stringify: replacer and toJSON delete siblings
for (let i = 0; i < 3; i++) {
  const o = { a: 1, b: 2, c: 3, d: 4 };
  out.push(JSON.stringify(o, function (k, v) { if (k === "a") delete this.c; return v; }));
  const o2 = { a: 1, b: { toJSON() { delete o2.c; delete o2.a; return "B"; } }, c: 3, d: 4 };
  out.push(JSON.stringify(o2));
  const o3 = { a: 1, b: 2, c: 3, d: 4 };
  out.push(JSON.stringify(o3, function (k, v) { if (k === "b") delete this.a; return v; }, 1));
  const o4 = { a: 1, b: 2, c: 3, d: 4 }; delete o4.b;
  out.push(JSON.stringify({ ...o4 }), JSON.stringify(Object.assign({}, o4)), JSON.stringify(structuredClone(o4)));
}
// spread / keys / in / hasOwn after delete, many iterations
let acc = 0;
for (let i = 0; i < 500; i++) {
  const o = { a: i, b: 1, c: 2, d: 3 }; delete o.a;
  const s = { ...o }; acc += s.b + s.c + s.d + Object.keys(o).length + ("a" in o ? 100 : 0) + (Object.hasOwn(o, "d") ? 1 : 0);
  for (const k in o) acc += o[k];
}
out.push(acc);
// computed delete then named delete on the same object
const cd = { a: 1, b: 2, c: 3, d: 4 }; const key = "a";
delete cd[key]; delete cd.c; out.push(JSON.stringify(cd), Object.keys(cd).join(","));
cd.a = 5; delete cd.b; out.push(JSON.stringify(cd));
console.log(out.join("\n"));
