// The Content-Type a body gives a Response, a Request and fetch() (Node's extractBody).
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

const url = "http://example.test/";
const post = (body: any, headers?: any) => new Request(url, { method: "POST", body, headers });
const type = (from: { headers: Headers }) => {
  const value = from.headers.get("content-type");
  return value === null ? null : value.replace(/boundary=.+$/, "boundary=<b>");
};
const makeForm = () => {
  const form = new FormData();
  form.append("a", "b");
  form.append("f", new File(["file body"], "f.txt", { type: "text/x" }));
  return form;
};
class Params extends URLSearchParams {}
class Form extends FormData {}
class TypedBlob extends Blob {}
const subForm = new Form();
subForm.append("s", "1");

const bodies: [string, () => any][] = [
  ["form", makeForm],
  ["form subclass", () => subForm],
  ["empty form", () => new FormData()],
  ["blob", () => new Blob(["x"], { type: "text/x" })],
  ["blob upper", () => new Blob(["x"], { type: "Text/X; A=B" })],
  ["blob untyped", () => new Blob(["x"])],
  ["blob subclass", () => new TypedBlob(["x"], { type: "text/sub" })],
  ["file", () => new File(["x"], "n", { type: "text/file" })],
  ["params", () => new URLSearchParams("a=1&b=c d")],
  ["params subclass", () => new Params("a=1")],
  ["string", () => "text"],
  ["empty string", () => ""],
  ["boxed string", () => new String("boxed")],
  ["number", () => 12],
  ["zero", () => 0],
  ["false", () => false],
  ["object", () => ({ toString: () => "object" })],
  ["array", () => [1, 2]],
  ["bytes", () => new Uint8Array([97, 98])],
  ["buffer", () => new Uint8Array([97, 98]).buffer],
  ["stream", () => new Response("s").body],
  ["null", () => null],
  ["undefined", () => undefined],
];
for (const [name, make] of bodies) {
  const response = new Response(make());
  const reflected = Reflect.construct(Response, [make()]);
  console.log(name, "|", type(response), "|", type(reflected));
  if (!name.includes("form")) console.log("  text", JSON.stringify(await response.text()));
  if (name !== "stream") console.log("  request", type(post(make())));
}

// The program's own header wins, even when it is empty.
for (const headers of [{ "content-type": "a/b" }, [["Content-Type", ""]], new Headers({ "Content-Type": "c/d" })] as any[]) {
  for (const make of [makeForm, bodies[3][1], bodies[8][1], bodies[10][1]]) {
    console.log("own", JSON.stringify(type(new Response(make(), { headers }))), JSON.stringify(type(post(make(), headers))));
  }
}
console.log("other header", type(new Response(makeForm(), { headers: { "x-a": "1" } })));
console.log("json", type(Response.json({ a: 1 })), type(Response.json(1, { headers: { "content-type": "j/k" } })));

// The boundary of the header is the one of the bytes.
async function describe(label: string, from: Response | Request) {
  const form = await from.formData();
  const file = form.get("f") as File;
  console.log(label, form.get("a"), file && [file.name, file.type, await file.text()].join());
}
await describe("response form", new Response(makeForm()));
await describe("request form", post(makeForm()));
const response = new Response(makeForm());
const copy = response.clone();
console.log("same type", copy.headers.get("content-type") === response.headers.get("content-type"));
await describe("clone", copy);
await describe("cloned", response);
await describe("request clone", post(makeForm()).clone());
await describe("request copy", new Request(post(makeForm())));
await describe("params", new Response(new URLSearchParams("a=1%202&f=")));
const wire = new Response(makeForm());
const boundary = wire.headers.get("content-type")!.split("boundary=")[1];
const bytes = await wire.text();
console.log("boundary", bytes.startsWith(`--${boundary}\r\n`), bytes.trimEnd().endsWith(`--${boundary}--`));
const blob = await new Response(new Blob(["x"], { type: "text/x" })).blob();
console.log("blob type", blob.type, blob.size);

// A Request made from a Request.
const source = post(new Blob(["x"], { type: "text/x" }));
console.log("copy", type(new Request(source)));
const typed = () => post("t", { "content-type": "k/v" });
console.log("copy new body", type(new Request(typed(), { body: new URLSearchParams("a=1") })));
console.log("copy new headers", type(new Request(typed(), { headers: {}, body: new URLSearchParams("a=1") })));

// fetch() sends the same type.
const server = createServer((req, res) => {
  const chunks: Buffer[] = [];
  req.on("data", (chunk) => chunks.push(chunk));
  req.on("end", () => {
    res.setHeader("content-type", req.headers["content-type"] ?? "none");
    res.end(Buffer.concat(chunks));
  });
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const at = `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
const send = (body: any, headers?: any) => fetch(at, { method: "POST", body, headers });
await describe("fetch form", await send(makeForm()));
await describe("fetch request", await fetch(post(makeForm()).url === url ? new Request(at, { method: "POST", body: makeForm() }) : at));
for (const [name, make] of bodies.slice(3)) {
  if (name === "stream") continue;
  const echoed = await send(make());
  console.log("fetch", name, type(echoed), JSON.stringify(await echoed.text()));
}
console.log("fetch own", type(await send(new URLSearchParams("a=1"), { "content-type": "a/b" })));
server.close();
