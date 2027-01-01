// Buffer.from reads a Proxy through its traps.
const run = (name: string, f: () => any) => {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e.name, e.code); }
};
const any = (v: unknown) => v as any;
run("array", () => Buffer.from(new Proxy([1, 2], {})).toString("hex"));
run("nested", () => Buffer.from(new Proxy(new Proxy([1, 2, 300], {}), {})).toString("hex"));
run("get trap", () => Buffer.from(new Proxy([1, 2], { get: (t: any, k) => (k === "1" ? 9 : t[k]) })).toString("hex"));
run("array-like", () => Buffer.from(any(new Proxy({ length: 2, 0: 5, 1: 6 }, {}))).toString("hex"));
run("valueOf", () => Buffer.from(any(new Proxy({ valueOf: () => "abc" }, {}))).toString());
run("toPrimitive", () => Buffer.from(any(new Proxy({ [Symbol.toPrimitive]: () => "xyz" }, {}))).toString());
run("plain object", () => Buffer.from(any(new Proxy({}, {}))));
run("trap that throws", () => Buffer.from(new Proxy([1], { get() { throw new RangeError("mine"); } })));
