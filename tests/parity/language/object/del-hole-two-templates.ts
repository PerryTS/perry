// R-DEL-HOLE: one delete site and one read site reached by two templates
// whose keys sit at different slots; an object of each loses the key.
function drop(o: any) { delete o.k; }
function rk(o: any) { return o.k; }
function rt(o: any) { return o.tail; }
function setLate(o: any, v: number) { o.late = v; }
function A(i: number): any { return { k: i, tail: "a" + i }; }
function B(i: number): any { return { pad: 0, k: i * 10, mid: 1, tail: "b" + i }; }
const as = [A(1), A(2), A(3)], bs = [B(1), B(2), B(3)];
setLate(as[0], 100); setLate(bs[1], 200);
drop(as[1]); drop(bs[2]);
for (const o of [...as, ...bs]) console.log(rk(o), rt(o), o.late, Object.keys(o).join(","));
drop(as[0]); as[1].k = 77; bs[2].k = 88; drop(bs[0]);
for (const o of [...as, ...bs]) console.log(rk(o), rt(o), o.late, JSON.stringify(o));
let s = 0;
for (let i = 0; i < 100; i++) for (const o of i & 1 ? as : bs) s += (rk(o) ?? 1) + rt(o).length;
console.log(s);
