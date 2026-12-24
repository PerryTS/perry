// `parse` reads a string and answers an empty object for anything else;
// `unescapeBuffer` converts its argument, or hands it to `Buffer.from`.
import * as querystring from "node:querystring";

class Point { static a = 1; x = 1; }
const kinds: [string, () => any][] = [
  ["string", () => "a=1&b=%32"],
  ["short string", () => "a=1"],
  ["empty string", () => ""],
  ["not ascii", () => "é=ü"],
  ["undefined", () => undefined],
  ["null", () => null],
  ["true", () => true],
  ["integer", () => 5],
  ["fraction", () => 0.1],
  ["negative", () => -7.3],
  ["large", () => 1e300],
  ["NaN", () => NaN],
  ["negative zero", () => -0],
  ["bigint", () => 12345678901234567890n],
  ["symbol", () => Symbol("a=1")],
  ["object", () => ({ a: 1 })],
  ["empty object", () => ({})],
  ["with toString", () => ({ toString: () => "a=%31+" })],
  ["encoded string object", () => new String("a=%31+")],
  ["array with encoded text", () => ["%31+", 2]],
  ["instance", () => new Point()],
  ["array", () => [1, 2]],
  ["function", () => () => 1],
  ["class", () => Point],
  ["map", () => new Map([[1, 2]])],
  ["regexp", () => /a/],
  ["promise", () => Promise.resolve(1)],
  ["buffer", () => Buffer.from("a=1")],
  ["string object", () => new String("a=1")],
  ["proxy", () => new Proxy({ a: 1 }, {})],
  ["headers", () => new Headers({ a: "1" })],
  ["search params", () => new URLSearchParams("a=1")],
];
const attempt = (what: string, f: () => string) => {
  let result: string;
  try { result = f(); } catch (e: any) { result = "throws " + e.name + " " + e.code; }
  console.log(what + " | " + result);
};
for (const [name, make] of kinds) {
  attempt("parse " + name, () => JSON.stringify(querystring.parse(make())));
  attempt("decode " + name, () => JSON.stringify((querystring as any)["decode"](make(), ";", ":")));
  attempt("options " + name, () => JSON.stringify(querystring.parse("a=1&b=2", undefined, undefined, make())));
  attempt("unescapeBuffer " + name, () => querystring.unescapeBuffer(make()).toString("hex"));
  attempt("unescapeBuffer spaces " + name, () => (querystring as any).unescapeBuffer(make(), true).toString("hex"));
}
for (const length of [3, 1, -1, NaN, 1e17]) {
  const value = { length, toString: () => "%41b" };
  attempt("unescapeBuffer length " + length, () => querystring.unescapeBuffer(value as any).toString("hex"));
}
