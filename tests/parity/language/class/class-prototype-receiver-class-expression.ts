function mk() { return class K { x = 3; g(): number { return this.x + 1; } }; }
const K1 = mk(), K2 = mk();
function run(o: any): number { return o.g(); }
let s = 0; for (let i = 0; i < 8; i++) s += run(new K1()) + run(new K2());
const r = run(K1.prototype), r2 = run(K2.prototype);
console.log(s, r !== r ? "NaN" : r, r2 !== r2 ? "NaN" : r2);
