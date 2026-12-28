class C { x = 3; f(): number { return this.x + 1; } }
const p = C.prototype;
console.log(p.f(), p.x, (p as any).x === undefined);
function run(o: C): number { return o.x; }
console.log(run(C.prototype));
console.log(run(new C()));
