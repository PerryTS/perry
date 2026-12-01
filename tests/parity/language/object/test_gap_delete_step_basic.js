// F1 F2 F3 F10 F13 F16: named delete as a shape step
const out = [];
for (let i = 0; i < 3; i++) {
  const t = { a: 1, b: "two", c: 3.5, d: { x: i } };
  out.push(String(delete t.b));
  out.push([t.a, t.b, t.c, t.d.x].join(","), Object.keys(t).join(","), JSON.stringify(t));
  out.push(String("b" in t), String(t.hasOwnProperty("b")), Object.getOwnPropertyNames(t).join(","));
  t.b = 7; out.push(Object.keys(t).join(","), JSON.stringify(t));
  delete t.b; out.push(Object.keys(t).join(","), JSON.stringify(t));
  t.b = 8; out.push(Object.entries(t).map(e => e.join(":")).join(","));
  delete t["c"]; out.push(Object.values(t).map(String).join(","), t.d.x, t.b);
}
const e = { p: 1, q: 2, r: 3 };
delete e.p; out.push(Object.keys(e).join(","), e.q, e.r);
delete e.r; out.push(Object.keys(e).join(","), e.q);
delete e.q; out.push(Object.keys(e).length, JSON.stringify(e));
e.z = 1; e.p = 2; out.push(JSON.stringify(e));
const ord = { b: 1, 2: "x", a: 1 };
delete ord.b; out.push(Object.keys(ord).join(","), JSON.stringify(ord));
out.push(String(delete ord.nothere), Object.keys(ord).join(","));
const big = {}; for (let i = 0; i < 32; i++) big["k" + i] = i;
delete big.k3; out.push(Object.keys(big).length, big.k4, big.k31, big.k3);
const big2 = {}; for (let i = 0; i < 33; i++) big2["k" + i] = i;
delete big2.k3; out.push(Object.keys(big2).length, big2.k4, big2.k32, big2.k3);
const shapes = [];
for (let s = 0; s < 6; s++) { const o = {}; for (let i = 0; i <= s; i++) o["f" + i] = i; o.del = s; o.tail = -s; shapes.push(o); }
for (const o of shapes) { delete o.del; out.push(Object.keys(o).join(",") + "=" + o.tail); }
const lanes = { a: "s", b: 1.5, c: "t", d: 2 };
delete lanes.b; out.push(JSON.stringify(lanes), typeof lanes.c, lanes.d + 1);
const lanes2 = { a: "s", b: 1.5, c: "t", d: 2 };
delete lanes2.a; out.push(JSON.stringify(lanes2), lanes2.b * 2, lanes2.d * 3);
lanes2.a = 4.25; out.push(JSON.stringify(lanes2));
const m = { m() { return this.x + 1; }, x: 1, n() { return "n" + this.x; } };
delete m.x; out.push(m.n(), String(m.m()));
m.x = 5; out.push(m.n(), m.m());
const pj = JSON.parse('{"__proto__":1,"a":2}');
out.push(Object.keys(pj).join(","), String(delete pj.__proto__), Object.keys(pj).join(","), pj.a);
const cnt = { a: 0, b: 0, c: 0 };
for (let i = 0; i < 1000; i++) { const o = { a: i, b: i, c: i, d: i }; delete o.b; cnt.a += o.a; cnt.c += o.c; cnt.b += o.d; }
out.push(JSON.stringify(cnt));
console.log(out.join("\n"));
