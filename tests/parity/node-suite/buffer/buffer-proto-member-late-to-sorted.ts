// Known difference: `toSorted` called by name, where the call's own argument replaces
// the method. The method is read before the arguments run (ECMA-262 13.3.6.1), so
// the call still runs the old function; compiled code reads it after them.
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
const show = (n: string, v: any) =>
  console.log(n, ArrayBuffer.isView(v) ? "view " + Array.from(v as any).join() : typeof v + " " + String(v));
let undo = () => {};
const swap = (P: any, r: any) => {
  const old = Object.getOwnPropertyDescriptor(P, "toSorted");
  Object.defineProperty(P, "toSorted", { value: () => "late", configurable: true, writable: true });
  undo = () => { if (old) Object.defineProperty(P, "toSorted", old); else delete P.toSorted; };
  return r;
};
const arg: any = (a: number, b: number) => b - a;
const b: any = Buffer.from([3, 1, 2]);
const t: Buffer = Buffer.from([3, 1, 2]);
show("shared", b.toSorted(swap(TA, arg))); undo();
show("kind", b.toSorted(swap(Uint8Array.prototype, arg))); undo();
show("typed shared", (t as any).toSorted(swap(TA, arg))); undo();
show("typed kind", (t as any).toSorted(swap(Uint8Array.prototype, arg))); undo();
