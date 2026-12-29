// slice and concat of arrays of every kind of element: the elements and the
// holes of each part, and what the copy does when it is changed afterwards.

function text(v: any): string {
  return Object.is(v, -0) ? "-0" : typeof v === "bigint" ? v + "n" : typeof v === "function" ? "function" : Array.isArray(v) ? "[" + show(v) + "]" : typeof v === "object" && v !== null ? JSON.stringify(v) : typeof v === "string" ? JSON.stringify(v) : String(v);
}
function show(a: any): string {
  const parts: string[] = [];
  for (let i = 0; i < a.length; i++) parts.push(i in a ? text(a[i]) : "hole");
  return a.length + ":" + parts.join(",");
}

const o = { n: 1 };
const long = "a string that is longer than the short form";
const kinds: Record<string, () => any[]> = {
  empty: () => [],
  numbers: () => [1.5, -0, NaN, 2 ** 53, -7],
  integers: () => [1, 2, 3, 4, 5],
  pushed: () => { const a: any[] = []; for (let i = 0; i < 6; i++) a.push(i * 0.5); return a; },
  objects: () => [o, { n: 2 }, [3], o],
  strings: () => ["a", long, "", long + "!"],
  words: () => [true, null, undefined, false],
  mixed: () => [1, o, long, null, 2.5, 7n],
  numbersThenText: () => [1, 2, 3, "t", 4, 5],
  textThenNumbers: () => ["t", 1, 2, 3],
  hole: () => [1, , 3],
  holeFirst: () => [, 1, 2],
  holeLast: () => [o, o, ,],
  holeObjects: () => [o, , o, o],
  sized: () => { const a = new Array(6); a[1] = 1; a[2] = 2; a[4] = o; return a; },
  filled: () => new Array(5).fill(0),
  deleted: () => { const a: any[] = [1, 2, 3, 4]; delete a[2]; return a; },
  many: () => Array.from({ length: 40 }, (_, i) => i / 4),
};

const names = Object.keys(kinds);
for (const name of names) {
  const a = kinds[name]();
  const lines: string[] = [];
  for (const [s, e] of [[0, undefined], [1, undefined], [0, 2], [1, 3], [2, 4], [-2, undefined], [3, 1], [-100, 100], [5, 9]] as any[]) lines.push(show(a.slice(s, e)));
  console.log(name, lines.join(" | "));
  console.log(name, "whole", show(a.slice()), show(a.concat()), a.slice() !== a);
}
for (const x of names) for (const y of names) {
  const a = kinds[x](), b = kinds[y]();
  console.log(x, y, show(a.concat(b)));
  console.log(x, y, show(a.concat("one", b, a, 2)), show(a), show(b));
}

// Stores of another kind into the copy; the source stays as it was.
for (const name of names) {
  const a = kinds[name]();
  for (const v of [0.5, "text", o, null] as any[]) {
    const s = a.slice(1), c = a.concat(a);
    s[0] = v; s.push(v, 1); c[c.length] = v; c[1] = v; c.unshift(v);
    console.log(name, "changed", show(s), show(c), show(a));
  }
  const sum = (n: any[]) => { let t: any = 0; for (let i = 0; i < n.length; i++) t += typeof n[i] === "number" ? n[i] : 1; return t; };
  console.log(name, "read", sum(a.slice(1)), sum(a.concat(a)), JSON.stringify(a.slice(0, 3).concat(1)), a.slice().indexOf(2), a.concat(3).includes(undefined), show(a.slice(1).sort()), show(a.slice().reverse()));
}

// The bounds run code that changes the source.
const changes: Record<string, (a: any[]) => void> = {
  shorter: (a) => { a.length = 0; a.push("x"); },
  longer: (a) => { for (let i = 0; i < 100; i++) a.push({ i }); },
  kind: (a) => { a[0] = "first"; a[2] = o; },
  holes: (a) => { delete a[1]; },
  all: (a) => { a.length = 1; a.push(o, o, o, o, o); const kept: any[] = []; for (let i = 0; i < 20000; i++) kept.push([i]); },
};
for (const name of ["numbers", "objects", "strings", "hole"]) for (const [how, change] of Object.entries(changes)) {
  const bound = (a: any[], n: number) => ({ valueOf() { change(a); return n; } }) as any;
  let a = kinds[name](); console.log(name, how, "end", show(a.slice(0, bound(a, 5))), show(a).slice(0, 60));
  a = kinds[name](); console.log(name, how, "start", show(a.slice(bound(a, 1))));
  a = kinds[name](); console.log(name, how, "both", show(a.slice(bound(a, 1), bound(a, 3))));
}

