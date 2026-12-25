// A destructuring initializer runs only when the value is `undefined`
// (IteratorBindingInitialization / IteratorDestructuringAssignmentEvaluation,
// KeyedDestructuringAssignmentEvaluation): NaN, -NaN, 0, "", null and false
// keep their value, in declarations, parameters and assignments alike.

const nan = 0 / 0;
const fromStr = Number("x");
const vals: any[] = [NaN, nan, -NaN, fromStr, Math.sqrt(-1), 0, -0, "", null, false, undefined];

// Declarations.
for (const v of vals) {
  const [a = 5] = [v];
  const { x = 5 } = { x: v };
  console.log("decl", String(v), String(a), String(x));
}

// Parameters and parameter patterns.
function f(p = 5) { return p; }
function g({ z = 4 }: any, [w = 6]: any) { return [z, w]; }
for (const v of vals) console.log("param", String(v), String(f(v)), String(g({ z: v }, [v])));

// Array destructuring assignment.
let b: any, c: any, d: any, e: any, h: any;
for (const v of vals) {
  [b = 5] = [v];
  [c, d = 7] = [1, v];
  [, , e = 9] = [0, 0, v];
  console.log("assign arr", String(v), String(b), String(c), String(d), String(e));
}
const arr: any[] = [NaN, 1];
let g1: any, h1: any;
[g1 = 7, , h1 = 9] = arr;
console.log("assign mixed", g1, h1);

// Object destructuring assignment: shorthand and key: target forms.
for (const v of vals) {
  ({ c = 5 } = { c: v });
  ({ k: h = 6 } = { k: v });
  console.log("assign obj", String(v), String(c), String(h));
}

// for-of heads: declaration and assignment patterns.
for (const [k = 3] of [[NaN], [], [undefined], [0]]) console.log("forof decl", k);
let m: any;
for ([m = 3] of [[NaN], [], [undefined], [nan]]) console.log("forof assign", m);
let n: any;
for ({ n = 4 } of [{ n: NaN }, {}, { n: undefined }] as any[]) console.log("forof obj assign", n);
for (const { q = 2 } of [{ q: NaN }, {}] as any[]) console.log("forof obj decl", q);

// Missing values do take the default: past the end, holes, empty iterables,
// typed arrays, strings, generators, arguments.
let p1: any, p2: any, p3: any, p4: any, p5: any, p6: any, p7: any;
[p1, p2 = "end"] = [1];
// eslint-disable-next-line no-sparse-arrays
[, p3 = "hole"] = [1, , 3];
[p4 = "empty"] = [];
[p5 = "ta"] = new Float64Array(0);
const [t0 = 1, t1 = 2] = new Float64Array([NaN]);
[p6 = "str"] = "";
function* gen() { yield NaN; }
[p7 = "gen"] = gen();
console.log("missing", p1, p2, p3, p4, p5, String(t0), t1, p6, String(p7));
function args(..._r: any[]) { let a0: any, a1: any; [a0 = "a0", a1 = "a1"] = arguments as any; return [a0, a1]; }
console.log("arguments", String(args(NaN)), String(args()));
const ta = new Float64Array([NaN, 1]);
let ta0: any, ta2: any;
[ta0 = "d", , ta2 = "oob"] = ta;
console.log("typed", String(ta0), ta2);

// The default expression runs only when it is taken.
let calls = 0;
const dflt = () => { calls++; return 1; };
let r1: any, r2: any;
[r1 = dflt()] = [NaN];
({ r2 = dflt() } = { r2: NaN });
console.log("default calls", String(r1), String(r2), calls);

// Catch parameter, for-in and for-await declaration patterns.
try { throw [NaN, undefined]; } catch ([ca = 1, cb = 2]) { console.log("catch arr", String(ca), cb); }
try { throw { cm: NaN }; } catch ({ cm = 3, cn = 4 }: any) { console.log("catch obj", String(cm), cn); }
for (const [fa = "x", fb = "y"] in { a: 1 }) console.log("forin", fa, fb);
async function aw() {
  for await (const [wa = 5, wb = 6] of [[NaN], [nan, undefined]]) console.log("forawait", String(wa), wb);
  let za: any;
  for await ([za = 7] of [[NaN], []]) console.log("forawait assign", String(za));
}
aw();

// Destructuring assignment used as an expression.
let ex: any, ey: any, ez: any, ew: any;
const e1 = ([ex = 5] = [undefined]);
const e2 = ([ey = 5] = [NaN]);
const e3 = ({ ez = 6 } = { ez: undefined });
const e4 = ({ k: ew = 7 } = { k: NaN });
console.log("expr", e1.length, ex, String(ey), e2.length, ez, String(ew), typeof e3, typeof e4);
let s1: any, s2: any;
console.log("expr nested", String([s1 = 1, [s2 = 2]] = [NaN, [undefined]]), String(s1), s2);
let srcCalls = 0;
const src = () => { srcCalls++; return { u: 1, v: undefined }; };
let su: any, sv: any;
const e5 = ({ u: su, v: sv = "dv" } = src());
console.log("expr source once", su, sv, srcCalls, e5.u);

// Reads past the end, of holes and of missing arguments are `undefined`
// (never a NaN), whatever the element kind; a default sees the same value.
const nums: number[] = [1, 2];
const ints = new Int32Array(2);
const f64 = new Float64Array([1.5]);
// eslint-disable-next-line no-sparse-arrays
const holey: number[] = [1, , 3] as number[];
const str = "ab";
let oi = 5;
function missing(a?: number, b?: number) { return [a === undefined, b === undefined, arguments[3] === undefined]; }
for (let k = 0; k < 2; k++) {
  const reads = [nums[oi], ints[oi], f64[oi], holey[1], str[oi], nums[-1], f64[-1]];
  console.log("oob", reads.map((r) => r === undefined && typeof r).join(","), String(missing(1)));
  const [o1 = "d1"] = [nums[oi]];
  let o2: any;
  [o2 = "d2"] = [f64[oi]];
  console.log("oob default", o1, o2);
  oi++;
}
