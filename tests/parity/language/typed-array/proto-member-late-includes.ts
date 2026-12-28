// Known difference: `includes` called by name, where the call's own argument replaces
// the method. The method is read before the arguments run (ECMA-262 13.3.6.1), so
// the call still runs the old function; compiled code reads it after them.
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
const show = (n: string, v: any) =>
  console.log(n, ArrayBuffer.isView(v) ? "view " + Array.from(v as any).join() : typeof v + " " + String(v));
let undo = () => {};
const swap = (P: any, r: any) => {
  const old = Object.getOwnPropertyDescriptor(P, "includes");
  Object.defineProperty(P, "includes", { value: () => "late", configurable: true, writable: true });
  undo = () => { if (old) Object.defineProperty(P, "includes", old); else delete P.includes; };
  return r;
};
const arg: any = 1;
const pick = (x: any): any => [x][process.argv.length - 2];
const u = pick(new Uint8Array([3, 1, 2]));
const f = pick(new Float64Array([3, 1, 2]));
show("u8 shared", u.includes(swap(TA, arg))); undo();
show("u8 kind", u.includes(swap(Uint8Array.prototype, arg))); undo();
show("f64 shared", f.includes(swap(TA, arg))); undo();
show("f64 kind", f.includes(swap(Float64Array.prototype, arg))); undo();
