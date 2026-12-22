// R-DEL-HOLE, FAM-SLOT: a literal with function values is born on its family.
// Its first proven site is a field read (not a call), then a birth key is
// deleted and re-added; every read stays at the key's fixed slot.
function mk(n: number): any { return { a: n, b: n + 1, f: function () { return 1; } }; }
function mk2(n: number): any { return { a: n, b: n + 2, g() { return 2; } }; }
function rb(o: any) { return o.b; }
function ra(o: any) { return o.a; }
const v = mk(10), w = mk2(20), x = mk(30);
console.log(rb(v), rb(w), ra(v), ra(w));
delete v.a; delete w.a;
console.log(rb(v), rb(w), ra(v), ra(w), Object.keys(v).join(","), Object.keys(w).join(","), "a" in v);
v.a = 7; w.a = 8;
console.log(rb(v), rb(w), ra(v), ra(w), Object.keys(v).join(","), Object.keys(w).join(","), rb(x), ra(x));
let s = 0; for (let i = 0; i < 50; i++) s += rb(v) + ra(v) + rb(w) + ra(w) + rb(x);
console.log(s, typeof v.f, typeof w.g);
