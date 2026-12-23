// A byte stream cannot transfer a WebAssembly.Memory's buffer: enqueue and
// read(view) refuse it and the memory keeps its bytes.
const memory = new WebAssembly.Memory({ initial: 1 });
const view = () => new Uint8Array(memory.buffer, 0, 4);
view().set([1, 2, 3, 4]);
let ctl: any;
const rs = new ReadableStream({ type: "bytes", start(c: any) { ctl = c; } } as any);
try {
  ctl.enqueue(view());
  console.log("enqueue ok");
} catch (e: any) {
  console.log("enqueue", e.name, e.code, e.message);
}
await (rs as any).getReader({ mode: "byob" }).read(view()).then(
  () => console.log("read ok"),
  (e: any) => console.log("read", e.name, e.code, e.message),
);
console.log(memory.buffer.byteLength, Array.from(view()));
