// `.call` / `.apply` sites under allocation: the receiver, the value read
// and every argument stay live across a collection in the arguments and in
// the callee.
function mk(i: number) { return { k: i, pad: [i, i + 1, i + 2], s: "s" + i }; }
function body(this: any, a: any, b: any) { const t = [this.k, a.pad.length, b.s]; return t[0] + t[1] + b.s.length; }
const holder: any = { f: body };
let acc = 0;
for (let i = 0; i < 200000; i++) {
  acc += body.call(mk(i), mk(i + 1), mk(i + 2));
  acc += body.apply(mk(i), [mk(i), mk(i + 3)]);
  acc += holder.f.call(mk(i), mk(i), { s: "abc" + (i & 7) });
  if ((i & 1023) === 0) holder.f = function (this: any, a: any, b: any) { return body.call(this, a, b) + 1; };
  else if ((i & 1023) === 512) holder.f = body;
}
console.log(acc);
const bound = body.bind(mk(5));
let s = 0;
for (let i = 0; i < 100000; i++) s += bound.call(mk(i), mk(i), mk(i)) + bound.apply(null, [mk(i), mk(i)]);
console.log(s);
const strs: string[] = [];
for (let i = 0; i < 50000; i++) Array.prototype.push.call(strs, "x" + i, ("y" + i).repeat(2));
console.log(strs.length, strs[99999]);
