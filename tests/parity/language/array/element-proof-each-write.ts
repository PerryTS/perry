// Each way to store an object into a `string[]` that was made from a literal in the
// same function. The element is no string afterwards: `+` uses its `valueOf`, and
// a Map keeps the object as the key.
const item: any = { valueOf: () => "v", toString: () => "text" };
type Wide = (string | object)[];
function wide(list: Wide, at: number): void { list[at] = item; }
const show = (name: string, element: unknown, chain: string, map: Map<any, number>): void => {
  console.log(name, typeof element, chain, map.size, map.get(item), map.get("text"));
};

function push(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  (a as Wide).push(item);
  map.set(a[3], 1);
  show("push", a[3], "[" + a[3] + "]", map);
}
push();

function unshift(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  (a as Wide).unshift(item);
  map.set(a[0], 1);
  show("unshift", a[0], "[" + a[0] + "]", map);
}
unshift();

function splice(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  (a as Wide).splice(1, 1, item);
  map.set(a[1], 1);
  show("splice", a[1], "[" + a[1] + "]", map);
}
splice();

function fill(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  (a as Wide).fill(item, 1);
  map.set(a[1], 1);
  show("fill", a[1], "[" + a[1] + "]", map);
}
fill();

function copyWithin(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  wide(a, 2); a.copyWithin(0, 2);
  map.set(a[0], 1);
  show("copyWithin", a[0], "[" + a[0] + "]", map);
}
copyWithin();

function reverse(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  wide(a, 0); a.reverse();
  map.set(a[2], 1);
  show("reverse", a[2], "[" + a[2] + "]", map);
}
reverse();

function sort(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  wide(a, 1); a.sort((x) => (typeof x === "object" ? -1 : 1));
  map.set(a[0], 1);
  show("sort", a[0], "[" + a[0] + "]", map);
}
sort();

function pattern(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  [, (a as Wide)[1]] = [0, item];
  map.set(a[1], 1);
  show("pattern", a[1], "[" + a[1] + "]", map);
}
pattern();

function objectPattern(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  ({ x: (a as Wide)[1] } = { x: item });
  map.set(a[1], 1);
  show("objectPattern", a[1], "[" + a[1] + "]", map);
}
objectPattern();

function forOf(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  for ((a as Wide)[1] of [item]) break;
  map.set(a[1], 1);
  show("forOf", a[1], "[" + a[1] + "]", map);
}
forOf();

function assign(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  Object.assign(a, { 1: item });
  map.set(a[1], 1);
  show("assign", a[1], "[" + a[1] + "]", map);
}
assign();

function defineProperty(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  Object.defineProperty(a, 1, { get: () => item });
  map.set(a[1], 1);
  show("defineProperty", a[1], "[" + a[1] + "]", map);
}
defineProperty();

function reflect(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  Reflect.set(a, 1, item);
  map.set(a[1], 1);
  show("reflect", a[1], "[" + a[1] + "]", map);
}
reflect();

function callback(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  a.forEach((_, i, self) => { if (i === 1) (self as Wide)[i] = item; });
  map.set(a[1], 1);
  show("callback", a[1], "[" + a[1] + "]", map);
}
callback();

function closure(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  const put = (): void => { (a as Wide)[1] = item; }; put();
  map.set(a[1], 1);
  show("closure", a[1], "[" + a[1] + "]", map);
}
closure();

function holder(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  const holder = { a }; (holder.a as Wide)[1] = item;
  map.set(a[1], 1);
  show("holder", a[1], "[" + a[1] + "]", map);
}
holder();

function alias(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  const other: Wide = a; other[1] = item;
  map.set(a[1], 1);
  show("alias", a[1], "[" + a[1] + "]", map);
}
alias();

function argument(): void {
  const a: string[] = ["a", "b", "c"];
  const map = new Map<string, number>([["text", 0]]);
  wide(a, 1);
  map.set(a[1], 1);
  show("argument", a[1], "[" + a[1] + "]", map);
}
argument();

function numbers(): void {
  const a: number[] = [1, 2, 3];
  (a as (number | object)[]).splice(1, 1, item);
  console.log("numbers", typeof a[1], a[1] * 2, a[1] + 1, a[0] + 1);
}
numbers();

class Point { x = 1; sum(): number { return this.x; } }
function objects(): void {
  const points: Point[] = [new Point(), new Point()];
  (points as any[])[1] = { x: "other", sum: () => "own" };
  console.log("objects", points[1].x, points[1].sum(), points[0].sum());
}
objects();

function nested(): void {
  const rows: string[][] = [["a"], ["b"]];
  (rows as any[])[1] = item;
  (rows[0] as any[])[0] = item;
  console.log("nested", typeof rows[1], typeof rows[0][0], "[" + rows[0][0] + "]" + rows[1]);
}
nested();
