// The operations of Request.prototype and Response.prototype reached as values:
// each runs its own body on `this`, a native object or a subclass instance.
async function outcome(run: () => unknown): Promise<string> {
  let result: unknown;
  try {
    result = run();
  } catch (e: any) {
    return "threw " + e.name;
  }
  try {
    return "gave " + String(await result);
  } catch (e: any) {
    return "rejected " + e.name;
  }
}

const req = () => new Request("http://localhost/", { method: "POST", body: '{"a":1}' });
const res = () => new Response('{"a":1}');

const text = Response.prototype.text;
console.log(await text.call(res()), await Request.prototype.text.call(req()));
console.log((await Response.prototype.json.call(res())).a, (await Request.prototype.json.call(req())).a);
console.log((await Response.prototype.arrayBuffer.call(res())).byteLength, (await Request.prototype.arrayBuffer.call(req())).byteLength);
console.log((await (Response.prototype as any).bytes.call(res())).length, (await (Request.prototype as any).bytes.call(req())).length);
console.log((await Response.prototype.blob.call(res())).size, (await Request.prototype.blob.call(req())).size);
console.log(await Response.prototype.clone.call(res()).text(), await Request.prototype.clone.call(req()).text());
const form = "k=v";
const headers = { "content-type": "application/x-www-form-urlencoded" };
console.log((await Response.prototype.formData.call(new Response(form, { headers }))).get("k"), (await Request.prototype.formData.call(new Request("http://localhost/", { method: "POST", body: form, headers }))).get("k"));

// A subclass instance carries its native object beside it.
class Reply extends Response {
  text(): Promise<string> { return super.text().then((t) => "sub " + t); }
}
class Plain extends Response {}
console.log(await text.call(new Reply("hi")), await new Reply("hi").text(), await new Plain("hi").text());
class Ask extends Request {}
console.log(await Request.prototype.text.call(new Ask("http://localhost/", { method: "POST", body: "q" })), await new Ask("http://localhost/", { method: "POST", body: "q" }).text());

// A method of the same name on the receiver is never run.
const fake: any = { text() { return "user code ran"; }, clone() { return "user code ran"; }, json() { return "user code ran"; } };
console.log(await outcome(() => text.call(fake)), await outcome(() => Response.prototype.clone.call(fake)), await outcome(() => Request.prototype.json.call(fake)));
console.log(await outcome(() => Request.prototype.text.call(res() as any)), await outcome(() => text.call(undefined as any)), await outcome(() => text.call(262144 as any)));
const used = res();
await text.call(used);
console.log(await outcome(() => text.call(used)), await outcome(() => Response.prototype.clone.call(used)));

for (const proto of [Request.prototype, Response.prototype] as any[]) {
  const names = ["clone", "blob", "arrayBuffer", "text", "json", "formData", "bytes"];
  console.log(names.map((n) => { const d: any = Object.getOwnPropertyDescriptor(proto, n); return d.value.name + d.value.length + d.enumerable + d.writable + d.configurable; }).join(" "));
}
Object.defineProperty(text, "name", { value: "clone" });
console.log(await text.call(res()));
