import * as fs from "node:fs";
import { Buffer } from "node:buffer";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_open_as_blob_sync-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const file = ROOT + "/file.txt";
fs.writeFileSync(file, "hello sync blob");

console.log("shape:", typeof fs.openAsBlobSync, fs.openAsBlobSync.length, fs.openAsBlobSync.name);

const blob = fs.openAsBlobSync(file, { type: "Text/Plain" });
console.log("returns blob:", blob instanceof Blob, blob instanceof Promise);
console.log("blob:", blob.size, JSON.stringify(blob.type));
console.log("text:", await blob.text());
console.log("bytes:", Buffer.from(await blob.bytes()).toString());
const slice = blob.slice(6, 10, "x/y");
console.log("slice:", slice.size, slice.type, await slice.text());

const plain = fs.openAsBlobSync(new URL("file://" + file));
console.log("url path:", plain.size, JSON.stringify(plain.type), await plain.text());
const fromBuffer = fs.openAsBlobSync(Buffer.from(file));
const extra = (fs.openAsBlobSync as any)(file, {}, console.log("extra argument evaluated"));
console.log("extra argument:", extra.size);
console.log("buffer path:", fromBuffer.size);

const mutated = fs.openAsBlobSync(file);
fs.writeFileSync(file, "changed content!");
console.log("size stays:", mutated.size);
try {
  await mutated.text();
  console.log("mutated text ok");
} catch (e: any) {
  console.log("mutated text reject:", e.name);
}

function reportThrow(label: string, fn: () => unknown) {
  try {
    const value: any = fn();
    console.log(label, "ok", value instanceof Blob);
  } catch (e: any) {
    console.log(label, "throw", e.name, e.code, e.message.replace(ROOT, "<root>"));
  }
}

reportThrow("missing", () => fs.openAsBlobSync(ROOT + "/missing.txt"));
reportThrow("bad path", () => fs.openAsBlobSync(1 as never));
reportThrow("no path", () => (fs.openAsBlobSync as any)());
reportThrow("bad options", () => fs.openAsBlobSync(file, null as never));
reportThrow("bad type", () => fs.openAsBlobSync(file, { type: 1 } as never));
reportThrow("bad type before missing", () =>
  fs.openAsBlobSync(ROOT + "/missing.txt", { type: false } as never));
