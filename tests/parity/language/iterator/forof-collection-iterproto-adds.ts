// The Map, Set and String iterator prototypes take any new member but
// `return` (forof-collection-return-locked), and a `return` that is not on
// them is called: an iterator's own, or one on a prototype below.
const map = new Map([["a", 1], ["b", 2]]);
const set = new Set(["a", "b"]);
const make: [string, () => any][] = [
  ["map", () => map.keys()],
  ["set", () => set.values()],
  ["string", () => "ab"[Symbol.iterator]()],
];
for (const [name, iter] of make) {
  const proto: any = Object.getPrototypeOf(iter());
  proto.first = function () { return this.next().value; };
  proto["to" + "Text"] = function () { return Array.from(this).join("+"); };
  Object.defineProperty(proto, "throw", { value: () => "thrown", configurable: true });
  Object.defineProperty(proto, "kind", { get() { return name; }, configurable: true });
  Object.assign(proto, { returns: 1 });
  proto[Symbol.for("return")] = "symbol";
  console.log(name, iter().first(), iter().toText(), iter().throw(), iter().kind, iter().returns, iter()[Symbol.for("return")]);
  console.log(name, Reflect.set(proto, "more", 2), delete proto.more, delete proto.return, "return" in proto);
  let closes = 0;
  const own = iter();
  own.return = () => { closes++; return {}; };
  for (const x of own) { console.log(x); break; }
  const below = Object.create(proto);
  below.return = function () { closes += 10; return {}; };
  const it = Object.setPrototypeOf(iter(), below);
  for (const x of it) { console.log(x); break; }
  const [head] = Object.setPrototypeOf(iter(), below);
  console.log(name, head, closes);
}
for (const x of map) { console.log(x[0]); break; }
for (const x of set) { console.log(x); break; }
for (const x of "ab") { console.log(x); break; }
const matches: any = "ab".matchAll(/./g);
let closed = 0;
Object.getPrototypeOf(matches).return = () => { closed++; return {}; };
for (const m of matches) { console.log(m[0]); break; }
console.log("matchAll", closed);
