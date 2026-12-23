// Bytes that do not fill an element of a BYOB read stay in the stream.
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
function open() {
  let ctl: any;
  const rs = new ReadableStream({ type: "bytes", start(c) { ctl = c; } } as any);
  return { ctl, r: (rs as any).getReader({ mode: "byob" }) };
}
const show = (label: string, { value, done }: any) =>
  console.log(label, done, value.constructor.name, Array.from(new Uint8Array(value.buffer, value.byteOffset, value.byteLength)), value.byteOffset, value.buffer.byteLength);
async function pending(label: string, p: Promise<any>) {
  const first = await Promise.race([p, tick().then(() => "pending")]);
  console.log(label, first === "pending" ? first : "settled");
}
async function answer(name: string, fill: (ctl: any, bytes: number[]) => void) {
  const { ctl, r } = open();
  const p = r.read(new Uint16Array(new ArrayBuffer(8), 2, 2));
  fill(ctl, [1, 2, 3]);
  show(name + " three", await p);
  const rest = r.read(new Uint8Array(4));
  await pending(name + " rest", rest);
  show(name + " rest", await rest);
  const q = r.read(new Uint16Array(new ArrayBuffer(8), 2, 2));
  fill(ctl, [4]);
  await pending(name + " one", q);
  const v = ctl.byobRequest?.view;
  console.log(name, "request", v?.constructor.name, v?.byteOffset, v?.byteLength);
  fill(ctl, [5, 6]);
  show(name + " more", await q);
  show(name + " last", await r.read(new Uint8Array(4)));
}
await answer("enqueue", (ctl, bytes) => ctl.enqueue(new Uint8Array(bytes)));
await answer("respond", (ctl, bytes) => {
  const { view } = ctl.byobRequest;
  new Uint8Array(view.buffer, view.byteOffset, view.byteLength).set(bytes);
  ctl.byobRequest.respond(bytes.length);
});
await answer("new view", (ctl, bytes) => {
  const { view } = ctl.byobRequest;
  const next = new Uint8Array(view.buffer, view.byteOffset, bytes.length);
  next.set(bytes);
  ctl.byobRequest.respondWithNewView(next);
});
// A queue shorter than one element.
{
  const { ctl, r } = open();
  ctl.enqueue(new Uint8Array([1]));
  const p = r.read(new Uint16Array(2));
  await pending("queued one", p);
  ctl.enqueue(new Uint8Array([2]));
  show("queued one", await p);
  r.read(new Uint16Array(1)).catch((e: any) => console.log("closed partial", e.name, e.code, e.message));
  ctl.enqueue(new Uint8Array([3]));
  try { ctl.close(); console.log("close ok"); } catch (e: any) { console.log("close", e.name, e.code, e.message); }
  await tick();
}
{
  const { ctl, r } = open();
  const buffer = new (ArrayBuffer as any)(5, { maxByteLength: 8 });
  ctl.enqueue(new Uint16Array(buffer));
  show("odd tracking", await r.read(new Uint8Array(8)));
}
// A source that gives one byte a pull is pulled until an element is whole.
for (const respond of [false, true]) {
  let n = 0;
  const pull = (c: any) => {
    n++;
    if (respond) { c.byobRequest.view[0] = n; c.byobRequest.respond(1); } else c.enqueue(new Uint8Array([n]));
  };
  const r = (new ReadableStream({ type: "bytes", pull } as any) as any).getReader({ mode: "byob" });
  const { value } = await r.read(new Uint8Array(1));
  console.log("pulled", Array.from(value), n);
  if (!respond) console.log("pulled", Array.from(new Uint8Array((await r.read(new Uint16Array(1))).value.buffer)), n);
}
export {};
