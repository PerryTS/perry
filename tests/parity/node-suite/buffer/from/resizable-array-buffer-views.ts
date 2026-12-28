import { Buffer } from "node:buffer";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

// A Buffer over a resizable ArrayBuffer follows every resize, as a Uint8Array does.
const show = (label: string, f: () => unknown) => {
  try {
    console.log(label, f());
  } catch (e: any) {
    console.log(label, e.name, e.code);
  }
};
const resizable = (length: number, maxByteLength: number): any =>
  new (ArrayBuffer as any)(length, { maxByteLength });

const memory = resizable(8, 16);
const whole = Buffer.from(memory);
const fixed = Buffer.from(memory, 2, 4);
const rest = Buffer.from(memory, 2);
for (const size of [4, 8, 16, 3, 0, 12]) {
  memory.resize(size);
  console.log(size, whole.length, fixed.length, fixed.byteOffset, rest.length, rest.byteOffset);
  show("fill", () => whole.fill("a").toString());
  show("read", () => whole.readUInt32LE(0));
  show("index", () => [whole[0], whole[5], rest[0], fixed[0]].join());
  show("json", () => JSON.stringify(rest));
  show("concat", () => Buffer.concat([whole, whole]).length);
}

const moved = resizable(8, 16);
const detached = Buffer.from(moved);
const next = moved.transfer();
show("transferred", () => [detached.length, detached.byteOffset, next.byteLength].join());
show("detached write", () => detached.writeUInt8(1, 0));
show("detached text", () => JSON.stringify(detached.toString()));

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "resizable-"));
const file = path.join(dir, "f");
const written = resizable(8, 16);
const source = Buffer.from(written).fill("z");
written.resize(3);
fs.writeFileSync(file, source);
console.log(fs.readFileSync(file, "utf8"));
fs.rmSync(dir, { recursive: true });
