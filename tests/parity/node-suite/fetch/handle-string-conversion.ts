// String(), a template and `+` run the program's own conversion methods on
// native objects, in the order of ToPrimitive.
import { createHash } from "node:crypto";
import { StringDecoder } from "node:string_decoder";

const make: [string, () => any][] = [
  ["Response", () => new Response("a")],
  ["Request", () => new Request("http://localhost/")],
  ["Headers", () => new Headers()],
  ["StringDecoder", () => new StringDecoder("hex")],
  ["Hash", () => createHash("sha256")],
];
const attempt = (run: () => unknown) => {
  try {
    return run();
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
};
const show = (label: string, o: any) =>
  console.log(label, attempt(() => String(o)), attempt(() => `${o}`), attempt(() => o + ""), attempt(() => [o].join()));

for (const [name, create] of make) {
  const own = create();
  own.toString = function (this: any) { return this === own ? "own" : "wrong this"; };
  show(name + " toString", own);

  const both = create();
  both.toString = () => ({});
  both.valueOf = () => 7;
  show(name + " valueOf", both);

  const exotic = create();
  exotic[Symbol.toPrimitive] = (hint: string) => "hint " + hint;
  show(name + " toPrimitive", exotic);

  const getter = create();
  Object.defineProperty(getter, "toString", { get: () => () => "from a getter" });
  show(name + " getter", getter);

  const none = create();
  none.toString = undefined;
  none.valueOf = 5;
  show(name + " none", none);
}
console.log(String(new Response("a")), `${new Headers()}`, String(new Request("http://localhost/")), String(new StringDecoder("hex")));
