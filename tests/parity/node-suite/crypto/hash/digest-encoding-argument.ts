// digest() converts a truthy encoding argument to a string, as `${encoding}`.
import { createHash, createHmac, hash } from "node:crypto";

const encodings: [string, () => any][] = [
  ["undefined", () => undefined],
  ["null", () => null],
  ["0", () => 0],
  ["NaN", () => NaN],
  ["false", () => false],
  ["empty", () => ""],
  ["true", () => true],
  ["1", () => 1],
  ["1n", () => 1n],
  ["nope", () => "nope"],
  ["HEX", () => "HEX"],
  ["buffer", () => "buffer"],
  ["[buffer]", () => ["buffer"]],
  ["symbol", () => Symbol("x")],
  ["boxed symbol", () => Object(Symbol("x"))],
  ["function", () => () => 1],
  ["object", () => ({})],
  ["[]", () => []],
  ["[hex]", () => ["hex"]],
  ["[hex, hex]", () => ["hex", "hex"]],
  ["String", () => new String("hex")],
  ["Buffer", () => Buffer.from("hex")],
  ["toString", () => ({ toString: () => "base64" })],
  ["toPrimitive", () => ({
    [Symbol.toPrimitive](hint: string) {
      console.log("hint", hint);
      return "hex";
    },
  })],
  ["a throwing toString", () => ({
    toString() {
      throw new RangeError("mine");
    },
  })],
  ["no toString", () => Object.create(null)],
  ["toString of an object", () => ({ toString: () => ({}), valueOf: () => ({}) })],
  ["{ outputEncoding }", () => ({ outputEncoding: "base64" })],
  ["{ outputLength }", () => ({ outputLength: 4 })],
];
const show = (value: any) =>
  typeof value === "string" ? JSON.stringify(value) : `${value.constructor.name} ${value.toString("hex")}`;
function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, show(run()));
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

for (const [name, make] of encodings) {
  attempt(`hash ${name}`, () => createHash("md5").update("a").digest(make()));
  const digest: any = createHash("md5").update("a");
  attempt(`hash in a variable ${name}`, () => digest.digest(make()));
  const mac: any = createHmac("md5", "k").update("a");
  attempt(`hmac ${name}`, () => mac.digest(make()));
  attempt(`hmac again ${name}`, () => mac.digest(make()));
  const finished: any = createHmac("md5", "k").update("a");
  finished.digest();
  attempt(`finished hmac ${name}`, () => finished.digest(make()));
}

for (const [name, make] of [
  ["hash", () => createHash("md5").update("a")],
  ["hmac", () => createHmac("md5", "k").update("a")],
] as [string, () => any][]) {
  const digest = make();
  attempt(`${name} symbol`, () => digest.digest(Symbol("x")));
  attempt(`${name} is usable after the throw`, () => digest.digest("hex"));
}

const used: any = createHash("md5");
used.digest();
attempt("a used hash does not ask for the encoding", () =>
  used.digest({
    toString() {
      console.log("asked");
      return "hex";
    },
  }),
);
attempt("one-shot name", () => (hash as any)("md5", "a", "base64"));
attempt("one-shot options", () => (hash as any)("md5", "a", { outputEncoding: "base64" }));
