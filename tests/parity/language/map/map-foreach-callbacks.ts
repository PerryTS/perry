// The callbacks of Map.prototype.forEach and Set.prototype.forEach: a plain one
// with its arguments and its receiver, and those whose call does more than enter
// a body: a rest parameter, `arguments`, a fourth parameter, a bound function, a
// method given a receiver, a Proxy, a builtin and a class.
const map = new Map<number, string>([[1, "a"], [2, "b"]]);
const set = new Set<number>([1, 2]);
const calls: unknown[] = [];

map.forEach(function (this: any, v, k, self) {
  calls.push(`${v}${k}${self === map}${this.tag}`);
}, { tag: "t" });
set.forEach(function (this: any, a, b, self) {
  calls.push(`${a}${b}${self === set}${this === undefined}`);
});
console.log(calls.splice(0).join());

map.forEach((...args) => { calls.push(args.length); });
set.forEach((...args) => { calls.push(args.length); });
map.forEach(function () { calls.push(arguments.length); });
map.forEach(((tag: string, v: string) => { calls.push(tag + v); }).bind(null, "bound") as any);
const holder = { tag: "h", method(this: any, v: unknown) { calls.push(`${v}${this?.tag}`); } };
map.forEach(holder.method);
map.forEach(holder.method, { tag: "given" });
map.forEach(new Proxy((v: unknown) => calls.push(`proxy${v}`), {}) as any);
console.log(calls.join());

// A fourth parameter, which no argument fills, and an async callback.
const more: string[] = [];
for (const walked of [map, set] as any[]) {
  walked.forEach((v: unknown, k: unknown, self: unknown, extra: unknown) => {
    more.push(`${v}${k}${self === walked}${extra}`);
  });
  walked.forEach(async function (this: any, v: unknown) {
    more.push(`${v}${this.tag}`);
    await null;
    more.push(`later${v}${this.tag}`);
  }, { tag: "async" });
  more.push("walked");
}
setTimeout(() => console.log(more.join()));

// A builtin callback.
const pushed: unknown[] = [];
map.forEach(pushed.push as any, pushed);
set.forEach(pushed.push as any, pushed);
console.log(pushed.length, pushed[2] === map, pushed[8] === set);
map.forEach(Math.abs as any);
set.forEach(Math.abs as any);

// A forEach that is its own callback never enters a compiled body, and still
// throws a RangeError when the stack runs out. A Set hands one value to both the
// callback and the thisArg of the inner call, which has no Set as its receiver.
const ownMap = new Map<any, any>();
ownMap.set(ownMap, ownMap.forEach);
const ownSet = new Set<any>();
ownSet.add(ownSet.forEach);
for (const own of [ownMap, ownSet] as any[]) {
  try {
    own.forEach(own.forEach, own);
    console.log("no error");
  } catch (e: any) {
    console.log(e.name);
  }
}

class NotCallable {}
try {
  map.forEach(NotCallable as any);
} catch (e) {
  console.log(e instanceof TypeError);
}

// An empty collection still checks its callback.
new Map().forEach(() => { console.log("never"); });
for (const empty of [new Map(), new Set()]) {
  try {
    empty.forEach(undefined as any);
  } catch (e) {
    console.log(e instanceof TypeError);
  }
}

// Binding a method to the receiver allocates, and a collection there moves the
// Map. The walk is still the open one: the inner forEach leaves the holes of the
// deleted entries in place, so the outer walk visits every entry.
const visited = { count: 0, tag: "" };
const walker = {
  tag: "own",
  visit(this: any, _: unknown, key: number, self: any): void {
    this.count += key;
    self.delete(key);
    self.forEach(() => {});
  },
};
const wrong: string[] = [];
for (let round = 0; round < 4000; round++) {
  for (const make of [
    () => new Map([[1, {}], [2, {}], [3, {}], [4, {}], [5, {}]]), () => new Set([1, 2, 3, 4, 5]),
  ] as (() => any)[]) {
    visited.count = 0;
    const walked = make();
    walked.forEach(walker.visit, visited);
    if (visited.count !== 15 || walked.size !== 0) wrong.push(`${round}:${visited.count}`);
  }
}
console.log(wrong.length, wrong.slice(0, 3).join());
