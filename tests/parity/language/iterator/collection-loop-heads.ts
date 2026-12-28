// The heads of a loop over a Map whose type is not declared: names that take the
// key and the value of an entry, and patterns that need the entry itself.
const log = (name: string, ...values: any[]) => console.log(name, JSON.stringify(values));

const words: any = new Map([["a", 1], ["b", undefined], ["c", 3]] as any);
const pairs: any = new Set([["x", 7], ["y"], [undefined, 9, "third"]]);
function* yielded() {
  yield ["g", 1];
  yield new Set(["from", "set"]);
  yield "st";
}

// Every loop takes every source in turn.
const loops: Record<string, (source: any) => any[]> = {
  both(source) {
    const seen: any[] = [];
    for (const [key, value] of source) seen.push(key, value);
    return seen;
  },
  key(source) {
    const seen: any[] = [];
    for (const [key] of source) seen.push(key);
    return seen;
  },
  value(source) {
    const seen: any[] = [];
    for (const [, value] of source) seen.push(value);
    return seen;
  },
  three(source) {
    const seen: any[] = [];
    for (let [key, value, third] of source) {
      third ??= "none";
      key = `${key}!`;
      seen.push(key, value, third);
    }
    return seen;
  },
  defaults(source) {
    const seen: any[] = [];
    const other = "local";
    for (const [key = other, value = 0] of source) seen.push(key, value);
    return seen;
  },
  called(source) {
    const seen: any[] = [];
    let calls = 0;
    const next = () => ++calls;
    for (const [key = next(), value = next()] of source) seen.push(key, value);
    return [...seen, calls];
  },
  rest(source) {
    const seen: any[] = [];
    for (const [key, ...others] of source) seen.push(key, others);
    return seen;
  },
  nested(source) {
    const seen: any[] = [];
    for (const [[first] = "?", value] of source) seen.push(first, value);
    return seen;
  },
  object(source) {
    const seen: any[] = [];
    for (const { 0: key, length } of source) seen.push(key, length);
    return seen;
  },
  whole(source) {
    const seen: any[] = [];
    for (const entry of source) seen.push(entry);
    return seen;
  },
  assigned(source) {
    const seen: any[] = [];
    let key: any, value: any;
    for ([key, value] of source) seen.push(key, value);
    return [...seen, key, value];
  },
  hoisted(source) {
    const seen: any[] = [];
    for (var [key, value] of source) seen.push(key, value);
    return [...seen, key, value];
  },
  members(source) {
    const seen: any[] = [];
    const target: any = {};
    for ([target.key, target.value] of source) seen.push({ ...target });
    return seen;
  },
  captured(source) {
    const reads: (() => any)[] = [];
    for (const [key, value] of source) reads.push(() => [key, value]);
    return reads.map((read) => read());
  },
  changed(source) {
    const writes: (() => any)[] = [];
    for (let [key, value] of source) writes.push(() => [(key = key + "+"), value]);
    return writes.map((write) => (write(), write()));
  },
  // The program's own name for the entry, taken apart in the body.
  named(source) {
    const seen: any[] = [];
    for (const entry of source) {
      const [key, value] = entry;
      seen.push(entry, key, value);
    }
    return seen;
  },
  namedOnly(source) {
    const seen: any[] = [];
    for (const entry of source) {
      const [key, value] = entry;
      seen.push(key, value);
    }
    return seen;
  },
  namedTwice(source) {
    const seen: any[] = [];
    for (const entry of source) {
      const same = entry;
      const [key] = same;
      seen.push(key, same === entry, same);
    }
    return seen;
  },
  namedCaptured(source) {
    const reads: (() => any)[] = [];
    for (const entry of source) {
      const [key] = entry;
      reads.push(() => [key, entry]);
    }
    return reads.map((read) => read());
  },
  namedHoisted(source) {
    const seen: any[] = [];
    for (var entry of source) {
      const [key] = entry;
      seen.push(key);
    }
    return [...seen, entry];
  },
  namedOutside(source) {
    const seen: any[] = [];
    let entry: any, key: any, value: any;
    for (entry of source) {
      [key, value] = entry;
      seen.push(key, value);
    }
    return [...seen, entry];
  },
  namedWritten(source) {
    const seen: any[] = [];
    for (const entry of source) {
      const [key] = entry;
      if (Array.isArray(entry)) entry[1] = 0;
      seen.push(key, entry);
    }
    return seen;
  },
};
for (const [name, loop] of Object.entries(loops)) {
  for (const source of [words, pairs, [["p", 5], ["q", 6]], yielded(), new Map(), words.entries()]) {
    log(name, ...loop(source));
  }
}

// The module's own bindings.
for (var [topKey, topValue] of words) log("top", topKey, topValue);
let lastKey: any, lastValue: any;
for ([lastKey, lastValue] of words) if (lastKey === "b") break;
log("last", topKey, topValue, lastKey, lastValue);

// The body changes the collection, and allocates between the uses of an entry.
const changing: any = new Map();
for (let i = 0; i < 500; i++) changing.set({ id: i }, `value ${i}`);
const held: any[] = [];
let visits = 0;
for (const [key, value] of changing) {
  const junk = [];
  for (let i = 0; i < 8; i++) junk.push({ i, text: `${value}${i}` });
  if (key.id % 3 !== 0) changing.delete(key);
  if (key.id === 400) changing.set({ id: 1000 }, "added");
  if (key.id % 50 === 0) held.push(key, value, junk[7].text);
  visits++;
}
log("changing", visits, changing.size, held.slice(-6));

// Loops in each other take each other's entries.
const crossed: any[] = [];
for (const [outer, a] of words) {
  for (const [inner, b] of words) {
    if (inner === "b") continue;
    crossed.push(outer + inner, a, b);
  }
  crossed.push(outer);
}
log("crossed", crossed);
