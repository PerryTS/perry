// A new view over the buffer of a BYOB read's value sees the bytes the source wrote.
const source: any = {
  type: "bytes",
  pull(c: any) {
    new Uint8Array(c.byobRequest.view.buffer)[0] = 5;
    c.byobRequest.respond(4);
  },
};
async function fixed() {
  const rs: any = new ReadableStream(source);
  const { value } = await rs.getReader({ mode: "byob" }).read(new Uint8Array(new ArrayBuffer(16)));
  const all = new Uint8Array(value.buffer);
  console.log("fixed", all[0], all.length >= value.length);
}
async function resizable() {
  const rs: any = new ReadableStream(source);
  const buffer = new (ArrayBuffer as any)(16, { maxByteLength: 32 });
  const { value } = await rs.getReader({ mode: "byob" }).read(new Uint8Array(buffer));
  const all = new Uint8Array(value.buffer);
  console.log("resizable", all[0], all.length >= value.length);
}
await fixed();
await resizable();
export {};
