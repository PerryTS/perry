// `this.items.push(x)` appends to the array the field held before the
// argument ran. The field itself is only read: what the argument assigns to
// it stays, no setter runs, and a field that cannot be assigned takes part
// like any other.
const log: string[] = [];
const next = () => [9, 8, 7];

class Private {
  #items: number[];
  #inner: Private | null = null;
  constructor(items: number[]) {
    this.#items = items;
  }
  get items() {
    return this.#items;
  }
  link(inner: Private | null) {
    this.#inner = inner;
    return 5;
  }
  reset(value: any) {
    this.#items = value;
    return 5;
  }
  push(run: () => number) {
    return this.#items.push(run());
  }
  statement(run: () => number) {
    this.#items.push(run());
  }
  arrow(run: () => number) {
    return [1].map(() => this.#items.push(run()))[0];
  }
  pushInner(run: () => number) {
    return this.#inner!.#items.push(run());
  }
  many(count: number) {
    let last = 0;
    for (let i = 0; i < count; i++) last = this.#items.push(i);
    return last;
  }
  get self() {
    log.push("get");
    return this;
  }
  call() {
    log.push("call");
    return this;
  }
  manyThroughGetter(count: number) {
    let last = 0;
    for (let i = 0; i < count; i++) last = this.self.#items.push(i);
    return last;
  }
  manyThroughCall(count: number) {
    let last = 0;
    for (let i = 0; i < count; i++) last = this.call().#items.push(i);
    return last;
  }
  static manyThroughElement(list: Private[], count: number) {
    let last = 0;
    let at = 0;
    for (let i = 0; i < count; i++) last = list[at++ % list.length].#items.push(i);
    return [last, at];
  }
}

class Public {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  many(count: number) {
    let last = 0;
    for (let i = 0; i < count; i++) last = this.items.push(i);
    return last;
  }
  reset() {
    this.items = next();
    return 5;
  }
  statement() {
    this.items.push(this.reset());
  }
  manyStatements(count: number) {
    for (let i = 0; i < count; i++) this.items.push(i);
    return this.items.length;
  }
}

const starts: Record<string, () => number[]> = {
  short: () => [3, 1, 2],
  empty: () => [],
  long: () => Array.from({ length: 40 }, (_, i) => i),
};

const cases: Record<string, (items: number[]) => unknown[]> = {
  value(items) {
    const p = new Private(items);
    return [p.push(() => p.reset(next())), items, p.items];
  },
  statement(items) {
    const p = new Private(items);
    p.statement(() => p.reset(next()));
    return [items, p.items];
  },
  arrow(items) {
    const p = new Private(items);
    return [p.arrow(() => p.reset(next())), items, p.items];
  },
  noArray(items) {
    const p = new Private(items);
    return [p.push(() => p.reset("text")), items, p.items];
  },
  same(items) {
    const p = new Private(items);
    return [p.push(() => p.reset(items)), items === p.items, p.items];
  },
  otherObject(items) {
    const p = new Private([]);
    const inner = new Private(items);
    const other = new Private(next());
    p.link(inner);
    return [p.pushInner(() => p.link(other)), items, inner.items, other.items];
  },
  noObject(items) {
    const p = new Private([]);
    p.link(new Private(items));
    return [p.pushInner(() => p.link(null)), items];
  },
  unassigned(items) {
    const p = new Private(items);
    return [p.many(50), p.items === items, p.items];
  },
  publicStatement(items) {
    const p = new Public(items);
    p.statement();
    return [items, p.items];
  },
  // The owner of the field is evaluated once per push.
  throughGetter(items) {
    const p = new Private(items);
    return [p.manyThroughGetter(50), allocate(), p.items === items, p.items];
  },
  throughCall(items) {
    const p = new Private(items);
    return [p.manyThroughCall(50), allocate(), p.items === items, p.items];
  },
  throughElement(items) {
    const list = [new Private(items), new Private([])];
    return [Private.manyThroughElement(list, 50), allocate(), list[0].items, list[1].items];
  },
  getter(items) {
    const p = new Public(items);
    Object.defineProperty(p, "items", {
      get() {
        log.push("get");
        return items;
      },
    });
    return [p.many(50), items];
  },
  setter(items) {
    const p = new Public(items);
    Object.defineProperty(p, "items", {
      get() {
        log.push("get");
        return items;
      },
      set() {
        log.push("set");
      },
    });
    return [p.many(50), items];
  },
  readOnly(items) {
    const p = new Public(items);
    Object.defineProperty(p, "items", { writable: false });
    return [p.many(50), items === p.items, items];
  },
  frozen(items) {
    const p = Object.freeze(new Public(items));
    return [p.many(50), items === p.items, items];
  },
  sealed(items) {
    const p = Object.seal(new Public(items));
    return [p.many(50), items === p.items, items];
  },
  proxy(items) {
    const p = new Proxy(new Public(items), {
      set(target, key, value) {
        log.push("set " + String(key));
        return Reflect.set(target, key, value);
      },
    });
    return [p.many(50), items === p.items, items];
  },
};

// The same holders with the push as a statement, and the array read again
// through the field after a lot of allocation.
const holders: Record<string, (items: number[]) => Public> = {
  plain: (items) => new Public(items),
  frozen: (items) => Object.freeze(new Public(items)),
  sealed: (items) => Object.seal(new Public(items)),
  readOnly: (items) => Object.defineProperty(new Public(items), "items", { writable: false }),
  getter: (items) =>
    Object.defineProperty(new Public(items), "items", {
      get() {
        log.push("get");
        return items;
      },
    }),
  setter: (items) =>
    Object.defineProperty(new Public(items), "items", {
      get() {
        log.push("get");
        return items;
      },
      set() {
        log.push("set");
      },
    }),
  proxy: (items) =>
    new Proxy(new Public(items), {
      set(target, key, value) {
        log.push("set " + String(key));
        return Reflect.set(target, key, value);
      },
    }),
  manyFields(items) {
    const holder: any = new Public(items);
    for (let i = 0; i < 60; i++) holder["extra" + i] = i;
    return holder;
  },
  deletedFields(items) {
    const holder: any = new Public(items);
    for (let i = 0; i < 60; i++) holder["extra" + i] = i;
    for (let i = 0; i < 60; i += 2) delete holder["extra" + i];
    return holder;
  },
};

let kept: unknown[] = [];
function allocate() {
  for (let round = 0; round < 30; round++) {
    kept = [];
    for (let i = 0; i < 2000; i++) kept.push({ i, text: "part" + i, list: [i] });
  }
  return kept.length;
}

function report(name: string, start: string, run: () => unknown) {
  log.length = 0;
  let line: string;
  try {
    line = JSON.stringify(run());
  } catch (error: any) {
    line = error.name;
  }
  const gets = log.filter((entry) => entry === "get").length;
  const calls = log.filter((entry) => entry === "call").length;
  console.log(name, start, line, "get", gets, "call", calls, "set", log.length - gets - calls);
}

for (const name of Object.keys(holders)) {
  for (const start of Object.keys(starts)) {
    for (const form of ["many", "manyStatements"] as const) {
      report(name + " " + form, start, () => {
        const items = starts[start]();
        const holder = holders[name](items);
        const first = holder[form](50);
        allocate();
        const again = [holder.items.length, holder.items[holder.items.length - 1]];
        const second = holder[form](200);
        allocate();
        let sum = 0;
        for (const item of holder.items) sum += item;
        return [first, again, second, holder.items === items, items.length, sum, holder.items.slice(-3)];
      });
    }
  }
}

for (const name of Object.keys(cases)) {
  for (const start of Object.keys(starts)) report(name, start, () => cases[name](starts[start]()));
}
