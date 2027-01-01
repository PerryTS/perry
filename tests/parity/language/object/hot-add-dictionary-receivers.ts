// Dictionary receivers reach a primed key-add site: every add must land.
function add(o: any, v: number) { o.k = v; }
let s = 0;
for (let i = 0; i < 2000; i++) { const o: any = { a: 1, b: 2 }; add(o, i); s += o.k; }
const ds: any[] = [];
for (let i = 0; i < 50; i++) {
  const d: any = { a: 1, b: 2 };
  for (let j = 0; j < 40; j++) d["x" + j] = j;
  for (let j = 0; j < 40; j += 2) delete d["x" + j];
  delete d.a;
  add(d, i);
  ds.push(d);
}
let t = 0; for (const d of ds) t += d.k + d.x39;
const d0 = ds[0];
console.log(s, t, Object.keys(d0).slice(0, 3).join(","), Object.keys(d0).slice(-2).join(","), JSON.stringify(ds[1]).length);
