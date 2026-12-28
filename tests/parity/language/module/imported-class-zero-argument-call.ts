// A call without arguments on an instance of a class imported from a node:
// module calls the method. It does not give the method itself.
import { Blob, File } from "node:buffer";
import { Blob as Renamed } from "buffer";

const b = new Blob(["hi"], { type: "text/plain" });
const text = await b.text();
console.log("text:", text);
const other = await b.text();
console.log("another name:", other);
console.log("arrayBuffer:", (await b.arrayBuffer()).byteLength);
console.log("bytes:", (await b.bytes()).join());
console.log("slice:", b.slice().size, await b.slice(1).text(), await b.slice(0, 1, "x/y").text());
console.log("fields:", b.size, b.type);

const f = new File(["data"], "hello.txt", { lastModified: 17 });
console.log("File:", await f.text(), (await f.arrayBuffer()).byteLength, (await f.bytes()).length, f.name, f.lastModified);

let first = true;
for await (const chunk of b.stream()) {
  console.log("stream:", first, chunk.length);
  first = false;
}
const reader = b.stream().getReader();
console.log("reader:", (await reader.read()).value?.join(), (await reader.read()).done);

const renamed = new Renamed(["renamed"]);
console.log("renamed:", await renamed.text());
console.log("inline:", await new Blob(["inline"]).text());

let assigned;
assigned = new Blob(["assigned"]);
console.log("assigned:", await assigned.text());

export const exported = new Blob(["exported"]);
console.log("exported:", await exported.text());

async function inFunction(parts: string[]) {
  const local = new Blob(parts);
  const text = await local.text();
  const nested = async () => (await local.text()) + (await b.text());
  return [text, await nested(), typeof local.text()];
}
console.log("function:", (await inFunction(["a", "b"])).join());

class Holder {
  blob = new Blob(["field"]);
  read() {
    return this.blob.text();
  }
}
console.log("field:", await new Holder().read());

b.text().then((v) => console.log("then:", v));
console.log("is a promise:", b.text() instanceof Promise);
await null;

// The member read is still a read, and an own or replaced member is what runs.
const method = b.text;
console.log("read:", typeof method, method === Blob.prototype.text, await method.call(b), await b["text"](), await b?.text());
const own: any = new Blob(["own"]);
own.text = () => "mine";
own.count = 3;
console.log("own:", own.text(), own.count);
try {
  own.count();
} catch (e: any) {
  console.log("not callable:", e instanceof TypeError);
}
try {
  own.missing();
} catch (e: any) {
  console.log("missing:", e instanceof TypeError);
}

// The global classes and the other body readers.
const g = new globalThis.Blob(["global"]);
console.log("global:", await g.text());
const response = new Response("body");
console.log("Response:", await response.text());
console.log("Response json:", (await new Response("[1,2]").json()).length);
const request = new Request("http://localhost/", { method: "POST", body: "[3]" });
console.log("Request:", (await request.json())[0]);