// Values that are no arrays are one element each.
const one: any[] = [() => 1, new Map([[1, 2]]), new Set([1]), new Date(0), /x/, new Uint8Array([1, 2]), Symbol.iterator, 5n, new Error("e"), { length: 2, 0: "a", 1: "b" }, "text", null, undefined];
for (const v of one) { const r = [0.5].concat(v); console.log("one", r.length, r[0], r[1] === v); }
console.log("nested", show([1].concat([[2]] as any, [[3, [4]]] as any)), show(([] as any[]).concat([], [[]], [])));
console.log("nine", show([0].concat(1, [2], 3, [4], 5, [6], 7, [8], 9, [10] as any)));

// Subclasses and constructors of the result.
class List extends Array<any> { get last() { return this[this.length - 1]; } }
const list = List.from([1, 2, o]) as List;
const part = list.slice(1) as List, joined = list.concat([4]) as List;
console.log("subclass", part instanceof List, show(part), text(part.last), joined instanceof List, show(joined), joined.last, show([0].concat(list)));
class Plain extends Array<any> { static get [Symbol.species]() { return Array; } }
const plain = Plain.from([1.5, 2.5]) as Plain;
console.log("species", plain.slice() instanceof Plain, show(plain.slice(1)), show(plain.concat(plain)));

// isConcatSpreadable, also with a getter that changes a later argument.
const spread: any = { length: 2, 0: "a", 1: "c", [Symbol.isConcatSpreadable]: true };
console.log("spreadable", show([1].concat(spread, 2)));
const closed: any = [1, 2]; closed[Symbol.isConcatSpreadable] = false;
console.log("not spreadable", show([0].concat(closed)));
const later: any[] = [1.5, 2.5, 3.5];
const early: any = { length: 1, 0: 9, get [Symbol.isConcatSpreadable]() { later.length = 0; later.push("x"); return true; } };
console.log("changes a later one", show([0.5].concat(early, later)));

// A string that is still being built with += when it goes into a copy: the
// copy keeps the text of that moment.
const pieces = ["x", "a piece that is longer than the short form"];
function build(n: number): string { let s = "start of a longer text "; for (let i = 0; i < n; i++) s += String.fromCharCode(97 + (i % 26)); return s; }
function typedCall(n: number, piece: string, base: string[]): string {
  let s = build(n);
  const single = base.concat(s), inArray = base.concat([s]), part = [s].slice(), both = [s].concat(s, [s]);
  s += piece; s += piece;
  const seen = [show(single), show(inArray), show(part), show(both), s];
  single[single.length - 1] += piece; part[0] += "p"; both[1] += piece; s += "x";
  return [...seen, show(single), show(inArray), show(part), show(both), s].join(" | ");
}
function anyReceiver(n: number, piece: string, base: any): string {
  let s = build(n);
  const single = base.concat(s), inArray = base.concat([s]), list: any = [s], part = list.slice(), part2 = list["slice"](0);
  s += piece; s += piece;
  return [show(single), show(inArray), show(part), show(part2), s].join(" | ");
}
function throughCall(n: number, piece: string, base: any): string {
  let s = build(n);
  const single = Array.prototype.concat.call(base, s), inArray = Array.prototype.concat.call(base, [s]), part = Array.prototype.slice.call([s]);
  const applied = Array.prototype.concat.apply(base, [s, [s]]), like = Array.prototype.concat.call({ length: 0 } as any, s).slice(1);
  s += piece; s += piece;
  return [show(single), show(inArray), show(part), show(applied), show(like), s].join(" | ");
}
function inLoop(piece: string): string {
  let s = "", kept: any[] = [0.5];
  for (let i = 0; i < 40; i++) { s += piece; kept = kept.concat(s); if (i % 8 === 0) kept = kept.slice(0); }
  return kept.map((v) => typeof v === "string" ? v.length : v).join(",") + " " + s.length;
}
for (const n of [0, 1, 40]) for (const piece of pieces) for (const base of [[], ["t"], ["t", long]]) {
  console.log("typed", typedCall(n, piece, base));
  console.log("any", anyReceiver(n, piece, base));
  console.log("call", throughCall(n, piece, base));
}
for (const piece of pieces) console.log("loop", inLoop(piece));
