// Every step of a Map or Set iterator, on sources without a declared type:
// the three kinds, and a collection that changes between two steps.
const log = (name: string, ...values: any[]) => console.log(name, JSON.stringify(values));

function collect(source: any, visit?: (item: any) => void) {
  const items: any[] = [];
  for (const item of source) {
    items.push(item);
    visit?.(item);
  }
  return items;
}

const numbers = (count: number): any => {
  const map: any = new Map();
  for (let i = 0; i < count; i++) map.set(i, i * 10);
  return map;
};

const map = numbers(4);
const set: any = new Set(["a", "b", { c: 1 }]);
for (const view of ["entries", "keys", "values"]) {
  log(`map.${view}`, collect(map[view]()));
  log(`set.${view}`, collect(set[view]()));
}

// Deletes before, at and after the cursor, enough of them to compact.
for (const make of [() => numbers(200), () => new Set(numbers(200).keys()) as any]) {
  const source = make();
  let last = -1;
  const seen = collect(source.keys(), (key) => {
    if (key % 3 === 0) for (let i = last + 1; i <= key; i++) source.delete(i);
    if (key % 7 === 0) source.delete(key + 1);
    last = key;
  });
  log("deletes", seen.length, seen.slice(-5), source.size);
}

// An entry that is appended, or deleted and added again, is visited.
const growing = numbers(3);
log("growing", collect(growing, ([key]) => {
  if (key < 6) growing.set(key + 3, "new");
  if (key === 1) growing.delete(0), growing.set(0, "again");
}));

// clear() and new entries during the loop.
const cleared: any = new Set([1, 2, 3]);
log("cleared", collect(cleared, (item) => {
  if (item === 2) cleared.clear(), cleared.add(8).add(9);
}));

// An exhausted iterator stays exhausted.
const short = numbers(1);
const entries = short.entries();
log("steps", entries.next(), entries.next());
short.set("late", 1);
log("late", entries.next(), [...entries]);

// Each entry is its own array, which the program may change.
const [first, second] = map;
first.push("more");
first[0] = "changed";
log("pairs", first, second, first === map.entries().next().value, [...map][0]);

// Entries whose keys and values are fresh objects.
const objects: any = new Map();
for (let i = 0; i < 3000; i++) objects.set({ id: i }, [`value ${i}`]);
let sum = 0;
for (const [key, value] of objects) sum += key.id + value[0].length;
log("objects", sum);

// A `next` of the iterator itself is called, and may call the builtin one.
const patched = map.values();
const builtin = patched.next;
patched.next = function () {
  const step = builtin.call(this);
  return step.done ? step : { value: -step.value, done: false };
};
log("patched", collect(patched), collect(patched));
