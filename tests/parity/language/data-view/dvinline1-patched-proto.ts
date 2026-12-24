// DVINLINE1: once the program writes DataView.prototype.getUint32 (or an own
// property on a view), no DataView accessor site may run the builtin inline;
// each call reads the member it finds.
const dv = new DataView(new ArrayBuffer(8));
dv.setUint32(0, 0x11223344, true);

function read(v: DataView): number {
  return v.getUint32(0, true);
}
console.log("before", read(dv), dv.getUint16(0, true));

const original = DataView.prototype.getUint32;
(DataView.prototype as any).getUint32 = function (this: DataView, p: number, le?: boolean) {
  return 1000 + original.call(this, p, le) % 1000;
};
console.log("patched", read(dv), dv.getUint16(0, true));

(DataView.prototype as any).getUint32 = original;
console.log("restored", read(dv));

const own = new DataView(new ArrayBuffer(8));
(own as any).getUint16 = () => -1;
console.log("own", own.getUint16(0), dv.getUint16(0, true));

Object.setPrototypeOf(own, { getUint32: () => -2 });
console.log("relinked", (own as any).getUint32(0));

let n = 0;
Object.defineProperty(DataView.prototype, "setUint8", {
  value(this: DataView, p: number, v: number) { n++; return original.call(this, 0, true); },
  configurable: true,
  writable: true,
});
console.log("defined", dv.setUint8(0, 5), n, dv.getUint8(0));
