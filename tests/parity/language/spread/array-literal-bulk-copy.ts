// A spread in an array literal copies its operand's elements in one run. The
// copy must hold what an iteration gives, and must accept any later write,
// which fails when the run claimed a wrong kind for the elements.
const show = (label: string, a: any): void => {
  console.log(label, a.length, JSON.stringify(a), Object.keys(a).length);
};
const o1 = { n: 1 };
const o2 = { n: 2 };
const kinds: [string, any[]][] = [
  ["empty", []],
  ["numbers", [1, 2.5, -0, NaN]],
  ["objects", [o1, o2]],
  ["strings", ["a", "a longer string than an inline one"]],
  ["mixed", [1, "x", null, undefined, o1, true]],
  ["holes", [1, , 3, ,]],
  ["object holes", [o1, , o2]],
];
for (const [name, list] of kinds) {
  show(`${name}, only`, [...list]);
  show(`${name}, number`, [...list, 7]);
  show(`${name}, object`, [...list, o1]);
  show(`${name}, before`, [0, ...list]);
  show(`${name}, two`, [...list, ...kinds[1][1], ...list]);
  const later: any[] = [...list, o1];
  later.push(3);
  later[0] = "first";
  later.push(o2, "last");
  show(`${name}, written later`, later);
}
console.log(Object.is([...kinds[1][1], 1][2], -0), 1 in [...kinds[5][1], 9]);
show("a hole beside it", [, ...kinds[2][1], , 5]);

// The copy is independent of its source, and identities are kept.
const src = [o1, o2];
const copy = [...src, o1];
src[0] = o2;
src.push(o2);
console.log(copy[0] === o1, copy[2] === o1, copy.length, src.length);
const thawed = [...Object.freeze([1, 2]), 3];
thawed[0] = 9;
console.log(Object.isFrozen(thawed), thawed.join());

// Sources whose store is larger than the elements, or starts later.
const sparse: any[] = [1];
sparse[40] = 2;
const dense = [...sparse, 3];
console.log(dense.length, 20 in dense, dense[40], dense[41]);
const cut = [1, 2, 3, 4, 5];
cut.length = 3;
show("shortened", [...cut, 9]);
cut.shift();
show("shifted", [...cut, 9]);

// Arrays of objects that have holes after all: the collector's claim about
// their slots does not prove that every one is filled.
const emptied: any[] = [o1, o2, o1];
emptied.length = 1;
emptied.length = 3;
show("emptied", [...emptied, o2]);
console.log(1 in [...emptied], 1 in [o1, ...emptied]);
const deleted: any[] = [o1, o2, o1];
delete deleted[0];
show("deleted", [o2, ...deleted]);

// A copy too large for the nursery.
const long = Array.from({ length: 100000 }, (_, i) => i);
const longCopy = [...long, -1];
console.log(longCopy.length, longCopy[99999], longCopy[100000]);

// Operands run in source order; the first is copied before the next runs.
const live = [1, 2];
show("order", [...live, live.push(3), ...live]);

// An operand that is no array takes the iterator.
show("set", [...new Set([1, o1]), 3]);
export {};
