// A closure body is emitted once for all specializations of a generic
// function. A capture it writes is the creating frame's own binding.
function count<T>(xs: T[], ok: (x: T) => boolean): number { let n = 0; xs.forEach((x) => { if (ok(x)) n++; }); return n; }
console.log("count", count<number>([1, 2, 3, 4], (x) => x > 1), count<string>(["a", "b"], (x) => x === "a"));
console.log("count inferred", count([5, 6, 7], (x) => x > 5), count(["a", "b"], (x) => x !== ""));

function last<T>(xs: T[], init: any): any { let v: any = init; xs.forEach((x) => { v = x; }); return v; }
console.log("last", last<number>([1, 2, 3], 0) + 1, last<string>(["a", "b"], 0) + 1, last<boolean>([true], 0), last<number>([], 7) + 1);

function lastT<T>(xs: T[]): T | undefined { let v: T | undefined; xs.forEach((x) => { v = x; }); return v; }
console.log("lastT", lastT<number>([1, 2, 3]), lastT<string>(["a", "b"]), lastT<number>([]));

function index<T>(xs: T[], want: T): number { let at = -1; xs.forEach((x, i) => { if (x === want) at = i; }); return at; }
const arr = [10, 20, 30, 40];
console.log("index", arr[index<number>(arr, 30)], arr[index<string>(["p", "q"], "q")], index<string>([], "z"));

// The closure in a closure; only the inner one writes.
function nested<T>(xs: T[][]): number { let n = 0; xs.forEach((row) => { row.forEach(() => { n += 2; }); }); return n; }
console.log("nested", nested<number>([[1, 2], [3]]), nested<string>([["a"], []]));
function nestedLast<T>(xs: T[][]): any { let v: any = 0; let rows = 0; xs.forEach((row) => { rows++; row.forEach((x) => { v = x; }); }); return [rows, v]; }
console.log("nestedLast", nestedLast<number>([[1, 2], [3]]), nestedLast<string>([["a"], ["b"]]));
// A local of the closure, written in the closure inside it.
function own<T>(xs: T[][]): string { let out = ""; xs.forEach((row) => { let k = 0; row.forEach(() => { k++; }); out += k + ";"; }); return out; }
console.log("own", own<number>([[1, 2], [3]]), own<string>([["a"], []]));

class Acc<T> {
  seen = 0;
  run(xs: T[]): any { let v: any = 0; let n = 0; xs.forEach((x) => { v = x; n++; this.seen++; }); return [n, v]; }
  map<U>(xs: T[], f: (x: T) => U): any { let v: any = 0; xs.forEach((x) => { v = f(x); }); return v; }
  static tally<V>(xs: V[]): number { let n = 0; xs.forEach(() => { n++; }); return n; }
  get size(): number { let n = 0; [1, 2, 3].forEach((x) => { n += x; }); return n + this.seen; }
}
const an = new Acc<number>(), as = new Acc<string>();
console.log("class", an.run([1, 2]), as.run(["a", "b", "c"]), an.seen, as.seen, an.size, as.size);
console.log("generic method", an.map<string>([1, 2], (x) => "s" + x) + 1, as.map<number>(["a"], (x) => x.length) + 1);
console.log("static", Acc.tally<number>([1, 2]), Acc.tally<string>(["a"]));
class Holder<T> { total: number; constructor(xs: T[]) { let n = 0; xs.forEach(() => { n++; }); this.total = n; } }
console.log("ctor", new Holder<number>([1, 2, 3]).total, new Holder<string>(["a"]).total);

function dflt<T = number>(xs: T[]): number { let n = 0; xs.forEach(() => { n++; }); return n; }
console.log("default type", dflt([1, 2]), dflt<string>(["a"]), dflt<{ a: number }>([{ a: 1 }]));

function outer<T>(xs: T[]): number { let n = 0; xs.forEach(() => { n += count<T>(xs, () => true); }); return n; }
console.log("generic from generic", outer<number>([1, 2, 3]), outer<string>(["a", "b"]));

function rec<T>(xs: T[], d: number): number { let n = 0; xs.forEach(() => { n++; if (d > 0) n += rec<T>(xs, d - 1); }); return n; }
console.log("recursion", rec<number>([1, 2], 2), rec<string>(["a"], 3));

function args<T>(a: T, b?: T): number { let n = 0; const k = arguments.length; [1, 2].forEach(() => { n += k; }); return n; }
console.log("arguments", args<number>(1, 2), args<string>("a"));

// Parameters and destructured bindings written in the closure.
function param<T>(xs: T[], n: number): number { xs.forEach(() => { n++; }); return n; }
console.log("param", param<number>([1, 2], 10), param<string>(["a"], 20));
function paramAny<T>(xs: T[], v: any): any { xs.forEach((x) => { v = x; }); return v; }
console.log("paramAny", paramAny<number>([1, 2], "s") + 1, paramAny<string>(["a"], 1) + 1);
function paramDefault<T>(xs: T[], n: number = 5): number { xs.forEach(() => { n++; }); return n; }
console.log("paramDefault", paramDefault<number>([1, 2]), paramDefault<string>(["a"], 1));
function destr<T>(xs: T[], { n, m = 3 }: { n: number; m?: number }): number { xs.forEach(() => { n++; m += 2; }); return n * 100 + m; }
console.log("destructured", destr<number>([1, 2], { n: 1 }), destr<string>(["a"], { n: 2, m: 4 }));
function destrLet<T>(xs: T[]): any { let [a, b] = [0, "x"] as [any, any]; xs.forEach((x) => { b = a; a = x; }); return [a, b]; }
console.log("destructured let", destrLet<number>([1, 2]), destrLet<string>(["a"]));

