// A method call on a primitive whose type the compiler does not know finds the
// method on the prototype of its kind, and gives it the primitive as `this`.
const pick = (x: any): any => x;
const message = (f: () => unknown): string => {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
};
const values = [pick("aé"), pick(""), pick(1.5), pick(-0), pick(NaN), pick(true), pick(12n), pick(Symbol("s"))];

// The same site for every kind, before and after the prototypes are read.
const round = () => {
  for (const v of values) {
    console.log(typeof v, v.toString(), Object.is(v.valueOf(), v), v.hasOwnProperty("length"));
  }
};
round();
console.log(typeof String.prototype, typeof Number.prototype, typeof Boolean.prototype, typeof BigInt.prototype);
for (let i = 0; i < 1100; i++) for (const v of values) v.valueOf();
round();

// More arguments than parameters, and fewer.
const s = pick("abc");
const n = pick(255);
console.log(s.padEnd(5, "-", 0), s.slice(1, 3, 0), s.trim(1), s.at(0, 1), s.concat("d", "e", "f"));
console.log(n.toString(16, 0), n.toString(), n.toFixed(), n.toPrecision(2, 0), pick(255n).toString(2, 0));

// Members that the program adds.
const added = (proto: any, name: string, value: unknown) =>
  Object.defineProperty(proto, name, { value, configurable: true, writable: true });
for (const proto of [String.prototype, Number.prototype, Boolean.prototype, BigInt.prototype]) {
  added(proto, "strictThis", function (this: unknown, ...rest: unknown[]) {
    return `${typeof this} ${rest.length}`;
  });
  added(proto, "arrow", (x: unknown) => x);
  added(proto, "number", 1);
}
added(Object.prototype, "inherited", function (this: unknown) {
  return typeof this;
});
let reads = 0;
Object.defineProperty(Number.prototype, "getter", {
  configurable: true,
  get(this: unknown) {
    reads++;
    return () => typeof this;
  },
});
for (const v of [pick("x"), pick(1), pick(false), pick(1n)]) {
  console.log(v.strictThis(1, 2), v.arrow(3), v.inherited(), message(() => v.number()), message(() => v.missing()));
}
console.log(n.getter(), reads);

// A string's own members, and values without a prototype.
console.log(message(() => s.length()));
const none = pick(null);
const nothing = pick(undefined);
console.log(message(() => none.toString()));
console.log(message(() => nothing.valueOf()));

// The method is read before the arguments run.
const late = pick("late");
console.log(late.strictThis(added(String.prototype, "strictThis", () => "replaced")), late.strictThis());

// A member added to the prototype of a kind leaves the built-in ones.
added(Array.prototype, "extra", () => "array");
added(Map.prototype, "extra", () => "map");
added(Set.prototype, "extra", () => "set");
const list = pick([3, 1, 2]);
const map = pick(new Map([["k", 1]]));
const set = pick(new Set([1]));
let sum = 0;
list.forEach((x: number) => (sum += x));
console.log(sum, list.indexOf(2), list.map((x: number) => x * 2).join(), list.extra());
console.log(map.get("k"), map.has("z"), map.set("z", 2) === map, map.delete("k"), map.size, map.extra());
console.log(set.has(1), set.add(2) === set, set.size, set.extra());
console.log(late.trim(), late.slice(1), late.includes("at"), late.toUpperCase());
console.log(message(() => late.forEach(() => 0)), message(() => n.get(1)));
map.note = 1;
map.get = () => "own";
console.log(map.get("z"), map.has("z"));

// An index of a string is its own, whatever its prototype holds.
added(String.prototype, "1", () => "prototype");
added(String.prototype, "9", () => "prototype");
const one = pick("1");
const kind = (f: () => unknown) => message(f).split(":")[0];
console.log(kind(() => late["1"]()), kind(() => late[one]()), late["9"](), late[pick("9")]());
