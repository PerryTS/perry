// Set/Map methods called through an `any` receiver the compiler cannot
// resolve, on collections large enough to carry a hash index (the index
// lives in the cell's metadata record). The builtin must still answer, and
// every way a program can change what `recv.has` reads must still be seen:
// an own property, a subclass override, a replaced prototype method, a
// relinked prototype, and a receiver that is not a Set at all.

function pick<T>(real: T): any {
  return process.argv.length > 100 ? { has(_k: unknown) { return "fake"; } } : real;
}

// 1. Big Set and Map through `any`: has / add / delete / get / clear.
const big = new Set<number>();
for (let i = 0; i < 200; i += 2) big.add(i);
const s: any = pick(big);
let hits = 0;
for (let i = 0; i < 400; i++) if (s.has(i & 255)) hits++;
console.log("set has", hits, s.size);
console.log("set add", s.add(1) === big, s.has(1), s.size);
console.log("set delete", s.delete(1), s.delete(1), s.has(1), s.size);

const bigMap = new Map<number, number>();
for (let i = 0; i < 200; i++) bigMap.set(i, i * 3);
const m: any = pick(bigMap);
console.log("map get/has", m.get(7), m.has(199), m.has(200));
console.log("map delete", m.delete(7), m.has(7), m.size);

// 2. A Map and a Set that are themselves members of a Set (each carries a
//    key identity in its metadata record): their own methods still answer.
const holder = new Set<unknown>();
const inner = new Set<number>([1, 2, 3]);
const innerMap = new Map<string, number>([["a", 1]]);
holder.add(inner);
holder.add(innerMap);
for (let i = 0; i < 64; i++) holder.add({ i });
const innerAny: any = pick(inner);
const innerMapAny: any = pick(innerMap);
console.log("member set", innerAny.has(2), innerAny.has(9), holder.has(inner));
console.log("member map", innerMapAny.get("a"), innerMapAny.has("b"), holder.has(innerMap));

// 3. An own `has` on a big Set shadows the builtin.
const own = new Set<number>();
for (let i = 0; i < 100; i++) own.add(i);
(own as any).has = (k: number) => `own:${k}`;
const ownAny: any = pick(own);
console.log("own prop", ownAny.has(5));

// 4. A subclass overriding `has`, with an index-sized population.
class EvenSet extends Set<number> {
  has(k: number): boolean {
    return k % 2 === 0 && super.has(k);
  }
}
const even = new EvenSet();
for (let i = 0; i < 100; i++) even.add(i);
const evenAny: any = pick(even);
console.log("subclass", evenAny.has(4), evenAny.has(5), evenAny.size);

// 5. A big Set whose prototype was relinked to an object with its own `has`.
const relinked = new Set<number>();
for (let i = 0; i < 100; i++) relinked.add(i);
Object.setPrototypeOf(relinked, {
  has(k: number) {
    return `relinked:${k}`;
  },
});
const relinkedAny: any = pick(relinked);
console.log("relinked", relinkedAny.has(3));

// 6. Set.prototype written at run time (a new member: replacing a built-in
//    member is a TypeError in a compiled program, DEC 250). The prototype is
//    no longer pristine; the builtin and the new member both still answer.
(Set.prototype as any).hasBoth = function (this: Set<unknown>, a: unknown, b: unknown) {
  return this.has(a) && this.has(b);
};
console.log("written proto", s.has(4), s.has(5), s.hasBoth(2, 4), s.hasBoth(2, 5));
const viaCall = Set.prototype.has.call(big, 6);
console.log("call", viaCall);

// 7. A receiver that is not a Set: the builtin throws a TypeError.
const notSet: any = process.argv.length > 100 ? big : { size: 3 };
try {
  Set.prototype.has.call(notSet, 1);
  console.log("no throw");
} catch (e) {
  console.log("not a set", e instanceof TypeError);
}
try {
  Map.prototype.get.call(big, 1);
  console.log("no throw");
} catch (e) {
  console.log("set as map", e instanceof TypeError);
}
try {
  notSet.has(1);
  console.log("no throw");
} catch (e) {
  console.log("missing method", e instanceof TypeError);
}
