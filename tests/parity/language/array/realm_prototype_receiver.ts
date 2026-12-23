// A builtin prototype as the receiver of its own method: what the call
// returns, calls back and throws reaches the program.

const pick = process.argv.length > 99 ? 1 : 0;

const fields: any = {};
for (const t of Array.prototype.concat({ k: "z", v: 1 } as any, [{ k: "y", v: 2 }] as any) as any) fields[t.k] = t.v;
console.log("fields", fields.z === undefined, fields.y);

const seen: any = { sum: 0 };
Array.prototype.concat(...([[{ v: 1 }], { v: 2 }] as any)).forEach((t: any) => { seen.got = t; seen.sum += t.v; });
console.log("spread", seen.got ? "got" : "none", typeof seen.got, seen.sum);

class Box {
  got: any = null;
  constructor(xs: any[]) { this.got = Array.prototype.concat(...xs); }
  state() { return this.got === null ? "none" : this.got.length; }
}
console.log("field", new Box([[1], 2]).state());

function total() {
  let s = 0;
  const add = (x: number) => { s += x; };
  for (const x of Array.prototype.concat([1], 2) as any) add(x);
  return () => s;
}
console.log("cell", total()());

const A: any = Array.prototype;
const held: any = { a: null, b: null, c: null, d: null, e: null };
held.a = A.reduce((a: any) => a, { v: 7 });
held.b = A[["concat", "slice"][pick]]([5]);
held.c = A[Symbol.iterator]();
held.d = A.toSpliced(0, 0, 3);
held.e = A.join("-");
console.log("array", held.a === null, held.a.v, held.b === null, held.b[0], held.c === null, held.c.next().done, held.d[0], held.e.length);

const S: any = String.prototype;
const text: any = { a: null, b: null, c: null };
text.a = S.split(",");
text.b = S.concat("a", "b");
text.c = S.trim();
console.log("string", text.a === null, text.a.length, text.b === null, text.b.length, text.c === null, text.c.length);

const other: any = { a: null, b: null, c: null };
other.a = (Number.prototype as any).toFixed(2);
other.b = (Function.prototype as any).bind(null);
other.c = Object.prototype.toString();
console.log("others", other.a === null, other.a.length, other.b === null, other.b(), other.c);

const caught: any = {};
for (const [name, run] of [
  ["date", () => (Date.prototype as any).getTime()],
  ["map", () => (Map.prototype as any).get(1)],
  ["bytes", () => (Uint8Array.prototype as any).fill(1)],
] as any) {
  try { run(); } catch (e: any) { caught[name] = e; }
}
console.log("throws", caught.date.name, caught.map.name, caught.bytes.name);
