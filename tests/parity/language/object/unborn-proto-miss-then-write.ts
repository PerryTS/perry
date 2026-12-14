// R-UNBORN-PROTO-MISS: a miss answered from the unborn %Object.prototype%
// is not remembered: a later write on a program-owned prototype in the
// chain is seen by the same read. (Object.prototype itself is add-locked in
// a compiled program, DEC 250, so the written link here is the program's.)
const base: any = {};
const o: any = Object.create(base);
const before = o.allowNegative;
base.allowNegative = true;
const after = o.allowNegative;
delete base.allowNegative;
const gone = o.allowNegative;
class K { m() { return 1; } }
const k: any = new K();
const kb = k.allowNegative;
(K.prototype as any).allowNegative = "k";
const ka = k.allowNegative;
const own: any = { x: 1 };
const ob = own.allowNegative;
own.allowNegative = 2;
console.log(before, after, gone, kb, ka, ob, own.allowNegative);
