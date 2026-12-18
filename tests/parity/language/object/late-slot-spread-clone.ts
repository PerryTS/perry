// R-LATE-SLOTS: an object born through a spread literal `{ ...src }` or
// through structuredClone(src) is a plain object, not its source's family:
// late-key stores and reads on it and on the source stay apart.
const src: any = { id: 1, tag: "t" };
if (process.argv.length > 0) src.late = "L";
const sp: any = { ...src };
sp.more = 2;
sp.late = "S";
const sc: any = structuredClone(src);
sc.more = 3;
sc.other = [4];
function rd(o: any) { return [o.id, o.tag, o.late, o.more, o.other ? o.other[0] : "-", Object.keys(o).join(",")].join("|"); }
console.log(rd(src));
console.log(rd(sp));
console.log(rd(sc));
function mk(i: number): any { const o: any = { n: i }; if (i % 3 === 0) o.x = i; return o; }
let t = 0;
for (let i = 0; i < 300; i++) {
  const o = mk(i);
  const c: any = { ...o };
  const d: any = structuredClone(o);
  c.y = i; d.x = (d.x | 0) + 1; d.z = 1;
  o.y = 2;
  t += c.n + c.y + (c.x | 0) + d.x + d.z + (d.y | 0) + o.y;
}
console.log(t);
