// The names and values of headers are byte strings: a character above 0xff is
// refused, in the units of UTF-16.
const attempt = async (name: string, call: () => unknown) => {
  try {
    console.log(name, JSON.stringify(await call()));
  } catch (error: any) {
    console.log(name, error.name, error.message);
  }
};
for (const value of ["\u0100", "a\u20acb", "\u00ff", "\u00e9\u{1f600}"]) {
  await attempt("set", () => {
    const headers = new Headers();
    headers.set("x", value);
    return headers.get("x");
  });
  await attempt("append", () => new Headers().append("x", value));
  await attempt("object", () => new Headers({ x: value }).get("x"));
  await attempt("pairs", () => new Headers([["x", value]]).get("x"));
  await attempt("request", () => new Request("http://a/", { headers: { x: value } }).headers.get("x"));
  await attempt("response", () => new Response("", { headers: { x: value } }).headers.get("x"));
}
await attempt("fetch", () => fetch("http://127.0.0.1:1/", { headers: { x: "\u0100" } }));
const name = "\u0100";
await attempt("name set", () => new Headers().set(name, "v"));
await attempt("name get", () => new Headers().get(name));
await attempt("name has", () => new Headers().has(name));
await attempt("name delete", () => new Headers().delete(name));
await attempt("name object", () => new Headers({ [name]: "v" }));
await attempt("status text", () => new Response("", { statusText: "\u0100" }));
// The fields of an object are added one after the other.
await attempt("object again", () => new Headers({ A: "1", a: "2" }).get("a"));
await attempt("object refused", () => new Headers({ x: "a\nb" }));
