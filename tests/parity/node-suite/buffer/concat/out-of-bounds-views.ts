// A view that its resized or detached buffer no longer holds has no bytes:
// Buffer.concat() throws instead of joining the rest, and copy() copies none.
const attempt = (name: string, run: () => unknown) => {
  try {
    console.log(name, run());
  } catch (e: any) {
    console.log(name, `${e.name}: ${e.message}`);
  }
};
const shrunk = (make: (buffer: ArrayBuffer) => any) => {
  const buffer = new ArrayBuffer(16, { maxByteLength: 32 } as any);
  const view = make(buffer);
  (buffer as any).resize(2);
  return view;
};
const views: [string, () => any][] = [
  ["Uint8Array", () => shrunk((b) => new Uint8Array(b, 4, 4))],
  ["Buffer", () => shrunk((b) => Buffer.from(b, 4, 4))],
  ["tracking Uint8Array", () => shrunk((b) => new Uint8Array(b, 4))],
  ["detached Uint8Array", () => {
    const view = new Uint8Array(4);
    structuredClone(view.buffer, { transfer: [view.buffer] });
    return view;
  }],
];
const head = Buffer.from("head");
for (const [name, make] of views) {
  attempt(`concat ${name}`, () => Buffer.concat([head, make()]));
  attempt(`concat ${name}, longer`, () => Buffer.concat([head, make()], 10));
  attempt(`concat ${name}, already full`, () => Buffer.concat([head, head, make()], 6).toString());
  attempt(`copy into ${name}`, () => head.copy(make()));
}
attempt("copy into DataView", () => head.copy(shrunk((b) => new DataView(b, 4, 4))));
attempt("concat DataView", () => Buffer.concat([head, new DataView(new ArrayBuffer(2)) as any]));
attempt("concat still in bounds", () => Buffer.concat([head, shrunk((b) => new Uint8Array(b, 0, 2).fill(97))]).toString());
