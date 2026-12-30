// An iterator of a Set or a Map that is held while the collection is cleared
// more than once goes on with the entries that are added afterwards.
function rest(iterator: Iterator<unknown>): string {
  const seen: unknown[] = [];
  for (let step = iterator.next(); !step.done; step = iterator.next()) seen.push(step.value);
  return JSON.stringify(seen);
}

for (const [first, between, clears] of [[2, 1, 2], [5, 0, 2], [5, 3, 2], [3, 7, 2], [6, 2, 4], [40, 1, 3], [4, 4, 1]]) {
  for (const taken of [0, 1, first - 1, first]) {
    const set = new Set<number>();
    const map = new Map<number, string>();
    for (let i = 0; i < first; i++) { set.add(i); map.set(i, "v" + i); }
    const iterators: Iterator<unknown>[] = [
      set.values(), set.entries(), set[Symbol.iterator](),
      map.keys(), map.values(), map.entries(),
    ];
    for (const iterator of iterators) for (let i = 0; i < taken; i++) iterator.next();
    for (let c = 0; c < clears; c++) {
      set.clear(); map.clear();
      if (c + 1 < clears) for (let i = 0; i < between; i++) { set.add(100 * c + i); map.set(100 * c + i, "b" + i); }
    }
    for (let i = 0; i < 3; i++) { set.add(900 + i); map.set(900 + i, "n" + i); }
    set.delete(901); map.delete(901);
    console.log(first, between, clears, taken, iterators.map(rest).join(" "));
  }
}

// An iterator that has ended stays ended.
const ended = new Set([1]);
const done = ended.values();
done.next(); done.next();
ended.clear(); ended.add(2);
console.log(JSON.stringify(done.next()));

// The same in a loop.
const queue = new Set([1, 2, 3]);
const order: number[] = [];
for (const value of queue) {
  order.push(value);
  if (value === 3) { queue.clear(); queue.add(4); queue.clear(); queue.add(5); queue.add(6); }
}
console.log(order.join(","));
const jobs = new Map([[1, "a"], [2, "b"], [3, "c"]]);
const names: string[] = [];
for (const [key, value] of jobs) {
  names.push(value);
  if (key === 3) { jobs.clear(); jobs.set(4, "d"); jobs.clear(); jobs.set(5, "e"); }
}
console.log(names.join(","));
