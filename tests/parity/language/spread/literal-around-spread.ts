// The keys around a spread, for sources that meet the same literal again and again: known layouts,
// new ones, and objects that share a layout with a plain source but not its properties.
const show = (label: string, o: any): void =>
  console.log(label, Reflect.ownKeys(o).map((k) => String(k) + "=" + String(o[k])).join(" "));
const around = (s: any, i: number): any => ({ a: i, b: "b" + i, ...s, c: i * 2, d: null });
const twice = (s: any, t: any): any => ({ x: 0, ...s, y: 1, ...t, z: [2] });
const copy = (s: any): any => ({ ...s });
const over = (s: any): any => ({ ...s, c: "new", e: undefined });

class Point { c = 1; b = 2; p: number; constructor(p: number) { this.p = p; } m() { return 1; } }
const removed: any = { c: 1, q: 2, r: 3 };
delete removed.q;
const hidden: any = Object.defineProperty({ c: 1, q: 2 }, "q", { enumerable: false });
const accessor = { c: 1, get q() { return "got"; } };
const symbol = Symbol("s");
const sources: any[] = [
  { c: 1, q: 2 }, { q: 2, c: 1 }, { a: 9, b: 8 }, { d: 7 }, {}, new Point(5), removed, hidden, accessor,
  { c: 1, q: 2, [symbol]: 3 }, Object.freeze({ c: 1, q: 2 }), Object.create({ inherited: 1 }), ["p", "q"], "st",
  null, undefined, 7, new Uint8Array([4, 5]), { 1: "one", c: 2 },
  Object.fromEntries(Array.from({ length: 70 }, (_, i) => ["w" + i, i])),
];
for (let round = 0; round < 4; round++) {
  sources.forEach((s, i) => {
    if (round === 0 || round === 3) {
      show("around " + i, around(s, i));
      show("over " + i, over(s));
      show("copy " + i, copy(s));
      show("twice " + i, twice(s, sources[(i + 3) % sources.length]));
    } else {
      around(s, i), over(s), copy(s), twice(s, sources[(i + 3) % sources.length]);
    }
  });
}

// Sources whose layout does not say what the copy holds, after keys of the literal.
for (let i = 0; i < 6; i++) {
  const getter: any = { x: i, get y() { return this.x + 1; } };
  const sources: any[] = [getter, [i, i + 1], "s" + i, new Proxy({ x: i }, {}), null, i];
  for (const source of sources) show("by name " + i, { x: "first", y: "second", ...source, x2: i, y2: { i } });
}

// One layout, with a key that only some of the objects have, and objects built key by key.
class Optional { a = 1; b?: number; c = 3; constructor(i: number) { if (i % 3) this.b = i; } }
for (let i = 0; i < 9; i++) {
  const built: any = {};
  for (let k = 0; k <= i % 4; k++) built["n" + k] = i;
  if (i % 5 === 4) delete built.n0;
  show("optional " + i, { ...new Optional(i), z: i });
  show("built " + i, { first: i, ...built, last: { i } });
}

// The copy is made before the keys after it are evaluated, and those before it first.
const log: string[] = [];
const say = (name: string, value: any): any => (log.push(name), value);
for (let i = 0; i < 4; i++) {
  const source: any = { k: 1, l: 2 };
  const o: any = { first: say("first", 0), ...say("source", source), k: say("k", ++source.l), last: (source.l = 99) };
  if (i > 1) show("order", o);
}
console.log(log.join());
for (let i = 0; i < 4; i++) {
  try {
    show("thrown", { ...{ k: i }, l: (() => { throw new Error("after the copy " + i); })() });
  } catch (e: any) {
    console.log(e.message);
  }
}

// A change of one copy reaches neither the source nor another copy, and later keys keep their order.
const base: any = { k: 1, l: "l" };
const copies = Array.from({ length: 5 }, (_, i) => ({ ...base, m: i }) as any);
copies[1].k = "changed";
copies[2].n = "added";
delete copies[3].k;
copies.forEach((c, i) => show("copy " + i, c));
show("base", base);
console.log(JSON.stringify(copies), Object.isFrozen({ ...Object.freeze({ k: 1 }), l: 2 }));

// Young and old values, with collections while the literal is unfinished.
let kept: any[] = [];
let sum = 0;
for (let i = 0; i < 30000; i++) {
  const o: any = { i, ...(i % 3 ? { text: "t" + i, list: [i] } : { list: [i, i], text: "u" + i }), more: { i }, end: () => i };
  sum += o.list.length + o.more.i + o.end() + o.text.length;
  if (i % 1000 === 0) kept.push(o);
}
console.log(sum, kept.length, kept.map((o) => o.text + o.list + o.more.i + o.end()).join("|").length);
const reduced = Array.from({ length: 200 }, (_, i) => i).reduce((all: any, i) => ({ ...all, ["key" + i]: i, last: i }), {});
console.log(Object.keys(reduced).length, reduced.key7, reduced.last, Object.keys(reduced).slice(0, 4).join());
