// JSON.stringify calls a toJSON that a Map, a Set, a Promise or an Error gets from its class, from
// a replaced prototype or from the prototype of all of its kind, and one that a getter returns.
class JsonMap extends Map { toJSON() { return [...this]; } }
class Deeper extends JsonMap {}
class JsonSet extends Set { toJSON() { return [...this]; } }
class JsonPromise extends Promise<any> { toJSON() { return "promise"; } }
class JsonError extends Error { toJSON() { return this.message; } }
const forms = (make: () => any): string => [
  JSON.stringify(make()), JSON.stringify({ a: make(), b: [make()] }), JSON.stringify({ a: make() }, null, 1), JSON.stringify({ a: make() }, (_, v) => v),
  JSON.stringify({ a: make() }, ["a"]), JSON.stringify([{ v: 1, w: 1 }, { v: make(), w: 2 }, { v: make(), w: make() }]),
].join(" ");
const classes: [string, () => any][] = [
  ["Map", () => new JsonMap([[1, 2]])], ["subclass", () => new Deeper([[1, 2]])], ["Set", () => new JsonSet([1])],
  ["Promise", () => new JsonPromise((done) => done(1))], ["Error", () => new JsonError("e")],
];
for (const [kind, make] of classes) console.log("class |", kind, "|", forms(make));
const kinds: [string, () => any][] = [["Map", () => new Map([[1, 2]])], ["Set", () => new Set([1])], ["Promise", () => Promise.resolve(1)], ["Error", () => new Error("e")]];
for (const [kind, make] of kinds) {
  const changed = (change: (o: any) => void) => () => { const o = make(); change(o); return o; };
  console.log("getter |", kind, "|", forms(changed((o) => Object.defineProperty(o, "toJSON", { get() { return () => "got"; } }))));
  if (kind !== "Promise") {
    console.log("replaced |", kind, "|", forms(changed((o) => Object.setPrototypeOf(o, { toJSON() { return "linked"; } }))));
    console.log("null |", kind, "|", forms(changed((o) => Object.setPrototypeOf(o, null))));
  }
  if (kind === "Error") continue;
  const proto = Object.getPrototypeOf(make());
  proto.toJSON = () => "all";
  const given = forms(make);
  delete proto.toJSON;
  console.log("all |", kind, "|", given, "|", forms(make));
}
