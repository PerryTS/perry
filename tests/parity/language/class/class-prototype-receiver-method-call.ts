class C { x = 3; a(): number { return this.b() + 1; } b(): number { return this.x; } }
function run(o: C): number { return o.a(); }
let s = 0; for (let i = 0; i < 10; i++) s += run(new C());
const p: any = C.prototype;
console.log(s, run(p));
p.b = function () { return 100; };
console.log(run(p), run(new C()));
