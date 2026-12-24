// A polyfill that names a constructor in a store that never runs: `new X` reads
// the global object and must still build a working built-in.
const g: any = globalThis;
if (!g.FormData) g.FormData = class {};
if (!g.Headers) g.Headers = class {};
if (!g.Response) g.Response = class {};
if (!g.Request) g.Request = class {};
if (!g.Blob) g.Blob = class {};
if (!g.File) g.File = class {};
if (!g.URLSearchParams) g.URLSearchParams = class {};
if (!g.AbortController) g.AbortController = class {};

const form = new FormData();
form.append("a", "b");
form.append("a", "c");
form.set("d", "e");
console.log(form.get("a"), form.getAll("a"), form.has("d"), [...form].length);
console.log(form instanceof FormData, new globalThis.FormData().has("a"));
form.delete("a");
console.log([...form.keys()]);
const back = await new Request("http://a.b/", { method: "POST", body: form }).formData();
console.log(back.get("d"));

const Held = FormData;
const held = new Held();
held.append("k", "v");
console.log(held.get("k"));
const built = Reflect.construct(FormData, []);
built.append("k", "w");
console.log(built.get("k"));

console.log(new Headers({ a: "1" }).get("a"));
console.log(new Response("x", { status: 201 }).status);
console.log(await new Request("http://a.b/", { method: "POST", body: "z" }).text());
console.log(await new Blob(["ab"]).text(), new File(["ab"], "n").name);
console.log(new URLSearchParams("a=1").get("a"), new AbortController().signal.aborted);
