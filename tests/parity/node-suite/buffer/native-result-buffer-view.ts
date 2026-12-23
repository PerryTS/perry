// A new view over the buffer of a typed array or Buffer that a native function
// returned shares its bytes.
import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

const file = fileURLToPath(import.meta.url);
const sum = (bytes: any, from: number, count: number) => {
  let total = 0;
  for (let i = 0; i < count; i++) total += bytes[from + i];
  return total;
};
const output = (text: string) => execFileSync("node", ["-e", `process.stdout.write(${JSON.stringify(text)})`]);
{
  const value = output("hello");
  const all = new Uint8Array(value.buffer);
  console.log("execFileSync", all[value.byteOffset], sum(all, value.byteOffset, value.length));
}
{
  const value = spawnSync("node", ["-e", "process.stdout.write('hello')"]).stdout;
  const all = new Uint8Array(value.buffer);
  console.log("spawnSync", all[value.byteOffset], sum(all, value.byteOffset, value.length));
}
{
  const value = readFileSync(file);
  const all = new Uint8Array(value.buffer);
  console.log("readFileSync", all[value.byteOffset], sum(all, value.byteOffset, value.length) === sum(value, 0, value.length));
}
{
  const value: any = realpathSync(file, { encoding: "buffer" } as any);
  const all = new Uint8Array(value.buffer);
  console.log("realpathSync", all[value.byteOffset]);
}
{
  const value: any = await (new Blob(["hello"]) as any).bytes();
  const all = new Uint8Array(value.buffer);
  console.log("Blob.bytes", all[0], new DataView(value.buffer).getUint8(1));
}
{
  const value: any = await (new Response("hello") as any).bytes();
  const all = new Uint8Array(value.buffer);
  console.log("Response.bytes", all[0], new DataView(value.buffer).getUint8(1));
}
// Pooled Buffers start past 0 in a longer buffer.
{
  const pad = Buffer.from("pad");
  const value = Buffer.concat([output("abcdef")]);
  const all = new Uint8Array(value.buffer);
  const part = new Uint8Array(value.buffer, value.byteOffset, value.length);
  console.log("pool", pad.length, all.length > value.length, all[value.byteOffset], part[0], part.length);
}
// Views and copies made from such a view.
{
  const value = output("abcdef");
  const tail = value.subarray(2, 6);
  const all = new Uint8Array(tail.buffer);
  all[tail.byteOffset] = 7;
  console.log("subarray", value[2], tail[0], tail.length);
}
{
  const value = output("abcdef");
  const shared = value.slice(2, 6);
  const copy = Uint8Array.prototype.slice.call(value, 2, 6);
  const sharedAll = new Uint8Array(shared.buffer);
  const copyAll = new Uint8Array(copy.buffer);
  sharedAll[shared.byteOffset] = 8;
  copyAll[copy.byteOffset] = 9;
  console.log("slice", value[2], shared[0], copy[0]);
}
{
  const value: any = await (new Blob(["hello"]) as any).bytes();
  const copy = structuredClone(value);
  const all = new Uint8Array(copy.buffer);
  all[0] = 1;
  console.log("structuredClone", value[0], copy[0], all.length);
}
{
  const value: any = await (new Blob(["hello"]) as any).bytes();
  const before = new Uint8Array(value.buffer);
  const moved: any = structuredClone(value, { transfer: [value.buffer] });
  const all = new Uint8Array(moved.buffer);
  console.log("transfer list", before.length, before[0], value.length, value[0], all[0], all.length);
}
{
  const value: any = await (new Response("hello") as any).bytes();
  const before = new Uint8Array(value.buffer);
  const moved = value.buffer.transfer(8);
  const all = new Uint8Array(moved);
  console.log("transfer", value.buffer.detached, before.length, before[0], value[0], all[0], all.length);
}
