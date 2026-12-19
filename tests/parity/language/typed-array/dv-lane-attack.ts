// R-DV-LANE attack: a read whose member is not the intrinsic. The lane is
// taken only where the facts prove the intrinsic; a replaced
// `DataView.prototype.getUint32`, an own `getUint32`, a subclass override and
// a Proxy all answer through their own code, and the operator converts what
// they return (ToNumeric: `valueOf`, strings, a BigInt mix throws), after its
// other operand was evaluated.
const log: string[] = [];
function mark(x: number): number { log.push("m" + x); return x; }
function word(v: DataView, a: number, b: number): number { return v.getUint32(a, true) ^ v.getUint32(b, true); }
function right(v: DataView, a: number): number { return v.getUint32(a) ^ mark(7); }
function cond(v: DataView, k: number, a: number, f: number): number { return (k > 0 ? f : v.getUint32(a)) ^ v.getUint8(0); }
function small(v: DataView, a: number): number { return (v.getInt8(a) << 8 | v.getUint16(a)) >>> 0; }
function tryIt(name: string, f: () => number): void {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e instanceof TypeError ? "TypeError" : "other " + e); }
}
const buf = new ArrayBuffer(16);
const view = new DataView(buf);
for (let i = 0; i < 16; i++) view.setUint8(i, 0x90 + i * 7);
tryIt("plain word", () => word(view, 0, 4));
tryIt("plain right", () => right(view, 8));
tryIt("plain cond", () => cond(view, 0, 4, 2.5));
tryIt("plain small", () => small(view, 3));

// An own method on one view.
const own = new DataView(buf);
(own as any).getUint32 = function (a: number) { log.push("own" + a); return a === 0 ? "7" : { valueOf() { log.push("valueOf"); return 2 ** 32 + 9.5; } }; };
tryIt("own word", () => word(own, 0, 4));
tryIt("own right", () => right(own, 4));
tryIt("own cond", () => cond(own, 0, 4, 2.5));
(own as any).getUint32 = () => 10n;
tryIt("own bigint", () => right(own, 0));
tryIt("own bigint word", () => word(own, 0, 4));
console.log(log.join(" ")); log.length = 0;

// A subclass override.
class Odd extends DataView {
  getUint8(a: number): number { log.push("odd" + a); return 0x1ff + 0.5; }
  getInt8(_a: number): any { return "-3"; }
}
const odd = new Odd(buf);
tryIt("odd cond", () => cond(odd, 0, 4, 2.5));
tryIt("odd small", () => small(odd, 3));

// A Proxy typed as a DataView.
const proxy = new Proxy(view, { get(t: any, k: string) { log.push("get:" + String(k)); return (a: number) => (k === "getUint8" ? NaN : -a - 0.5); } }) as DataView;
tryIt("proxy word", () => word(proxy, 3, 9));
tryIt("proxy cond", () => cond(proxy, 0, 4, 2.5));
tryIt("proxy small", () => small(proxy, 3));
console.log(log.join(" ")); log.length = 0;

// The prototype member replaced: every view answers through the new method.
const original = DataView.prototype.getUint32;
Object.defineProperty(DataView.prototype, "getUint32", {
  configurable: true, writable: true,
  value(this: DataView, a: number, le?: boolean) { log.push("patched" + a); return original.call(this, a, le) + 0.75; },
});
tryIt("patched word", () => word(view, 0, 4));
tryIt("patched right", () => right(view, 8));
tryIt("patched cond", () => cond(view, 0, 4, 2.5));
(DataView.prototype as any).getUint32 = function () { return { valueOf() { log.push("late"); return -1; } }; };
tryIt("object right", () => right(view, 8));
(DataView.prototype as any).getUint32 = original;
tryIt("restored word", () => word(view, 0, 4));
console.log(log.join(" "));
