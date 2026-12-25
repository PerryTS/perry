// A Symbol.toStringTag of a web object's own is the one Object.prototype.toString uses.
const text = (value: any) => Object.prototype.toString.call(value);
const makers: Record<string, () => any> = {
  Blob: () => new Blob(["a"]),
  File: () => new File(["a"], "name"),
  URL: () => new URL("http://a/"),
  URLSearchParams: () => new URLSearchParams("a=1"),
  Headers: () => new Headers(),
  Request: () => new Request("http://a/"),
  Response: () => new Response("a"),
  FormData: () => new FormData(),
  AbortSignal: () => new AbortController().signal,
  ReadableStream: () => new ReadableStream(),
  WritableStream: () => new WritableStream(),
  TransformStream: () => new TransformStream(),
};
for (const [name, make] of Object.entries(makers)) {
  const value = make();
  const read = () => {
    try { return text(value); } catch (error: any) { return error.name; }
  };
  const seen = [read()];
  Object.defineProperty(value, Symbol.toStringTag, { value: "Own", configurable: true });
  seen.push(read());
  Object.defineProperty(value, Symbol.toStringTag, { get() { return `Got${this === value}`; }, configurable: true });
  seen.push(read());
  Object.defineProperty(value, Symbol.toStringTag, { get() { throw new RangeError("tag"); }, configurable: true });
  seen.push(read());
  delete value[Symbol.toStringTag];
  seen.push(read());
  console.log(name, seen.join(" "));
}
class Tagged extends Blob { get [Symbol.toStringTag]() { return "Tagged"; } }
class Page extends URL { get [Symbol.toStringTag]() { return "Page"; } }
console.log(text(new Tagged([])), text(new Page("http://a/")));
