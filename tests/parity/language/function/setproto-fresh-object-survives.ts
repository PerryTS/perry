// A prototype given with Object.setPrototypeOf that nothing else holds, and the own keys
// of a value, live as long as the value: functions above all, whose link and keys lie
// beside them. A function used to fall back to Function.prototype after
// enough allocation.
const N: number = 5;
const ROUNDS: number = Number(process.env.ROUNDS || "1000");
const env: any = process.env;
const kinds: Record<string, (i: number) => any> = {
  fn: (i) => { function F() { return i; } return F; },
  arrow: (i) => () => i,
  asyncfn: (i) => async function A() { return i; },
  gen: (i) => function* G() { yield i; },
  asyncgen: (i) => async function* G() { yield i; },
  bound: (i) => (function (this: any) { return i; }).bind(null),
  method: (i) => ({ m() { return i; } }).m,
  klass: (i) => { class K { v() { return i; } } return K; },
  object: (i) => ({ i }),
  array: (i) => [i, i + 1],
  error: (i) => new Error("e" + i),
  map: (i) => new Map([[i, i]]),
  promise: (i) => Promise.resolve(i),
  uint8: (i) => new Uint8Array(4),
  buffer: (i) => Buffer.from("b" + i),
  date: (i) => new Date(i),
  proxy: (i) => new Proxy({ i }, {}),
  proxyfn: (i) => new Proxy(function () { return i; }, {}),
};
const only: string = env.KIND || "";
const names = Object.keys(kinds).filter((k) => !only || only.split(",").includes(k));
const cells: Record<string, any[]> = {};
const notes: Record<string, string> = {};
function make(name: string, mode: number, i: number): any {
  const x = kinds[name](i);
  if (mode === 0) Object.setPrototypeOf(x, { tag: i });
  else if (mode === 1) { x["k" + name + i] = { v: i }; x["z" + i] = i; }
  else if (mode === 2) { x["p" + i] = i; Object.setPrototypeOf(x, { tag: i }); x["q" + i] = { v: i }; }
  else { Object.setPrototypeOf(x, { tag: -1 }); Object.setPrototypeOf(x, Object.setPrototypeOf({ mid: i }, { tag: i })); }
  return x;
}
for (const name of names) {
  for (let mode = 0; mode < 4; mode++) {
    const list: any[] = [];
    try { for (let i = 0; i < N; i++) list.push(make(name, mode, i)); }
    catch (e: any) { notes[name + mode] = "throws " + (e && e.name); }
    cells[name + mode] = list;
  }
}
let keep: any[] = [];
function churn(n: number) { for (let i = 0; i < n; i++) { keep.push(new Array(4000).fill(i + 0.5)); if (keep.length > 300) keep = []; } }
churn(ROUNDS);
// Late changes of old cells, then again work for the collector.
for (const name of ["fn", "arrow", "bound", "klass", "array", "map", "error", "object"]) {
  if (!cells[name + 0]) continue;
  const list = cells[name + 0];
  for (let i = 0; i < list.length; i++) { Object.setPrototypeOf(list[i], { tag: i, late: 1 }); list[i]["l" + i] = i; }
}
churn(ROUNDS);
let total = 0;
for (const name of names) {
  const bad: number[] = [0, 0, 0, 0];
  for (let mode = 0; mode < 4; mode++) {
    const list = cells[name + mode];
    for (let i = 0; i < list.length; i++) {
      const x = list[i];
      let ok = true;
      if (mode !== 1) { const p: any = Object.getPrototypeOf(x); ok = x.tag === i && p !== null && (mode === 3 ? p.mid === i : p.tag === i); }
      if (mode === 1) ok = x["k" + name + i] && x["k" + name + i].v === i && x["z" + i] === i && Object.keys(x).includes("z" + i);
      if (mode === 2) ok = ok && x["p" + i] === i && x["q" + i].v === i && Object.keys(x).includes("q" + i);
      if (!ok) bad[mode]++;
    }
    total += bad[mode];
    if (notes[name + mode]) console.log(name, "mode", mode, notes[name + mode]);
  }
  console.log(name, "lost", bad.join(" "));
}
console.log("total", total);

// Functions of the program, deleted and frozen keys, relinks.
function top1() {} function top2() { return 1; } const arrowTop = () => 2; async function topA() {} function* topG() {}
const tops: any[] = [top1, top2, arrowTop, topA, topG, parseInt, Math.max, Array.prototype.map, Promise.resolve];
tops.forEach((f, i) => { Object.setPrototypeOf(f, { tag: i }); });
const mkFn = (i: number): any => { function F() { return i; } return F; };
const del: any[] = [], app: any[] = [], nul: any[] = [], back: any[] = [], sym: any[] = [], frz: any[] = [], acc: any[] = [];
const S = Symbol("s");
for (let i = 0; i < 5; i++) {
  const d = mkFn(i); d.a = 1; d.b = { v: i }; d.c = 3; Object.setPrototypeOf(d, { tag: i }); delete d.a; d.e = i; delete d.c; del.push(d);
  const a = mkFn(i); Object.setPrototypeOf(a, { tag: i }); for (let k = 0; k < 12; k++) a["k" + i + "_" + k] = { v: k }; app.push(a);
  const n = mkFn(i); Object.setPrototypeOf(n, null); nul.push(n);
  const b = mkFn(i); Object.setPrototypeOf(b, { tag: i }); Object.setPrototypeOf(b, Function.prototype); back.push(b);
  const s = mkFn(i); Object.setPrototypeOf(s, { tag: i }); s[S] = { v: i }; sym.push(s);
  const f = mkFn(i); f.x = i; Object.setPrototypeOf(f, { tag: i }); Object.freeze(f); frz.push(f);
  const g = mkFn(i); Object.setPrototypeOf(g, { tag: i }); Object.defineProperty(g, "q", { get() { return i; }, configurable: true }); acc.push(g);
}
function check(w: string) {
  const c = (l: any[], f: (x: any, i: number) => boolean) => l.filter((x, i) => { try { return !f(x, i); } catch { return true; } }).length;
  console.log(w, "tops", c(tops, (x, i) => x.tag === i), "del", c(del, (x, i) => x.tag === i && x.b.v === i && x.e === i && Object.keys(x).join() === "b,e"),
    "app", c(app, (x, i) => x.tag === i && Object.keys(x).length === 12 && x["k" + i + "_11"].v === 11), "nul", c(nul, (x) => Object.getPrototypeOf(x) === null),
    "back", c(back, (x) => Object.getPrototypeOf(x) === Function.prototype && typeof x.call === "function"), "sym", c(sym, (x, i) => x.tag === i && x[S].v === i),
    "frz", c(frz, (x, i) => x.tag === i && x.x === i && Object.isFrozen(x)), "acc", c(acc, (x, i) => x.tag === i && x.q === i),
    "intrinsic", Object.prototype.toString.call(Object.getPrototypeOf(async function () {})), Object.prototype.toString.call(Object.getPrototypeOf(function* () {})));
}
const R = ROUNDS;
check("0"); churn(R); check("1");
for (let i = 0; i < 5; i++) { app[i]["late" + i] = i; delete app[i]["late" + i]; Object.setPrototypeOf(app[i], { tag: i, n: 1 }); }
tops.forEach((f, i) => { f["own" + i] = i; Object.setPrototypeOf(f, { tag: i }); });
churn(R); check("2");
