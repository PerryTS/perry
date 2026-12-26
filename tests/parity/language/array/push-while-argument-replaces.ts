// `push` while its argument replaces or grows the array, at every length from
// empty on, so also at the lengths where the push has to grow the array. The
// element goes to the array that the call named, and the variable keeps the
// replacement. Then arrays whose `push` is not the built-in one, and values that
// are Numbers only by annotation, behind a captured variable.
let current: number[] = [];
let first: number[] = [];
function replaceModule(v: number): number { first = current; current = [-1]; return v; }
let bad = 0;
for (let n = 0; n < 70; n++) {
  current = [];
  for (let i = 0; i < n; i++) current.push(i);
  const r = current.push(replaceModule(n));
  if (r !== n + 1 || first.length !== n + 1 || first[n] !== n || current.length !== 1 || current[0] !== -1) bad++;
}
function capturedRebind(): number {
  let list: { v: number }[] = [];
  let old = list;
  const swap = (v: number): { v: number } => { old = list; list = [{ v: -1 }]; return { v }; };
  let wrong = 0;
  for (let n = 0; n < 70; n++) {
    list = [];
    for (let i = 0; i < n; i++) list.push({ v: i });
    const r = list.push(swap(n));
    if (r !== n + 1 || old.length !== n + 1 || old[n].v !== n || list.length !== 1 || list[0].v !== -1) wrong++;
  }
  return wrong;
}
// The argument grows the array without replacing it.
let shared: number[] = [];
function growShared(k: number): number { for (let i = 0; i < k; i++) shared.push(100 + i); return -5; }
let sharedBad = 0;
for (let n = 0; n < 40; n++) {
  shared = [];
  const alias = shared;
  for (let i = 0; i < n; i++) shared.push(i);
  const r = shared.push(growShared(n));
  if (r !== 2 * n + 1 || shared.length !== r || alias.length !== r || alias[2 * n] !== -5) sharedBad++;
}
console.log('grown by the argument', sharedBad);
// Several closures hold one array; each of them grows it.
function twoClosures(): string {
  const list: unknown[] = [];
  const a = (v: unknown): number => list.push(v);
  const b = (v: unknown): number => list.push(v);
  let ok = true;
  for (let i = 0; i < 200; i++) ok = a(i) === 2 * i + 1 && b('s' + i) === 2 * i + 2 && ok;
  return `${ok} ${list.length} ${list[398]} ${list[399]}`;
}
console.log('two closures', twoClosures());
// Subclasses, and arrays with a `push` of their own, behind a captured variable.
class Loud extends Array<number> { push(...v: number[]): number { return super.push(...v.map((x) => x * 10)) + 1000; } }
class Quiet extends Array<number> {}
function through(a: number[]): (v: number) => number { let l = a; return (v) => { if (v < 0) l = []; return l.push(v); }; }
for (const [name, a] of [['override', new Loud()], ['subclass', new Quiet()], ['own', Object.assign([] as number[], { push: (v: number) => v * 2 })]] as [string, number[]][]) {
  const push = through(a);
  const r: number[] = [];
  for (let i = 1; i <= 40; i++) r.push(push(i));
  console.log(name, r[0], r[39], a.length, a[0], a[39]);
}
// A NaN, and values that are Numbers only by annotation, in a numeric array.
const nums: number[] = [];
const addNum = (v: number): number => nums.push(v);
addNum(1.5); addNum(NaN); addNum(-0); addNum('x' as unknown as number); addNum(undefined as unknown as number); addNum(2 ** 31); addNum(5e-324); addNum(4.7e-311);
console.log(nums.length, nums.map((v) => (Object.is(v, -0) ? '-0' : String(v))).join());
console.log('wrong after a replacement:', 'module', bad, 'captured', capturedRebind());
export {};
