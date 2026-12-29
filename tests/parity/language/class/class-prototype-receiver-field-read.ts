class C { x = 3; y = 4; m(): number { return 1; } }
function rd(o: C): number { return o.x + o.y; }
let s = 0; for (let i = 0; i < 10; i++) s += rd(new C());
console.log("inst", s);
const p: any = C.prototype;
console.log("never", rd(p));
p.y = 9;
console.log("y-added", rd(p));
p.x = 8;
console.log("xy-added", rd(p));
