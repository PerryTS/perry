// A [util.inspect.custom] a program puts on a native object replaces its text,
// and %s inspects a native object at depth 0.
import { format, inspect } from "node:util";

const kinds: [string, () => any][] = [
  ["Response", () => new Response(null)],
  ["Request", () => new Request("http://example.com/")],
  ["Headers", () => new Headers({ a: "1" })],
  ["Blob", () => new Blob(["x"])],
  ["File", () => new File(["x"], "n", { lastModified: 1 })],
  ["FormData", () => new FormData()],
  ["ReadableStream", () => new ReadableStream()],
];
for (const [name, make] of kinds) {
  console.log(name, format("%s", make()));
  const value = make();
  value[inspect.custom] = function (this: any, depth: number) {
    // Allocates, so the formatter's own references have to survive a collection.
    const filler = Array.from({ length: 200 }, (_, i) => ({ i, s: "x" + i }));
    return `${name} hook ${depth} ${this === value} ${filler.length}`;
  };
  console.log(value);
  console.log({ value, a: { value } }, [value]);
  console.log(format("%s|%o", value, value));
  console.log(inspect(value, { customInspect: false }).includes("hook"));
}

const response: any = new Response(null);
response[inspect.custom] = () => ({ z: 1 });
console.log(response, { response });

const target: any = new Response(null);
target[inspect.custom] = function (this: any) {
  return "proxied " + (this === proxy);
};
const proxy = new Proxy(target, {});
console.log(proxy, { proxy });

console.log(format("%s|%s", new WritableStream(), new TransformStream()));
