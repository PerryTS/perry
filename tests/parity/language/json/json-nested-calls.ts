// A JSON.stringify that user code calls while another one runs has its own
// toJSON key, its own open objects and its own indent, also when it throws.
const spaces: any[] = [undefined, 1];

function attempt(run: () => any): string {
  try {
    return String(run());
  } catch (e: any) {
    return `${e.name}: ${String(e.message).split("\n")[0]}`;
  }
}

// The key given to a toJSON that a getter returns.
const inner: any = { events: [{ id: 7 }, { toJSON: (k: string) => `in ${k}` }] };
const cyclic: any = { list: [{ a: 1 }] };
cyclic.list.push(cyclic);
const runs: [string, () => void][] = [
  ["compact", () => void JSON.stringify(inner)],
  ["indented", () => void JSON.stringify(inner, null, 2)],
  ["function", () => void JSON.stringify(inner, (_k, v) => v)],
  ["list", () => void JSON.stringify(inner, ["events", "id"])],
  ["plain", () => void JSON.stringify({ a: { b: 1 } })],
  ["throws", () => void attempt(() => JSON.stringify(cyclic))],
  ["throws indented", () => void attempt(() => JSON.stringify(cyclic, null, 1))],
  [
    "throws in toJSON",
    () =>
      void attempt(() =>
        JSON.stringify({ x: { toJSON: () => JSON.stringify({ y: { toJSON() { throw new Error("deep"); } } }) } }),
      ),
  ],
];
for (const [name, run] of runs) {
  const user: any = { name: "Ann" };
  Object.defineProperty(user, "toJSON", {
    get() {
      run();
      return (key: string) => ({ key, toJSON: () => "looked up twice" });
    },
  });
  const list: any = [1, 2];
  Object.defineProperty(list, "toJSON", {
    get() {
      run();
      return (key: string) => `list ${key}`;
    },
  });
  for (const space of spaces) {
    console.log(name, JSON.stringify({ owner: user, all: [0, user, list], list }, null, space));
    console.log(name, JSON.stringify({ owner: user, all: [0, user, list] }, (_k, v) => v, space));
    console.log(name, JSON.stringify({ owner: user, all: [0, user, list] }, ["owner", "all", "key"], space));
    console.log(name, JSON.stringify(user, null, space));
  }
}

// The open objects: no cycle with those of the caller.
for (const space of spaces) {
  const node: any = { id: 1, tail: [{ z: 1 }] };
  Object.defineProperty(node, "text", {
    enumerable: true,
    configurable: true,
    get() {
      delete node.text;
      return JSON.stringify(node, null, 1).length + JSON.stringify(node).length;
    },
  });
  console.log(JSON.stringify(node, null, space));

  const list: any = [{ id: 1 }, null];
  Object.defineProperty(list, 1, {
    configurable: true,
    get() {
      list.length = 1;
      return JSON.stringify(list);
    },
  });
  console.log(JSON.stringify(list, null, space));

  let once = true;
  const target: any = { a: 1, b: [2] };
  const proxy: any = new Proxy(target, {
    get(t, k, r) {
      if (once && k === "b") {
        once = false;
        return [JSON.stringify(proxy), JSON.stringify([proxy], null, 1)];
      }
      return Reflect.get(t, k, r);
    },
  });
  console.log(JSON.stringify({ p: proxy }, null, space));

  let busy = false;
  const root: any = { a: { b: 1 }, c: [3, { d: 4 }] };
  console.log(
    JSON.stringify(
      root,
      function (this: any, key, value) {
        if (busy || typeof value !== "number") return value;
        busy = true;
        const text = JSON.stringify(root) + JSON.stringify(this, null, 1).length;
        busy = false;
        return `${key} ${text}`;
      },
      space,
    ),
  );
}

// A cycle of the caller is still found after a nested call, and after one that
// threw and was caught.
for (const space of spaces) {
  for (const fails of [false, true]) {
    const a: any = { n: 1 };
    a.b = {
      get c() {
        if (fails) attempt(() => JSON.stringify(cyclic));
        else JSON.stringify({ q: [1] });
        return a;
      },
    };
    console.log(attempt(() => JSON.stringify(a, null, space)));
    a.b = {
      get c() {
        attempt(() => JSON.stringify(cyclic, null, 1));
        return [a.n];
      },
    };
    console.log(attempt(() => JSON.stringify([a, a.b, a], null, space)));
  }
}

// A value that toJSON returned does not decide for the next member.
class Late {
  toJSON(key: string) {
    return `late ${key}`;
  }
}
for (const space of spaces) {
  const value = {
    n: Object(1),
    s: Object("s"),
    l1: new Late(),
    b: { toJSON: () => (JSON.stringify(new Late()), Object(true)) },
    l2: new Late(),
    d: { toJSON: () => [new Late(), Object(2), new Late()] },
  };
  console.log(JSON.stringify(value, null, space));
  console.log(JSON.stringify(value, ["n", "s", "l1", "b", "l2", "d"], space));
  console.log(JSON.stringify(value, (_k, v) => v, space));
}

// Records of several shapes, with a nested call between them.
const rows = Array.from({ length: 6 }, (_, i) => ({
  id: i,
  name: `n${i}`,
  ok: i % 2 === 0,
  at: { x: i, y: [i] },
  v: { toJSON: (k: string) => attempt(() => JSON.stringify(i % 2 ? cyclic : [{ p: 1, q: 2 }, { p: 3, q: 4 }])).length + k },
}));
console.log(JSON.stringify(rows));
console.log(JSON.stringify({ rows, again: rows }, null, 1).length);
