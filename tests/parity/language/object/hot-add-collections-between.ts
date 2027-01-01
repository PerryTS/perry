// Every key-add's RHS allocates, so collections (moving minors, and fulls)
// land between the adds of one construction.
function F(this: any, i: number) {
  this.a = [i, i + 1, i + 2];
  this.b = { v: i, w: new Array(64).fill(i) };
  this.c = "s" + i;
  this.d = new Array(200).fill(i).map((x: number) => ({ x }));
  this.e = i;
}
const keep: any[] = [];
let s = 0;
for (let i = 0; i < 20000; i++) {
  const o = new (F as any)(i);
  if (i % 50 === 0) keep.push(o);
  s += o.a[2] + o.b.w[63] + o.d[199].x + o.e + o.c.length;
}
let t = 0; for (const o of keep) t += o.a[0] + o.b.v + o.d[5].x + Number(o.c.slice(1)) + o.e;
console.log(s, t, Object.keys(keep[3]).join(","));
