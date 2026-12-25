import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

// The input of an async write is held from the call on: moving its buffer
// away before the write runs changes nothing in the file.
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "write-transferred-"));
const file = path.join(dir, "f");
const callback = (run: (done: (error: any) => void) => void) =>
  new Promise<void>((resolve, reject) => run((error) => (error ? reject(error) : resolve())));

const views: Record<string, (buffer: ArrayBuffer) => any> = {
  Uint8Array: (buffer) => new Uint8Array(buffer),
  part: (buffer) => new Uint8Array(buffer, 10, 100),
  Buffer: (buffer) => Buffer.from(buffer),
  DataView: (buffer) => new DataView(buffer, 8),
  Float64Array: (buffer) => new Float64Array(buffer),
};
// Node reads the moved memory on another thread, so it must stay reachable.
const moved: ArrayBuffer[] = [];
const moves: Record<string, (buffer: any) => ArrayBuffer> = {
  transfer: (buffer) => buffer.transfer(),
  structuredClone: (buffer) => structuredClone(buffer, { transfer: [buffer] }),
};
const writes: Record<string, (data: any) => Promise<void>> = {
  writeFile: (data) => callback((done) => fs.writeFile(file, data, done)),
  appendFile: (data) => callback((done) => fs.appendFile(file, data, done)),
  "promises.writeFile": (data) => fs.promises.writeFile(file, data),
  "promises.appendFile": (data) => fs.promises.appendFile(file, data),
};

for (const size of [128, 300_000]) {
  for (const [write, run] of Object.entries(writes)) {
    for (const [view, make] of Object.entries(views)) {
      for (const [move, take] of Object.entries(moves)) {
        const buffer = new ArrayBuffer(size);
        new Uint8Array(buffer).fill(7);
        fs.writeFileSync(file, "");
        const written = run(make(buffer));
        moved.push(take(buffer));
        await written;
        const bytes = fs.readFileSync(file);
        console.log(size, write, view, move, buffer.byteLength, bytes.length, bytes.every((byte) => byte === 7));
      }
    }
  }
}
fs.rmSync(dir, { recursive: true });
