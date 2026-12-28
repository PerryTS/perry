// Known difference: `reduceRight` called by name, where the call's own argument replaces
// the method. The method is read before the arguments run (ECMA-262 13.3.6.1), so
// the call still runs the old function; compiled code reads it after them.
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
const show = (n: string, v: any) =>
  console.log(n, ArrayBuffer.isView(v) ? "view " + Array.from(v as any).join() : typeof v + " " + String(v));
let undo = () => {};
const swap = (P: any, r: any) => {
  const old = Object.getOwnPropertyDescriptor(P, "reduceRight");
  Object.defineProperty(P, "reduceRight", { value: () => "late", configurable: true, writable: true });
  undo = () => { if (old) Object.defineProperty(P, "reduceRight", old); else delete P.reduceRight; };
  return r;
};
const arg: any = (a: number, b: number) => a * 10 + b;
const b: any = Buffer.from([3, 1, 2]);
const t: Buffer = Buffer.from([3, 1, 2]);
show("shared", b.reduceRight(swap(TA, arg), 0)); undo();
show("kind", b.reduceRight(swap(Uint8Array.prototype, arg), 0)); undo();
show("typed shared", (t as any).reduceRight(swap(TA, arg), 0)); undo();
show("typed kind", (t as any).reduceRight(swap(Uint8Array.prototype, arg), 0)); undo();
