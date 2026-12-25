// ECMA-262 25.5.2.2 SerializeJSONProperty step 2: a callable `toJSON` is called and
// its result is serialized in place of the value; the value's own properties are
// read only where `toJSON` is not callable. The result is not asked for `toJSON`
// again, each value inside it is; the replacer (step 3) gets the result.
const log: string[] = [];
const probe = (name: string) => ({
  get seen() {
    log.push(name);
    return name;
  },
});
function show(label: string, f: () => unknown): void {
  log.length = 0;
  let out: string;
  try {
    out = String(f());
  } catch (e: any) {
    out = "threw " + e.name;
  }
  console.log(label, out, log.join(","));
}

class Node1 {
  inner: any;
  v = 1;
  constructor(name: string) {
    this.inner = probe(name);
  }
  toJSON(key?: any): any {
    return { v: this.v, key, type: typeof key };
  }
}
show("method", () => JSON.stringify(new Node1("method")));
show("nested", () => JSON.stringify({ a: new Node1("n1"), b: [new Node1("n2")] }));
class Sub extends Node1 {}
show("inherited", () => JSON.stringify(new Sub("inherited")));
class Off extends Node1 {
  toJSON: any = undefined;
}
show("subclass undefined", () => JSON.stringify(new Off("off")));

show("own number", () => {
  const n: any = new Node1("number");
  n.toJSON = 5;
  return JSON.stringify(n);
});
show("own later", () => {
  const n: any = { inner: probe("later") };
  const before = JSON.stringify(n);
  n.toJSON = () => "now";
  return before + JSON.stringify(n);
});
show("deleted", () => {
  const n: any = { inner: probe("deleted"), toJSON: () => 1 };
  const before = JSON.stringify(n);
  delete n.toJSON;
  return before + JSON.stringify(n);
});
show("getter callable", () =>
  JSON.stringify({
    inner: probe("gc"),
    get toJSON() {
      log.push("get");
      return () => 7;
    },
  }),
);
show("getter not callable", () =>
  JSON.stringify(
    Object.defineProperty({ inner: probe("gn") }, "toJSON", {
      get() {
        log.push("get");
        return 7;
      },
    }),
  ),
);
show("proxy", () => {
  const p = new Proxy({ inner: probe("proxy") } as any, {
    get(t, k, r) {
      log.push("trap " + String(k));
      return k === "toJSON" ? () => "from trap" : Reflect.get(t, k, r);
    },
  });
  return JSON.stringify(p);
});
show("proxy without toJSON", () => {
  const p = new Proxy({ inner: probe("proxy2") } as any, {
    get(t, k, r) {
      log.push("trap " + String(k));
      return Reflect.get(t, k, r);
    },
  });
  return JSON.stringify(p);
});
show("wrapper", () => {
  const n: any = new Number(3);
  n.inner = probe("wrapper");
  const plain = JSON.stringify([n, new String("s"), new Boolean(false)]);
  n.toJSON = () => "boxed";
  return plain + JSON.stringify(n);
});
show("bigint without", () => JSON.stringify({ b: 1n }));
show("bigint", () => {
  (BigInt.prototype as any).toJSON = function (this: bigint) {
    return this.toString() + "n";
  };
  try {
    return JSON.stringify({ b: 12n });
  } finally {
    delete (BigInt.prototype as any).toJSON;
  }
});
show("date", () => {
  const d: any = new Date(0);
  d.inner = probe("date");
  return JSON.stringify({ d });
});
show("array", () => {
  const a: any = [probe("array")];
  const before = JSON.stringify(a);
  a.toJSON = () => ({ n: a.length });
  return before + JSON.stringify(a);
});
show("result not asked", () =>
  JSON.stringify({
    toJSON() {
      return {
        a: { toJSON: () => "asked" },
        inner: probe("result"),
        toJSON() {
          log.push("twice");
          return 1;
        },
      };
    },
  }),
);
show("result is itself", () => JSON.stringify({ inner: probe("self"), toJSON() { return this; } }));
show("result undefined", () => JSON.stringify({ a: { inner: probe("u"), toJSON() {} } }));
show("replacer function", () =>
  JSON.stringify({ a: new Node1("rf") }, function (this: any, k, v) {
    log.push(k + ":" + typeof v + ":" + (this[k] === v));
    return v;
  }),
);
show("replacer gives toJSON", () =>
  JSON.stringify({ a: 1 }, (k, v) => (k === "a" ? new Node1("given") : v)),
);
show("replacer list", () => JSON.stringify(new Node1("rl"), ["v", "inner"]));
show("replacer list own", () => JSON.stringify(new Off("rlo"), ["v", "inner", "seen"]));
show("round trip", () => {
  const back = JSON.parse(JSON.stringify({ n: new Node1("rt"), o: new Off("rto") }));
  return Object.keys(back.n).join() + "|" + Object.keys(back.o).join() + back.o.inner.seen;
});
