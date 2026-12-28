// The bindings of a loop over a `Map` or a `Set` have the types that its
// annotation names. Nothing checks a store into the collection, and a value
// behind the annotation may iterate otherwise, so each use looks at the value.
type Row = number[];
const note = (name: string, f: () => unknown): void => {
  try { console.log(name, f()); } catch (error) { console.log(name, (error as Error).name); }
};
const item: any = { valueOf: () => 7, toString: () => "text", length: "long", trim: () => "own", getTime: () => "time" };
const table: any = { text: "by text", a: "by a", 7: "by 7", undefined: "none" };
const values: any[] = ["a", item, 7, undefined, null, NaN, [1, 2], () => "called"];

function strings(s: Set<string>): void {
  for (const v of s) {
    note("length", () => v.length); note("trim", () => v.trim()); note("key", () => table[v]);
    note("same", () => [v === "a", v == "text", v < "b"].join()); note("join", () => v + "!");
  }
}
function numbers(m: Map<number, number>): void {
  let sum: any = 0;
  for (const [k, v] of m) { note("add", () => k + v); note("mul", () => k * 2); note("less", () => k < v); sum += v; }
  for (const k of m.keys()) note("keys", () => k + 1);
  for (const v of m.values()) note("values", () => v + 1);
  console.log(String(sum));
}
strings(new Set(values));
numbers(new Map(values.filter((v) => typeof v !== "function").map((v) => [v, v])));

// The iterator of another value brings items that are not of the named type.
const other = (items: any[]): any => ({ [Symbol.iterator]: () => items[Symbol.iterator](), entries: () => items, values: () => items, keys: () => items });
function rows(s: Set<Row>): void {
  for (const row of s) {
    note("read", () => row[0]);
    note("store", () => { row[0] = 5; return row[0]; });
    note("alias", () => { const same = row; same[1] = 6; return JSON.stringify(same); });
    note("default", () => { const same = row ?? [1]; same[0] = 8; return JSON.stringify(same); });
  }
}
rows(new Set<Row>([[1, 2], []]));
rows(other([{ 0: "zero" }, "text", 7, undefined, new Map([[0, 1]])]));
function calls(m: Map<string, () => unknown>): void { for (const [k, f] of m) note("call", () => k + String(f())); }
calls(new Map([["a", () => 1]]));
calls(other([["b", 7], ["c"], [], "de"]));
function dates(m: Map<string, Date>): void { for (const [k, d] of m.entries()) note("date", () => k + d.getTime()); }
dates(new Map([["a", new Date(5)]]));
dates(other([["b", item], ["c", 7], ["d"]]));

class Shelf { books: string[] = ["a"]; size = 1; }
function shelves(s: Set<Shelf>): void {
  for (const shelf of s.values()) {
    note("field", () => shelf.size + 1);
    note("books", () => { const books = shelf.books; books[0] = "b"; return JSON.stringify(books); });
  }
}
shelves(new Set([new Shelf()]));
shelves(other([{ size: "x", books: { 1: 2 } }, 7, null]));
