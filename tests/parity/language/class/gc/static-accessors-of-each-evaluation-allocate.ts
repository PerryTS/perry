// Each evaluation of a class owns its static accessors. Their closures, and
// what they capture, are reached while the getters allocate.
const S = Symbol("s");
const make = (tag: string) => class {
  static #seen: string[] = [];
  static get name2() { return [tag, "x".repeat(20) + tag].join("-"); }
  static get [S]() { return { tag: tag + tag }; }
  static get ["get" + tag]() { this.#seen.push(tag + this.#seen.length); return this.#seen.join(); }
  static set put(v: string) { this.#seen.push(v + tag); }
};
const made: any[] = [];
for (let i = 0; i < 12; i++) made.push(make("t" + i));
let line = "";
for (let i = 0; i < made.length; i++) {
  const C = made[i];
  const next = made[(i + 1) % made.length];
  C.put = "p";
  const own = Object.getOwnPropertyDescriptor(C, "name2")!.get!;
  line += [own.call(next), C.name2, C[S].tag, C["gett" + i], Reflect.get(C, S, next).tag, own.name].join() + "\n";
  delete C.name2;
  line += String(C.name2) + Object.keys(Object.getOwnPropertyDescriptors(next)).length + "\n";
}
console.log(line);

function shadowed(a: any, read = () => a) { var a: any; const first = a; a = { text: "own".repeat(8) }; return [first.text, a.text, read().text].join(); }
for (let i = 0; i < 6; i++) console.log(shadowed({ text: "parameter" + i }));

for (let i = 0; i < 6; i++) {
  const e: any = new Error("first" + i, { cause: { i } });
  Object.seal(e);
  e.message = "second".repeat(3) + i;
  e.cause = { i: i + 1 };
  const sparse: any = [{ i }];
  sparse[4294967294] = { i: i + 2 };
  const copy: any = { ...sparse };
  console.log(e.message, e.cause.i, copy[0].i, copy[4294967294].i);
}
