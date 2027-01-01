// Code that runs once at the top level: every kind of read, write, call and
// allocation there, each next to the same operation in a loop.
const show = (label: string, ...values: unknown[]) => console.log(label, ...values);
const caught = (run: () => unknown): string => {
  try {
    return String(run());
  } catch (error) {
    return `${(error as Error).name}: ${(error as Error).message}`;
  }
};

const bytes = new Uint8Array(4);
bytes[0] = 7;
bytes[1] = 300;
bytes[2] = -1;
bytes[3] = 1.9;
bytes[9] = 5;
show("bytes", bytes[0], bytes[1], bytes[2], bytes[3], bytes[9], bytes[-1], bytes.length);
const index: any = "2";
show("text index", bytes[index], (bytes as any)["1"], (bytes as any).nothing);
bytes[index] = 8;
show("stored", bytes[2], bytes[0] + bytes[2], (bytes[1] += 250), bytes[1]++, bytes[1]);

const floats = new Float64Array([0.5, -0, NaN]);
show("floats", floats[0] * 2, Object.is(floats[1], -0), floats[2], floats[3], floats.length);
floats[1] = "4" as any;
show("floats", floats[1], floats[1] - floats[0]);
const wide = new BigInt64Array(1);
wide[0] = -5n;
show("wide", wide[0], caught(() => ((wide as any)[0] = 1)));
const clamped = Uint8ClampedArray.of(300, -4, 1.5);
show("clamped", clamped[0], clamped[1], clamped[2]);

const buffer = new ArrayBuffer(8, { maxByteLength: 16 });
const view = new Uint8Array(buffer);
view[7] = 9;
show("resizable", view.length, view[7]);
buffer.resize(4);
show("resizable", view.length, view[7], buffer.byteLength);
buffer.resize(16);
show("resizable", view.length, view[7], view[15]);

const list: any[] = [1, , "three"];
show("list", list.length, list[0], list[1], list[2], list[3], 1 in list);
list.length = 1;
list[2] = 4;
show("list", list.length, list.indexOf(4), list.map((x) => x).length);

class Point {
  static made = 0;
  x: number;
  #y: number;
  constructor(x: number, y: number) {
    this.x = x;
    this.#y = y;
    Point.made++;
  }
  get y(): number {
    return this.#y;
  }
  plus(other: Point): Point {
    return new Point(this.x + other.x, this.#y + other.#y);
  }
}
class Named extends Point {
  name = "n";
  plus(other: Point): Point {
    return super.plus(other).plus(other);
  }
}
const point = new Point(1, 2);
const named = new Named(3, 4);
const sum = named.plus(point);
show("points", sum.x, sum.y, sum instanceof Named, sum.constructor.name, named.name, Point.made);
const own = { plus: (a: number) => a + 1, length: 12, get size() { return this.length; } };
show("own", own.plus(1), own.length, own.size, (own as any).missing, (own as any).missing?.deep);
show("absent", caught(() => (own as any).missing.deep), caught(() => (own as any).missing()));
const nothing: any = undefined;
show("nothing", caught(() => nothing.length), caught(() => nothing.run()));
const odd: any = new Proxy([1, 2], { get: (target, key, receiver) => (key === "length" ? 40 : Reflect.get(target, key, receiver)) });
show("proxy", odd.length, odd[1], "text".length, ("text" as any)[1], ((n: number) => n).length, (5 as any).length);

// An accessor that became a data property, after a delete.
const turned: any = { first: 1, get value() { return 1; } };
delete turned.first;
Object.defineProperty(turned, "value", { value: 42 });
show("turned", turned.value, turned.first);
const callable: any = { first: 1, get run() { return () => "got"; }, length: 2 };
delete callable.first;
show("callable", callable.run(), callable.length);
Object.defineProperty(callable, "run", { value: (n: number) => n + 1 });
Object.defineProperty(callable, "length", { get: () => 5 });
show("callable", callable.run(1), callable.length);

// Builtin receivers with a member or a prototype of their own.
for (const make of [() => new Map([[1, 2]]), () => [1, 2], () => new Date(5), () => /a/g, () => Promise.resolve(1)]) {
  show("made", Object.prototype.toString.call(make()));
}
const ownGet: any = new Map([[1, 2]]);
ownGet.get = (key: number) => `own ${key}`;
show("own get", ownGet.get(1), ownGet.has(1));
const relinked: any = [3, 1];
Object.setPrototypeOf(relinked, { indexOf: () => "relinked", __proto__: Array.prototype });
show("relinked", relinked.indexOf(1), relinked.includes(1), relinked.length);
const patched: any = Promise.resolve(1);
patched.then = function (...args: unknown[]) {
  return `${this === patched} ${args.length}`;
};
show("patched", patched.then(1, 2, 3));
const bare: any = new Date(5);
Object.setPrototypeOf(bare, null);
show("bare", caught(() => bare.getTime()));

const map = new Map<string, number>([["a", 1]]);
map.set("b", 2).set("a", 3);
show("map", map.get("a"), map.has("c"), map.size, [...map.keys()].join());
const set = new Set([1, 1, NaN, NaN]);
show("set", set.size, set.has(NaN), set.delete(1), set.size);

let total = 0;
for (let i = 0; i < 100; i++) {
  bytes[i & 3] = (bytes[i & 3] + i) & 255;
  floats[i % 3] = i / 4;
  const p = named.plus(new Point(i, bytes[i & 3]));
  total += p.x + p.y + floats[i % 3] + list.length + map.get("a")! + own.plus(i);
}
show("loop", total, bytes.join(), floats.join(), Point.made);
let rounds = 0;
do {
  rounds += view.length;
} while (rounds < 50);
while (rounds > 20) rounds -= bytes.length;
show("rounds", rounds);
for (const key in own) show("key", key, (own as any)[key] === undefined);
show("callback", [3, 1, 2].map((x) => x * bytes.length).reduce((a, b) => a + b, view.length));

const once = (() => {
  const local = { bytes: new Uint8Array(2), text: "abc" };
  local.bytes[1] = local.text.length;
  let inner = 0;
  for (let i = 0; i < 10; i++) inner += local.bytes[i & 1];
  return { inner, last: local.bytes[1], end: local.text.at(-1) };
})();
show("once", once.inner, once.last, once.end);

// A function that is called in place, and again by itself.
const depth = (function down(n: number): number {
  return n === 0 ? bytes.length : down(n - 1) + 1;
})(20);
show("again", depth);
