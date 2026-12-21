// late accessor name, reads and stores before it, subclass, own field, assignment in a constructor
class AA { ax = 1; }
class CC { cx = 3; }
const out: any[] = [];
const show = (x: any) => (typeof x === "object" && x !== null ? "CC" + x.cx : String(x));
class P { get a(): any { return new AA(); } m() { return 1; } }
class T1 { own = 1; c: any = 10; }
class T2 { own = 2; constructor(v: any) { (this as any).c = v; } rd() { return (this as any).c; } wr(v: any) { (this as any).c = v; } }
class S2 extends T2 { sub = 5; rds() { return (this as any).c; } }
class S3 extends T2 { c: any = 30; }
function rd(o: any): any { return o.c; }
function wr(o: any, v: any) { o.c = v; }
function tour(tag: string, o: any) {
  out.push(tag + " " + show(rd(o))); wr(o, 77); out.push(tag + " " + show(rd(o)));
  if (o.rd) { out.push(tag + ".rd " + show(o.rd())); o.wr(78); out.push(tag + ".rd " + show(o.rd())); }
  if (o.rds) out.push(tag + ".rds " + show(o.rds()));
}
const old: any[] = [new T1(), new T2(20), new S2(21), new S3(22)];
old.forEach((o, i) => tour("old" + i, o));
function l3() { Object.defineProperty(P.prototype, "c", { get() { return new CC(); }, set(v: any) { out.push("set " + v); }, enumerable: true, configurable: true }); }
function l2() { return l3; }
function l1() { return l2; }
l1()()();
const ds: any = Object.getOwnPropertyDescriptors(P.prototype);
for (const k in ds) { if (ds[k].get !== undefined) { Object.defineProperty(T1.prototype, k, ds[k]); Object.defineProperty(T2.prototype, k, ds[k]); } }
old.forEach((o, i) => tour("after" + i, o));
[new T1(), new T2(20), new S2(21), new S3(22)].forEach((o, i) => tour("new" + i, o));
console.log(out.join("\n"));
