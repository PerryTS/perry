// Regression tests: well-known-symbol methods on class *expressions*.
async function* gen() { yield 1; yield 2; }
// anonymous class expression
const A: any = class { [Symbol.asyncIterator]() { return gen(); } };
// SDK-style named class expression assigned to a same-named outer binding,
// delegating to a stored iterator factory (the esbuild-bundle shape).
var oV: any;
oV = class oV {
  iterator: any;
  constructor(it: any) { this.iterator = it; }
  [Symbol.asyncIterator]() { return this.iterator(); }
};
async function* letters() { yield "a"; yield "b"; }
(async () => {
  const got: any[] = [];
  for await (const x of new A()) got.push(x);
  console.log("A:", got.join(","));
  console.log("A dyn:", typeof new A()[Symbol.asyncIterator]);
  const s = new oV(letters);
  const evs: any[] = [];
  for await (const ev of s) evs.push(ev);
  console.log("oV:", evs.join(","));
  const it = new oV(letters)[Symbol.asyncIterator]();
  const first = await it.next();
  console.log("manual:", first.value, first.done);
})();
