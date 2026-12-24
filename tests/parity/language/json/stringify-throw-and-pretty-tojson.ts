// A throw out of a replacer, getter or toJSON abandons the walk; the next
// call must not see its open objects. The indented walk omits a member whose
// toJSON returns undefined and passes toJSON the member's key.

const p = { x: 1, inner: { y: 2 } };
for (let i = 0; i < 3; i++) {
  try {
    JSON.stringify(p, (k, v) => {
      if (k === "y") throw new Error("replacer");
      return v;
    });
  } catch (e) {
    console.log("caught", (e as Error).message);
  }
}
console.log(JSON.stringify(p, null, 2));
console.log(JSON.stringify(p));

const g = {
  a: { b: 1 },
  get boom(): number {
    throw new Error("getter");
  },
};
try {
  JSON.stringify(g, null, 1);
} catch (e) {
  console.log("caught", (e as Error).message);
}
console.log(JSON.stringify(g.a, null, 1));
try {
  JSON.stringify(g);
} catch (e) {
  console.log("caught", (e as Error).message);
}

const t = {
  child: {
    toJSON() {
      throw new Error("toJSON");
    },
  },
};
try {
  JSON.stringify([t, t], (_k, v) => v, 1);
} catch (e) {
  console.log("caught", (e as Error).message);
}
const pair = [p, p];
console.log(JSON.stringify(pair, null, 1));
try {
  JSON.stringify(pair, (k, v) => {
    if (k === "x") throw 1;
    return v;
  });
} catch (e) {
  console.log("caught", e);
}
console.log(JSON.stringify(pair));

// A throw caught inside a nested stringify leaves the outer walk intact.
const outer = {
  a: {
    toJSON() {
      try {
        JSON.stringify(
          { z: 1 },
          () => {
            throw new Error("nested");
          },
        );
      } catch (e) {
        return "nested " + (e as Error).message;
      }
      return "unreachable";
    },
  },
  b: p,
};
console.log(JSON.stringify(outer, null, 1));

const cyclic: Record<string, unknown> = { n: 1 };
cyclic.self = cyclic;
try {
  JSON.stringify(cyclic, null, 1);
} catch (e) {
  console.log((e as Error).constructor.name);
}

console.log(JSON.stringify({ a: { toJSON: () => undefined } }, null, 1));
console.log(JSON.stringify({ a: { toJSON: () => undefined }, b: 2 }, null, 1));
console.log(JSON.stringify({ a: { toJSON: () => () => 1 }, b: 2 }, null, 1));
console.log(
  JSON.stringify({ k: { toJSON: (key: string) => "key=" + key } }, null, 1),
);
console.log(JSON.stringify([{ toJSON: () => undefined }], null, 1));
console.log(
  JSON.stringify(
    { r: { toJSON: () => ({ toJSON: () => "inner", v: 1 }) } },
    null,
    1,
  ),
);
class Keyed {
  toJSON(key: string) {
    return { key, inner: { toJSON: () => "deep" } };
  }
}
console.log(
  JSON.stringify(
    { x: new Keyed(), y: [new Keyed()], z: { toJSON: () => [new Keyed()] } },
    null,
    1,
  ),
);

// Each member is resolved and serialized before the next one is read.
const first = { n: 1 };
const second = {
  toJSON() {
    first.n = 2;
    return 0;
  },
};
console.log(JSON.stringify({ first, second }, null, 2));
first.n = 1;
const order: string[] = [];
const ordered = {
  get a() {
    order.push("get a");
    return {
      toJSON() {
        order.push("toJSON a");
        return { v: { toJSON: () => (order.push("toJSON a.v"), 1) } };
      },
    };
  },
  get b() {
    order.push("get b");
    return { toJSON: () => (order.push("toJSON b"), 2) };
  },
};
console.log(JSON.stringify(ordered, null, 1), order.join(", "));

// An Error member's toJSON is looked up once, and an Error returned by
// toJSON is serialized without calling its own toJSON.
let looks = 0;
const err = new Error("x");
Object.defineProperty(err, "toJSON", {
  get() {
    looks++;
    return undefined;
  },
});
console.log(JSON.stringify({ err }, null, 1), looks);
looks = 0;
console.log(JSON.stringify({ err }), looks);
const errResult = {
  toJSON() {
    const r = new Error("r") as Error & { toJSON?: () => string; tag?: number };
    r.toJSON = () => "inner";
    r.tag = 1;
    return r;
  },
};
console.log(JSON.stringify({ e: errResult }, null, 1));
console.log(JSON.stringify({ e: errResult }));
