class C { x = 3; get(): number { return this.x * 2 + 1; } }
function run(o: C): number { return o.get(); }
let s = 0; for (let i = 0; i < 10; i++) s += run(new C());
console.log("inst", s);
const p: any = C.prototype;
console.log("proto-never-added", run(p), Object.keys(p).join(","));
p.x = 5;
console.log("proto-added", run(p), Object.keys(p).join(","));
