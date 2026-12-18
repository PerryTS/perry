// R-DEL-HOLE: a named delete of a key the layout does not hold (added by a
// computed store) is the HARD mark.
function mk(i: number): any { return { a: i, b: i + 1 }; }
function ra(o: any) { return o.a; } function rb(o: any) { return o.b; }
function rz(o: any) { return o.zz; }
const o = mk(1), p = mk(2);
const k = ["zz", "yy"][process.argv.length % 2 === 0 ? 0 : 0];
o[k] = 5; o.late = 6;
console.log(ra(o), rb(o), rz(o), o.late, Object.keys(o).join(","));
delete o.zz;
console.log(ra(o), rb(o), rz(o), o.late, Object.keys(o).join(","));
o[k] = 8; delete o.a; delete o.zz; o.zz = 9;
console.log(ra(o), rb(o), rz(o), o.late, JSON.stringify(o), JSON.stringify(p), rz(p));
