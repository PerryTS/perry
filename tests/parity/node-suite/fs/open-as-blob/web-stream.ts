// The stream of a blob from fs.openAsBlob is a web stream, in a program that
// names no web stream class, and reads the file in chunks.
import { appendFileSync, mkdtempSync, openAsBlob, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = mkdtempSync(join(tmpdir(), "open-as-blob-"));
const file = join(dir, "data.bin");
const content = Buffer.alloc(200000, "abcdefg");
writeFileSync(file, content);

const blob: any = await openAsBlob(file, { type: "x/y" });
console.log(String(blob), String(blob.slice(1, 5)), blob.size, blob.type);
const tagged = blob.slice(0, 1);
Object.defineProperty(tagged, Symbol.toStringTag, { value: "Custom" });
console.log(String(tagged), Object.prototype.toString.call(tagged), Object.prototype.toString.call(blob));
const stream: any = blob.stream();
const members = ["cancel", "getReader", "pipeThrough", "pipeTo", "tee", "values"];
console.log(String(stream), stream.constructor.name, stream.locked, members.map((name) => typeof stream[name]).join());

async function read(source: any) {
  const chunks: Buffer[] = [];
  try {
    for await (const chunk of source) chunks.push(Buffer.from(chunk));
  } catch (error: any) {
    return error.name;
  }
  return [chunks.map((chunk) => chunk.length).join(), Buffer.concat(chunks)] as const;
}
const same = (result: any, expected: Buffer) => `${result[0]} ${result[1].equals(expected)}`;
console.log(same(await read(stream), content));
console.log(same(await read(blob.slice(10, 70000).stream()), content.subarray(10, 70000)));
const [left, right] = blob.stream().tee();
const [first, second] = await Promise.all([read(left), read(right)]);
console.log(same(first, content), same(second, content));

const reader = blob.stream().getReader({ mode: "byob" });
const { value, done } = await reader.read(new Uint8Array(10));
console.log(Buffer.from(value).toString(), done);
await reader.cancel();

const before = blob.stream();
appendFileSync(file, "x");
console.log(await read(before), await blob.text().catch((error: any) => error.name));
writeFileSync(file, "");
console.log(same(await read((await openAsBlob(file)).stream()), Buffer.alloc(0)));
rmSync(dir, { recursive: true });