// The write runs in one specialization only.
function one<T>(xs: T[], go: boolean): number { let n = 0; const f = () => { n = 41; }; if (go) f(); return n + 1; }
console.log("one", one<number>([1], true), one<string>(["a"], false));
function oneKind<T>(x: T): any { let v: any = 1; const f = () => { if (typeof x === "string") v = x; }; f(); return v; }
console.log("oneKind", oneKind<string>("s") + 1, oneKind<number>(5) + 1);

// The frame writes, the closure reads.
function reader<T>(a: T, b: T): any { let v: any = a; const get = () => v; const first = get(); v = b; return [first, get()]; }
console.log("reader", reader<number>(1, 2), reader<string>("a", "b"));
function readerInt<T>(xs: T[], a: any): any { let k = a; const get = () => k; k = xs.length + 1; const r = get(); k = a; return [r, get()]; }
console.log("readerInt", readerInt<number>([1, 2], 3), readerInt<string>(["a"], "txt"));
// Both write.
function both<T>(xs: T[]): number { let n = 1; const f = () => { n *= 2; }; for (const _ of xs) { f(); n += 1; } return n; }
console.log("both", both<number>([1, 2, 3]), both<string>(["a"]));

// The closure outlives its frame.
function counter<T>(start: T): { inc: () => number; get: () => any } { let n = 0; let v: any = start; return { inc: () => { v = n; return ++n; }, get: () => v }; }
const c1 = counter<string>("s"), c2 = counter<number>(9);
console.log("counter", c1.get(), c1.inc(), c1.inc(), c1.get(), c2.get(), c2.inc(), c2.get());

// int32 and beyond it, -0, and a use that only needs ToInt32.
function bits<T>(xs: T[], w: number): number { let h = 0; xs.forEach((_, i) => { h = (h * 31 + i + w) | 0; }); return h; }
console.log("bits", bits<number>([1, 2, 3], 7), bits<string>(["a", "b"], 1000000));
function big<T>(xs: T[], step: number): number { let s = 0; xs.forEach(() => { s += step; }); return s; }
console.log("big", big<number>([1, 2, 3], 1), big<string>(["a", "b", "c"], 2147483647));
function zero<T>(xs: T[], z: number): number { let s = 0; xs.forEach(() => { s = z; }); return 1 / s; }
console.log("zero", zero<number>([1], 1), zero<string>(["a"], -0));
function toint<T>(xs: T[], v: any): number { let s: any; xs.forEach(() => { s = v; }); return s | 0; }
console.log("toint", toint<number>([1], 5), toint<string>(["a"], undefined), toint<boolean>([], 1));
function narrow<T>(xs: T[]): string { let v: any = 1; const f = () => { v = xs[0]; }; if (typeof v === "number") { f(); return typeof v; } return "no"; }
console.log("narrow", narrow<number>([1]), narrow<string>(["a"]));
function append<T>(xs: T[]): string { let s = ""; xs.forEach((x) => { s += x; }); const t = s; s += "!"; return t + s; }
console.log("append", append<number>([1, 2]), append<string>(["a", "b"]));
function appendT<T>(xs: T[], init: any): any { let s: any = init; xs.forEach((x) => { s = s + x; }); const t = s; s = s + (1 as any); return [t, s]; }
console.log("appendT", appendT<number>([1, 2], 0), appendT<string>(["a", "b"], ""));
function objs<T>(xs: T[]): number { let o: any = { a: 1 }; xs.forEach((x) => { o = { a: x, b: 2 }; }); return o.a + 1; }
console.log("objs", objs<number>([4]), objs<string>(["q"]), objs<string>([]));
function arrs<T>(xs: T[]): number { let a: T[] = []; xs.forEach((x) => { a = a.concat([x, x]); }); return a.length; }
console.log("arrs", arrs<number>([1, 2]), arrs<string>(["q"]));
function fns<T>(xs: T[]): any { let f: any = () => "init"; xs.forEach((x) => { f = () => x; }); return f(); }
console.log("fns", fns<number>([1, 2]), fns<string>(["q"]), fns<boolean>([]));
function vars<T>(xs: T[]): any { xs.forEach((x) => { v = x; }); var v: any; return v; }
console.log("vars", vars<number>([1, 2]), vars<string>(["q"]), vars<boolean>([]));
function loops<T>(xs: T[]): string { let out = ""; const fs: (() => number)[] = []; for (let i = 0; i < xs.length; i++) { let k = i; fs.push(() => { k += 10; return k + i; }); } for (const f of fs) out += f() + "," + f() + ";"; return out; }
console.log("loops", loops<number>([1, 2]), loops<string>(["q"]));
function thrown<T>(xs: T[]): any { let v: any = 0; try { xs.forEach((x) => { v = x; throw new Error("e"); }); } catch { return v; } return "none"; }
console.log("thrown", thrown<number>([1, 2]), thrown<string>(["q"]), thrown<string>([]));
function fexpr<T>(xs: T[]): number { let n = 0; xs.forEach(function (x) { n++; }); function add() { n += 100; } add(); return n; }
console.log("function expression", fexpr<number>([1, 2]), fexpr<string>(["q"]));
function logical<T>(xs: T[]): any { let v: any = null; let w: any = 0; xs.forEach((x) => { v ??= x; w ||= x; [w] = [w]; }); return [v, w]; }
console.log("logical", logical<number>([1, 2]), logical<string>(["q", "r"]));
