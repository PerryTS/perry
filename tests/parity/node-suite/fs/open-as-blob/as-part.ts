// A blob from fs.openAsBlob or node:stream/consumers as a part of a Blob or
// File, as a FormData entry and as an object URL gives its bytes.
import { resolveObjectURL } from "node:buffer";
import { openAsBlob, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Readable } from "node:stream";
import { blob as consume } from "node:stream/consumers";

const file = join(tmpdir(), `as-part-${process.pid}.bin`);
writeFileSync(file, "hello file");
const typed: any = await openAsBlob(file, { type: "text/x" });
const untyped: any = await openAsBlob(file);
const consumed: any = await consume(Readable.from([Buffer.from("from a stream")]));

const show = async (label: string, make: () => any) => {
  try {
    const blob = make();
    console.log(label, "|", blob.constructor.name, blob.name, blob.size, blob.type, "|", await blob.text());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.message);
  }
};
const entry = (...rest: any[]) => {
  const form: any = new FormData();
  form.append("a", ...rest);
  return form.get("a");
};

await show("Blob", () => new Blob([typed]));
await show("Blob with a type", () => new Blob([typed], { type: "a/b" }));
await show("Blob of parts", () => new Blob(["<", typed, new Uint8Array([45]), untyped.slice(0, 5), 7 as any, ">"]));
await show("Blob of consumers.blob", () => new Blob([consumed]));
await show("File", () => new File([typed], "n.txt"));
await show("entry", () => entry(typed));
await show("entry with a name", () => entry(typed, "n.txt"));
await show("entry without a type", () => entry(untyped, "n.txt"));
await show("entry by set", () => {
  const form: any = new FormData();
  form.set("a", typed, "s.txt");
  return form.get("a");
});

const form: any = new FormData();
form.append("a", typed, "n.txt");
const sent = await new Response(form).text();
console.log("sent form", sent.includes('filename="n.txt"'), sent.includes("Content-Type: text/x"), sent.includes("\r\n\r\nhello file\r\n"));
const parsed: any = (await new Response(form).formData()).get("a");
await show("parsed form", () => parsed);

const url = URL.createObjectURL(typed);
const fetched = await fetch(url);
console.log("object URL", fetched.headers.get("content-type"), await fetched.text());
await show("resolveObjectURL", () => resolveObjectURL(url));
URL.revokeObjectURL(url);
console.log("revoked", resolveObjectURL(url));

const bytes = Buffer.from([0, 255, 128, 10]);
writeFileSync(file, bytes);
const binary = new Blob([(await openAsBlob(file)) as any]);
console.log("binary", Buffer.from(await binary.arrayBuffer()).equals(bytes));
// Many parts, so that the array of parts is collected and moved while read.
const many = new Blob(Array.from({ length: 3000 }, () => consumed));
console.log("many", many.size, (await many.text()).endsWith("from a stream"));
unlinkSync(file);
