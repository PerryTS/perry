// A blob from fs.openAsBlob or node:stream/consumers as the body of a Response
// or Request gives its bytes and its type, or the read error of its file.
import { openAsBlob, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Readable } from "node:stream";
import { blob as consume } from "node:stream/consumers";

const file = join(tmpdir(), `as-body-${process.pid}.bin`);
writeFileSync(file, "hello file");
const typed: any = await openAsBlob(file, { type: "text/x" });
const untyped: any = await openAsBlob(file);

const show = async (label: string, make: () => any) => {
  try {
    const body = make();
    console.log(label, "|", body.headers.get("content-type"), "|", await body.text());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.message);
  }
};
const request = (body: any, headers = {}) => new Request("http://a/", { method: "POST", body, headers });
const consumed: any = await consume(Readable.from([Buffer.from("from a stream")]));
const Indirect: any = [Response][0];

await show("Response", () => new Response(typed));
await show("Response without a type", () => new Response(untyped));
await show("Response slice", () => new Response(typed.slice(6)));
await show("Response with a header", () => new Response(typed, { headers: { "content-type": "a/b" } }));
await show("Response through a value", () => new Indirect(typed));
await show("Request", () => request(typed));
await show("Request without a type", () => request(untyped));
await show("Request with a header", () => request(typed, { "content-type": "a/b" }));
await show("consumers.blob", () => new Response(consumed));

// A body asks the blob for its type, and not for its bytes.
const replaced = async (label: string, blob: any) => {
  const get = () => {
    throw new Error("read by the body");
  };
  for (const name of ["bytes", "arrayBuffer", "text", "slice"]) {
    Object.defineProperty(blob, name, { get });
  }
  Object.defineProperty(blob, "type", { value: "text/replaced" });
  await show(label, () => new Response(blob));
};
await replaced("replaced members, file", await openAsBlob(file, { type: "text/y" }));
await replaced("replaced members, bytes", await consume(Readable.from([Buffer.from("kept")])));

const again = await new Response(typed).blob();
console.log("Response.blob", again.size, again.type);
const bytes = Buffer.from([0, 255, 128, 10]);
writeFileSync(file, bytes);
const binary = new Response((await openAsBlob(file)) as any);
console.log("binary", Buffer.from(await binary.arrayBuffer()).equals(bytes));
await show("changed file", () => new Response(typed));
unlinkSync(file);
