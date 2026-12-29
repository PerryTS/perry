class B { x = 3; f(): number { return this.x + 1; } }
class D extends B { y = 5; f(): number { return this.x + this.y; } }
function run(o: B): number { return o.f(); }
let s = 0; for (let i = 0; i < 10; i++) s += run(i & 1 ? new B() : new D());
const dp: any = D.prototype, bp: any = B.prototype;
console.log(s, run(dp), run(bp));
dp.x = 4;
console.log(run(dp), run(bp));
bp.y = 6; bp.x = 1;
console.log(run(dp), run(bp));
