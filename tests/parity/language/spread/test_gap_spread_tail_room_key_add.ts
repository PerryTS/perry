// A spread copy with later literal keys (`{...g, extra}`) and a plain copy
// (`{...g}` or `Object.assign({}, g)`) to which the same key is added later
// must both read that key back, by name, through JSON.stringify, Object.values
// and for-in. The copies share the source's layout, so the key-add the first
// one makes must describe the second one too.

function show(label: string, o: any): void {
  const values = Object.values(o).map((v) => String(v)).join(",");
  const forIn: string[] = [];
  for (const k in o) forIn.push(k + "=" + String(o[k]));
  console.log(label, JSON.stringify(o), values, forIn.join(" "));
}

// Inline source: every key in the object's own slots.
const g: any = { first: 0 };
g.alpha = 1;
const s: any = { ...g, extra: true };
show("tail", s);
const v: any = { ...g };
v.extra = 7;
show("added", v);
console.log("read", v.extra, v["ex" + "tra"]);
const a: any = Object.assign({}, g);
a.extra = "x";
show("assign", a);

// Two later keys, then two adds on a plain copy.
const t2: any = { ...g, extra: 1, more: 2 };
show("tail2", t2);
const v2: any = { ...g };
v2.extra = 3;
v2.more = 4;
show("added2", v2);

// A source whose last key lives past its inline slots.
const o: any = {};
o.x = 1;
o.y = 2;
o.z = 3;
const r: any = { ...o, a: 4, b: 5 };
show("spilled-tail", r);
const q: any = { ...o };
q.a = 6;
q.b = 7;
show("spilled-added", q);

// A larger source, as in the original report.
const big: any = { first: 0 };
big.alpha = 1; big.beta = 2; big.gamma = 3; big.delta = 4; big.eps = 5;
big.zeta = 6; big.eta = 7; big.theta = 8; big.iota = 9; big.kappa = 10;
show("big-tail", { ...big, extra: true });
show("big-tail2", { ...big, extra: true, more: 1 });
const bv: any = { ...big };
bv.extra = true;
show("big-added", bv);
show("big-prefixed", { a0: 0, ...big, extra: true });
