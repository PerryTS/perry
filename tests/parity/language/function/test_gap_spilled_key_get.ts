// Data keys stored past an object's inline slots (its spill) read their
// current value through every site, across attribute and kind changes.
function rd(o: any, k: string): any {
  return o[k];
}
const out: string[] = [];
const o: any = {};
for (let i = 0; i < 40; i++) o["k" + i] = i * 3;
let s = 0;
for (let r = 0; r < 200; r++) for (let i = 0; i < 40; i++) s += rd(o, "k" + i);
out.push("sum=" + s);
out.push("k39=" + o.k39 + " k20=" + rd(o, "k20"));
Object.defineProperty(o, "k30", { value: 99, writable: false });
out.push("k30=" + rd(o, "k30") + " k31=" + rd(o, "k31"));
o.k31 = 7;
out.push("k31b=" + rd(o, "k31"));
o.k30 = 5;
out.push("k30b=" + rd(o, "k30"));
Object.defineProperty(o, "k32", { get() { return "acc"; } });
out.push("k32=" + rd(o, "k32") + " k33=" + rd(o, "k33"));
delete o.k34;
out.push("k34=" + rd(o, "k34") + " k35=" + rd(o, "k35") + " has34=" + ("k34" in o));
o.k34 = "back";
out.push("k34b=" + rd(o, "k34"));
// A class: its constructor's prototype and statics.
class Q {
  static a = 1;
  static b = 2;
  m() { return 1; }
}
for (let i = 0; i < 300; i++) if (rd(Q, "prototype").constructor !== Q) out.push("bad");
out.push("Q.proto===" + (rd(Q, "prototype") === Q.prototype) + " a=" + rd(Q, "a") + " b=" + rd(Q, "b"));
(Q as any).b = 9;
out.push("Q.b=" + rd(Q, "b"));
// Many objects of one shape, values differ per object.
const objs: any[] = [];
for (let j = 0; j < 5; j++) {
  const p: any = {};
  for (let i = 0; i < 36; i++) p["p" + i] = j * 100 + i;
  objs.push(p);
}
let t = 0;
for (const p of objs) t += rd(p, "p35") + rd(p, "p30") + rd(p, "p2");
out.push("t=" + t);
// Frozen and sealed spilled objects.
Object.freeze(objs[0]);
out.push("f=" + rd(objs[0], "p35"));
// An accessor stored past the inline slots reads through its getter, hot and
// beside spilled data keys (the index never answers it as data).
const a: any = {};
for (let i = 0; i < 20; i++) a["a" + i] = i;
Object.defineProperty(a, "acc", { get() { return "G"; }, set(v: any) { out.push("set" + v); }, enumerable: true, configurable: true });
for (let i = 20; i < 44; i++) a["a" + i] = i;
let u = 0;
for (let r = 0; r < 300; r++) {
  if (rd(a, "acc") !== "G") out.push("bad-acc");
  u += rd(a, "a43") + rd(a, "a30");
}
a.acc = 1;
out.push("acc=" + rd(a, "acc") + " u=" + u + " keys=" + Object.keys(a).length);
const b: any = { get g() { return "B"; } };
for (let i = 0; i < 40; i++) b["b" + i] = i;
Object.defineProperty(b, "late", { get() { return "L"; }, configurable: true });
for (let r = 0; r < 300; r++) if (rd(b, "g") !== "B" || rd(b, "late") !== "L") out.push("bad-b");
out.push("b=" + rd(b, "g") + rd(b, "late") + rd(b, "b39"));
console.log(out.join("\n"));
