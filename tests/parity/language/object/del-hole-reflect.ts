// R-DEL-HOLE: Reflect.deleteProperty with a named key, on a plain literal
// and on one with late keys.
function mk(i: number): any { return { a: i, b: i + 1, c: i + 2 }; }
function ra(o: any) { return o.a; } function rb(o: any) { return o.b; } function rc(o: any) { return o.c; }
function rl(o: any) { return o.late; }
const o = mk(1), p = mk(2);
p.late = 9;
console.log(Reflect.deleteProperty(o, "b"), ra(o), rb(o), rc(o), JSON.stringify(o));
console.log(Reflect.deleteProperty(p, "a"), Reflect.deleteProperty(p, "late"), ra(p), rb(p), rc(p), rl(p), JSON.stringify(p));
console.log(Reflect.deleteProperty(o, "zz"), Reflect.has(o, "b"), Reflect.ownKeys(o).join(","), Reflect.ownKeys(p).join(","));
p.late = 10; o.b = 5;
console.log(ra(o), rb(o), rc(o), rl(p), JSON.stringify(o), JSON.stringify(p));
