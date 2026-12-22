// R-DEL-HOLE: no late keys. Delete the first birth key, read the later ones
// at single-receiver sites; then the last key; re-add both.
function rb(o: any) { return o.b; }
function rc(o: any) { return o.c; }
function ra(o: any) { return o.a; }
function make(i: number): any { return { a: i, b: i + 1, c: i + 2 }; }
const o = make(1), p = make(10);
console.log(ra(o), rb(o), rc(o));
delete o.a;
console.log(ra(o), rb(o), rc(o), Object.keys(o).join(","), "a" in o);
delete o.c;
console.log(ra(o), rb(o), rc(o), Object.keys(o).join(","), JSON.stringify(o));
o.c = 30; o.a = 40;
console.log(ra(o), rb(o), rc(o), Object.keys(o).join(","), JSON.stringify(o), JSON.stringify(p));
let s = 0; for (let i = 0; i < 100; i++) s += rb(o) + rc(o) + ra(o) + rb(p) + rc(p);
console.log(s);
