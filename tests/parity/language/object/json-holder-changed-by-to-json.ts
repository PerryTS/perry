// A toJSON can change the object that holds it: JSON.stringify reads each later member as it is
// when its turn comes. A member whose value is a callable proxy has no JSON text and is left out.
const kinds: [string, () => any][] = [["Map", () => new Map()], ["Error", () => new Error("e")], ["Object", () => ({})], ["Array", () => []]];
const modes: [string, (v: any) => string | undefined][] = [
  ["compact", (v) => JSON.stringify(v)], ["indent", (v) => JSON.stringify(v, null, 1)], ["function", (v) => JSON.stringify(v, (_, x) => x)], ["list", (v) => JSON.stringify(v, ["a", "b", "c"])],
  ["rows", (v) => JSON.stringify([{ a: 0, b: 0, c: 0 }, v])], ["rows of objects", (v) => JSON.stringify([{ a: {}, b: 0, c: {} }, v])],
];
let reads = 0;
const changes: [string, (holder: any) => void][] = [
  ["getter", (o) => Object.defineProperty(o, "b", { enumerable: true, get() { reads++; return 2; } })],
  ["getter of an object", (o) => Object.defineProperty(o, "b", { enumerable: true, get() { reads++; return { x: [1] }; } })],
  ["getter of undefined", (o) => Object.defineProperty(o, "b", { enumerable: true, get() { reads++; return undefined; } })],
  ["getter that deletes", (o) => Object.defineProperty(o, "b", { enumerable: true, get() { reads++; delete o.c; return 2; } })],
  ["hidden", (o) => Object.defineProperty(o, "b", { enumerable: false })],
  ["function", (o) => { o.b = () => 1; }], ["undefined", (o) => { o.b = undefined; }], ["symbol", (o) => { o.b = Symbol("s"); }],
  ["deleted", (o) => { delete o.b; }], ["value", (o) => { o.b = { y: 1 }; }],
  ["deleted and added", (o) => { delete o["b".slice()]; o.b = 5; }], ["deleted and added once", (o) => { if (o.b === 1) { delete o["b".slice()]; o.b = { y: 1 }; } }],
];
for (const [kind, make] of kinds) for (const [mode, stringify] of modes) {
  const out: string[] = [];
  for (const [name, change] of changes) {
    const holder: any = { a: make(), b: 1, c: 3 };
    Object.defineProperty(holder.a, "toJSON", { value: () => { change(holder); return 0; } });
    reads = 0;
    out.push(name + " " + stringify(holder)?.replace(/\s/g, "") + " " + reads);
  }
  console.log(kind, "|", mode, "|", out.join(" ; "));
}
const callable = new Proxy(() => 1, {});
const object = new Proxy({ x: 1 }, {});
for (const [mode, stringify] of modes) {
  const given = new Map(), from = (value: any): any => Object.defineProperty(new Map(), "toJSON", { value: () => value });
  console.log("proxy |", mode, "|", [{ a: from(callable), b: 1, c: 3 }, { a: callable, b: 1, c: 3 }, { a: 1, b: from(object), c: object }, { a: given, b: from(callable), c: callable }].map((v) => stringify(v)?.replace(/\s/g, "")).join(" ; "));
}
console.log("proxy | elements |", JSON.stringify([callable, Object.defineProperty(new Map(), "toJSON", { value: () => callable })]));
