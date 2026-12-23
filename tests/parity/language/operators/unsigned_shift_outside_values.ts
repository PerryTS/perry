// A variable assigned only by `>>> 0` inside a function can still hold another
// value first: a parameter the caller's argument, a captured variable the
// enclosing function's value.
const n = Number("-1");
const next = () => n;

function dflt(v = n >>> 0) { return v; }
const arrow = (v = n >>> 0) => v;
class K {
  s: any;
  constructor(v: any = n >>> 0) { this.s = v; }
  m(v = n >>> 0) { return v; }
  static t(v = n >>> 0) { return v; }
}
async function later(v = n >>> 0) { await null; return v; }
function* gen(v = n >>> 0) { yield v; }
function shifted(v = n >>> 1) { return v; }
function called(v = next() >>> 0) { return v; }
function pair(x: number, v = x >>> 0, w = v + 1) { return [v, w]; }
function sum(v = n >>> 0) { let s = 0; for (let i = 0; i < 2; i++) s += v; return s; }
console.log("default", dflt(), dflt(undefined), dflt(5), dflt(null as any), dflt("s" as any));
console.log("arrow", arrow(), arrow(undefined), arrow(1.5));
console.log("class", new K().s, new K(3).s, new K().m(), new K().m(7), K.t(), K.t(-2));
console.log("generator", gen().next().value, gen(4).next().value);
console.log("shift by one", shifted(), shifted(9));
console.log("call", called(), called(9));
console.log("pair", pair(-1), pair(-1, 2), pair(-1, 2, 3));
console.log("sum", sum(), sum(2));

function whenNull(v: any) { const empty = v === null; v = n >>> 0; return empty; }
function whenNullish(v: any) { v ??= n >>> 0; return v; }
function big(v: any, take: boolean) { if (take) v = n >>> 0; return typeof (v | v); }
function text(v: any, take: boolean) { if (take) v = n >>> 0; return v + 1; }
console.log("null", whenNull(null), whenNull(1), whenNullish(undefined), whenNullish("x"));
console.log("bigint", big(5n, false), big(5n, true), text("a", false), text("a", true));

function lazy() {
  let seed: any;
  return () => { const first = seed === undefined; if (first) seed = n >>> 0; return [first, seed]; };
}
const draw = lazy();
console.log("captured", draw(), draw());
function reset() {
  let seed: any = n >>> 0;
  const clear = () => { seed = undefined; };
  clear();
  return [seed === undefined, typeof seed];
}
console.log("reset", reset());

// Uses of a value `>>> 0` made here.
async function uses(x: number) {
  const v = x >>> 0;
  let w = x >>> 0;
  const read = () => [v, w];
  await null;
  console.log("after await", v, w, v + 1, v * 2, v - 1);
  w = (w ^ 5) >>> 0;
  console.log("closure", read(), "text " + v + ` ${w}`);
  console.log("compare", v > -1, v < -1, v === x, v === 4294967295, w > v, v / 2, v % 7, -v, v | 0);
  console.log("other", String(v), v.toString(16), [v][0], JSON.stringify({ v }), Math.max(v, 1), v === undefined);
}
later().then(async (a) => {
  console.log("async", a, await later(3), await later(undefined));
  await uses(-1);
  await uses(7);
});
export {};
