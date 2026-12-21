// R-LATE-SLOTS: the `{}` target of `Object.assign({}, src)` is its literal's
// family object (its late keys are the keys the copy stores), also beside a
// literal of the same shape that takes a named store.
function f(s: string) { const h = Object.assign({}, { a: s }); return h.a; }
function g(s: string) { const t: any = {}; t.a = s; const h = Object.assign({}, { a: s }); return [t.a, h.a]; }
function h(n: number) {
  const o: any = Object.assign({}, { p: n }, { q: "q" + n });
  o.r = n + 1;
  return [o.p, o.q, o.r, Object.keys(o).join(",")];
}
console.log(f("x" + process.argv.length), g("y" + process.argv.length).join("|"));
let t = 0;
for (let i = 0; i < 300; i++) { const r = h(i); t += (r[0] as number) + (r[2] as number) + (r[1] as string).length; }
console.log(t, h(7).join("|"));
