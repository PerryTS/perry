// R-DEL-HOLE: a computed-key delete. An unknown key is the HARD mark; a key
// the program text fixes is the named delete where the solve sees it.
function mk(i: number): any { return { a: i, b: i + 1, c: i + 2 }; }
function mk2(i: number): any { return { x: i, y: i + 1, z: i + 2 }; }
function ra(o: any) { return o.a; } function rb(o: any) { return o.b; } function rc(o: any) { return o.c; }
function ry(o: any) { return o.y; } function rz(o: any) { return o.z; }
const names = ["c", "a", "nope"];
const o = mk(1), p = mk(5);
for (let i = 0; i < names.length; i++) {
  const k = names[(i + process.argv.length) % names.length];
  delete o[k];
  console.log(k, ra(o), rb(o), rc(o), Object.keys(o).join(","));
}
o.a = 3; o.c = 4;
console.log(ra(o), rb(o), rc(o), JSON.stringify(o), JSON.stringify(p), ra(p) + rb(p) + rc(p));
const u = mk2(1), w = mk2(7);
const K = "y";
delete u[K]; delete u["x"];
console.log(ry(u), rz(u), u.x, JSON.stringify(u), ry(w), rz(w), JSON.stringify(w));
u.y = 5;
console.log(ry(u), rz(u), Object.keys(u).join(","));
