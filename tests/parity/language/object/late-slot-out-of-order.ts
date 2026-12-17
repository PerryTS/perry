// R-LATE-SLOTS: the keys' first stores in the source (pred, then a, then b)
// run in another order (b, a, pred) on some objects: key order everywhere.
function bump(o: any) { o.pred = (o.pred | 0) + 1; }
function setA(o: any) { o.a = "A"; }
function setB(o: any) { o.b = [1, 2]; }
const objs: any[] = [];
for (let i = 0; i < 4; i++) objs.push({ id: i, kind: "k" + i });
setB(objs[0]); setA(objs[0]); bump(objs[0]);
setA(objs[1]); bump(objs[1]); setB(objs[1]);
bump(objs[2]); setA(objs[2]); setB(objs[2]);
setB(objs[3]); bump(objs[3]);
for (const o of objs) {
  const ks: string[] = [];
  for (const k in o) ks.push(k);
  console.log(Object.keys(o).join(","), ks.join(","), JSON.stringify(o), JSON.stringify({ ...o }),
    Object.entries(o).length, o.a, o.b, o.pred, "a" in o);
}
let t = 0;
for (let r = 0; r < 500; r++) for (const o of objs) t += o.pred + (o.b ? o.b[1] : 0) + (o.a ? 1 : 0);
console.log(t);
