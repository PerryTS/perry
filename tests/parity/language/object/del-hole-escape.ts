// R-DEL-HOLE: an object shared with code the solve does not follow, then a
// delete (by that code and by the program).
function mk(i: number): any { return { a: i, b: i + 1, c: i + 2 }; }
function ra(o: any) { return o.a; } function rb(o: any) { return o.b; } function rc(o: any) { return o.c; }
const o = mk(1), p = mk(2), q = mk(3);
const key = "slot" + process.argv.length;
(globalThis as any)[key] = o;
const fn = new Function("k", "n", "delete globalThis[k][n]; return Object.keys(globalThis[k]).join(',');");
console.log(fn(key, "b"), ra(o), rb(o), rc(o));
delete o.a;
console.log(ra(o), rb(o), rc(o), JSON.stringify(o));
const copy = JSON.parse(JSON.stringify(p));
delete copy.b; delete p.c;
console.log(ra(p), rb(p), rc(p), JSON.stringify(p), JSON.stringify(copy), ra(copy), rc(copy));
[q].forEach((x: any) => { delete x.a; });
console.log(ra(q), rb(q), rc(q), JSON.stringify(q));
