// The encoding of a StringDecoder is a string or absent; any other kind of
// value is an unknown encoding.
import * as decoder from "node:string_decoder";
import { StringDecoder } from "node:string_decoder";

const kinds: [string, any][] = [
  ["absent", undefined], ["null", null], ["empty", ""], ["short", "hex"], ["upper case", "UTF-16LE"],
  ["long", "base64url"], ["unknown", "utf7"], ["unknown long", "an encoding that does not exist"],
  ["zero", 0], ["integer", 5], ["fraction", 0.1], ["negative fraction", -7.3], ["large", 1e300],
  ["NaN", NaN], ["true", true], ["false", false], ["bigint", 5n], ["symbol", Symbol("s")],
  ["object", {}], ["array", []], ["map", new Map()], ["arrow", () => 1],
];
const Value: any = (decoder as any)["StringDecoder"];
for (const [name, value] of kinds) {
  for (const [form, make] of [
    ["direct", () => new StringDecoder(value)],
    ["as a value", () => new Value(value)],
  ] as [string, () => any][]) {
    try {
      const made = make();
      console.log(name, form, "->", made.encoding, made.write(Buffer.from("abc")));
    } catch (e: any) {
      console.log(name, form, "->", e.name, e.code, e.message);
    }
  }
}
