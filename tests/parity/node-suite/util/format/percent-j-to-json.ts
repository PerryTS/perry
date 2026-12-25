// `%j` is JSON.stringify( argument ) (node's tryStringify): toJSON, getters and traps
// answer as there; only the circular-structure TypeError prints [Circular], every
// other throw reaches the caller.
import * as util from "node:util";

function show(label: string, f: () => string): void {
  let out: string;
  try {
    out = f();
  } catch (e: any) {
    out = "threw " + (e instanceof Error ? e.name + ": " + e.message.split("\n")[0] : String(e));
  }
  console.log(label, out);
}
const cyc: any = { a: 1 };
cyc.self = cyc;
class Holder {
  g: any = globalThis;
}
class N {
  h = new Holder();
  v = 1;
  toJSON(key?: any): any {
    return { v: this.v, key };
  }
}
console.log("n=%j", new N());
show("class", () => util.format("%j", new N()));
show("cycle behind toJSON", () => util.format("%j", { cyc, toJSON: () => ({ ok: true }) }));
show("nested", () => util.format("%j|%j", { a: new N() }, [new N()]));
show("cycle", () => util.format("%j", cyc));
show("array cycle", () => {
  const a: any[] = [1];
  a.push({ a });
  return util.format("<%j>", a);
});
show("cycle from toJSON", () => util.format("%j", { toJSON: () => cyc }));
show("cycle from a getter", () => {
  const o: any = {
    get x() {
      return o;
    },
  };
  return util.format("%j", o);
});
show("not enumerable", () => {
  const o: any = { a: 1 };
  Object.defineProperty(o, "self", { value: o, enumerable: false });
  return util.format("%j", o);
});
show("shared, no cycle", () => {
  const s = { s: 1 };
  return util.format("%j", [s, s, { s }]);
});
show("toJSON throws", () => util.format("%j", { toJSON() { throw new RangeError("mine"); } }));
show("toJSON throws a string", () => util.format("%j", { toJSON() { throw "text"; } }));
show("toJSON throws null", () => util.format("%j", { toJSON() { throw null; } }));
show("toJSON throws undefined", () => util.format("%j", { toJSON() { throw undefined; } }));
show("toJSON throws a TypeError", () => util.format("%j", { toJSON() { throw new TypeError("other"); } }));
show("same message", () =>
  util.format("%j", { toJSON() { throw new TypeError("Converting circular structure to JSON\nmore"); } }),
);
show("same message, other name", () =>
  util.format("%j", { toJSON() { throw new Error("Converting circular structure to JSON"); } }),
);
show("getter throws", () => util.format("%j", { get x() { throw new Error("get"); } }));
show("bigint", () => util.format("%j", { b: 1n }));
show("proxy trap throws", () =>
  util.format("%j", new Proxy({}, { ownKeys() { throw new Error("trap"); } })),
);
show("after a throw", () => util.format("%j %j", cyc.a, { again: { cyc: 1 } }));
show("primitives", () => util.format("%j %j %j %j %j", 1, "s", null, true, NaN));
show("undefined", () => util.format("%j", undefined));
show("function", () => util.format("%j", () => 1));
show("symbol", () => util.format("%j", Symbol("s")));
show("toJSON gives undefined", () => util.format("%j", { toJSON() {} }));
show("date", () => util.format("%j", new Date(0)));
show("extra", () => util.format("%j", new N(), "rest"));
try {
  console.log("%j", { toJSON() { throw new Error("out of console.log"); } });
} catch (e: any) {
  console.log("caught", e.message);
}
