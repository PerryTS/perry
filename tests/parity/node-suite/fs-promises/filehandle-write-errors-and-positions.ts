// A FileHandle write rejects with what the iterable throws, and puts the bytes
// where Node puts them for each form of offset and position.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
const file = path.join(os.tmpdir(), `perry-filehandle-write-${process.pid}`);
const bytes = Buffer.from("abc");
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

for (const method of ["writeFile", "appendFile"] as const) {
  const events: string[] = [];
  const closing = { async *[Symbol.asyncIterator]() { try { yield "a"; await wait(1); throw new Error("async, later"); } finally { events.push("closed"); } } };
  const sources: [string, () => any][] = [
    ["generator", function* () { try { yield "a"; throw new Error("sync"); } finally { events.push("closed"); } }],
    ["generator, at once", function* () { throw new Error("sync, at once"); }],
    ["async generator", async function* () { yield "a"; throw new Error("async"); }],
    ["async generator, later", () => closing],
    ["next() rejects", () => ({ [Symbol.asyncIterator]: () => ({ next: () => wait(1).then(() => { throw new Error("next"); }), return() { events.push("return"); return {}; } }) })],
    ["next() throws", () => ({ [Symbol.iterator]: () => ({ next() { throw new Error("next"); } }) })],
    ["Symbol.iterator throws", () => ({ [Symbol.iterator]() { throw new Error("iterator"); } })],
    ["return() rejects", () => ({ [Symbol.asyncIterator]: () => ({ next: async () => ({ value: 5, done: false }), return: async () => { throw new Error("return"); } }) })],
  ];
  for (const [name, source] of sources) {
    events.length = 0;
    const handle: any = await fs.promises.open(file, "w");
    let promise: any;
    try { promise = handle[method](source()); } catch (error: any) { console.log(method, name, "threw from the call"); }
    await promise?.then(() => console.log(method, name, "resolved"), (error: any) => console.log(method, name, error.code ?? error.message, events.join()));
    await handle.close();
    console.log("  ", fs.readFileSync(file, "utf8"));
  }
}

// Chunks that a timer brings, also when the write starts in a timer or a job.
async function* slow() { for (let i = 0; i < 3; i++) { yield `${i}`; await wait(2); } }
const writeSlow = async (name: string) => {
  for (const method of ["writeFile", "appendFile"] as const) {
    const handle: any = await fs.promises.open(file, "w");
    await handle[method](slow());
    await handle.close();
    console.log(name, method, fs.readFileSync(file, "utf8"));
  }
};
await writeSlow("awaited");
await new Promise<void>((resolve) => setTimeout(() => writeSlow("timer").then(resolve), 1));
await Promise.resolve().then(() => writeSlow("job"));

const show = async (name: string, write: (handle: any) => any) => {
  fs.writeFileSync(file, "0123456789");
  const handle: any = await fs.promises.open(file, "r+");
  let result: any;
  try { result = (await write(handle)).bytesWritten; await handle.write("+"); } catch (error: any) { result = error.code; }
  await handle.close();
  console.log(name, result, fs.readFileSync(file, "utf8"));
};
for (const position of [undefined, null, 0, 2, 2n, 1.5, -1, NaN, "2"] as any[]) {
  const name = `${typeof position} ${position}`;
  await show(`position ${name}`, (handle) => handle.write(bytes, 0, 3, position));
  await show(`options position ${name}`, (handle) => handle.write(bytes, { position }));
  await show(`string position ${name}`, (handle) => handle.write("xyz", position));
  await show(`writev position ${name}`, (handle) => handle.writev([bytes, bytes], position));
}
for (const options of [{ offset: undefined }, { offset: 1, length: undefined }, { offset: undefined, length: 2, position: undefined }, { offset: () => 1 }, () => 1] as any[]) {
  await show(`options ${typeof options} ${Object.keys(options)}`, (handle) => handle.write(bytes, options));
}
const fd = fs.openSync(file, "w");
console.log("writeSync", fs.writeSync(fd, bytes, { offset: undefined } as any));
fs.closeSync(fd);
fs.rmSync(file);
