// Iterating an ordinary array reads its elements where they are; an array
// whose iteration is not the built-in one, and every other iterable, goes
// through its own iterator, also when it changes after the first use.
class Sub extends Array<any> {
  *[Symbol.iterator](): any { yield { v: "sub" }; }
}
const show = (x: any) => (x === undefined ? "undefined" : String(x?.v ?? x));
const loop = (v: any) => { const o: string[] = []; for (const x of v) o.push(show(x)); return o.join(); };
const spread = (v: any) => [...v].map(show).join();
const from = (v: any) => Array.from(v, show).join();
const args = (v: any) => ((...r: any[]) => r.map(show).join())(...v);
const first = (v: any) => { const [a, b = "dflt", ...r] = v; return [show(a), show(b), r.length].join(); };

const own: any = [{ v: "el" }];
own[Symbol.iterator] = function* () { yield { v: "own" }; };
const defined: any = [{ v: "el" }];
Object.defineProperty(defined, Symbol.iterator, { value: function* () { yield { v: "defined" }; } });
const chained: any = [{ v: "el" }];
Object.setPrototypeOf(chained, { *[Symbol.iterator]() { yield { v: "chained" }; } });
const sub: any = new Sub();
sub.push({ v: "el" });
const sources: [string, any][] = [
  ["literal", [{ v: 1 }, { v: 2 }, { v: 3 }]],
  ["hole", [, { v: "h" }]],
  ["empty", []],
  ["own", own],
  ["defined", defined],
  ["chained", chained],
  ["subclass", sub],
  ["proxy", new Proxy([{ v: "px" }], {})],
  ["arguments", (function (..._r: any[]) { return arguments; })({ v: "arg" }, 4)],
  ["typed", new Uint8Array([7, 8])],
  ["string", "ab"],
  ["set", new Set([{ v: "s" }])],
  ["map", new Map([["k", { v: "m" }]])],
];
for (const [name, v] of sources) {
  console.log(name, "|", loop(v), "|", spread(v), "|", from(v), "|", args(v), "|", first(v));
}

const grow: any[] = [{ v: "x" }];
let n = 0;
for (const x of grow) { if (n++ < 2) grow.push({ v: "y" + n }); console.log(x.v); }
const cut: any[] = [1, 2, 3];
for (const x of cut) { cut.length = 1; console.log(x); }

const late: any[] = [{ v: "before" }];
const change = [(a: any) => { a[Symbol.iterator] = function* () { yield { v: "after" }; }; }];
console.log(loop(late), spread(late), from(late), args(late), first(late));
for (const f of [...change]) f(late);
console.log(loop(late), spread(late), from(late), args(late), first(late));
