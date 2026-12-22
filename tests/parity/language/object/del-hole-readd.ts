// R-DEL-HOLE: delete, re-add through a store site, delete again; a late key
// deleted before its first store; a key deleted twice.
function mk(i: number): any { return { a: i, b: i * 2, c: i * 3 }; }
function setB(o: any, v: number) { o.b = v; }
function setL(o: any, v: number) { o.late = v; }
function getB(o: any) { return o.b; }
function getL(o: any) { return o.late; }
function show(tag: string, o: any) { console.log(tag, getB(o), getL(o), o.a, o.c, Object.keys(o).join(","), JSON.stringify(o)); }
const o = mk(1), p = mk(2), q = mk(3);
console.log(delete q.late, delete q.late);
show("q0", q);
setL(q, 33); show("q1", q);
delete o.b; show("o1", o);
setB(o, 7); show("o2", o);
delete o.b; show("o3", o);
console.log(delete o.b, delete o.nope);
setB(o, 8); setL(o, 9); show("o4", o);
delete o.late; delete o.a; show("o5", o);
setL(o, 10); o.a = 11; show("o6", o);
show("p", p);
let s = 0;
for (let i = 0; i < 200; i++) { if (i % 3 === 0) delete p.b; else setB(p, i); s += (getB(p) ?? -1) + p.a + p.c; }
console.log(s, JSON.stringify(p));
