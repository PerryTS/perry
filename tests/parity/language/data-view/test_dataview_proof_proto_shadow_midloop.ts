// A DataView parameter whose loop calls its accessors holds one entry proof
// (R-RECV-ONCE). The proof's refresh tests %DataView.prototype%'s shadow bit
// once; every call dirties it. These loops change the prototype, detach the
// buffer and throw in the middle of the loop: every access after the change
// must see it.

function sumU8(view: DataView, n: number, hook: (i: number) => void): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += view.getUint8(i);
    hook(i);
  }
  return s;
}

function sumU32(view: DataView, n: number, at: number, act: () => void): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i === at) act();
    s += view.getUint32(i * 4, true) + view.byteLength;
  }
  return s;
}

const buf = new ArrayBuffer(64);
const dv = new DataView(buf);
for (let i = 0; i < 64; i++) dv.setUint8(i, i + 1);

// 1. Pristine.
console.log("pristine", sumU8(dv, 16, () => {}), sumU32(dv, 8, -1, () => {}));

// 2. Shadow getUint8 on the prototype mid-loop through a key the census
// cannot name, then restore it.
const key = ["get", "Uint", String(8)].join("");
const original = (DataView.prototype as any)[key];
console.log("shadow-u8", sumU8(dv, 8, (i) => {
  if (i === 3) (DataView.prototype as any)[key] = function () { return 1000; };
}));
(DataView.prototype as any)[key] = original;
console.log("restored", sumU8(dv, 8, () => {}));

// 3. defineProperty on getUint32 mid-loop, then delete (falls back to nothing,
// so the call throws a TypeError we catch), then restore.
const key32 = "get" + "Uint" + (16 * 2);
const orig32 = Object.getOwnPropertyDescriptor(DataView.prototype, key32)!;
console.log("define-u32", sumU32(dv, 6, 2, () => {
  Object.defineProperty(DataView.prototype, key32, { value: () => 7, configurable: true, writable: true });
}));
try {
  sumU32(dv, 6, 1, () => { delete (DataView.prototype as any)[key32]; });
} catch (e) {
  console.log("deleted", (e as Error).constructor.name);
}
Object.defineProperty(DataView.prototype, key32, orig32);
console.log("restored32", sumU32(dv, 6, -1, () => {}));

// 4. An own property on the view itself mid-loop (a bag).
const dv2 = new DataView(buf);
console.log("own", sumU32(dv2, 6, 3, () => { (dv2 as any)[key32] = () => 5; }));

// 5. Detach the buffer mid-loop: the access after it throws a TypeError.
const buf3 = new ArrayBuffer(32);
const dv3 = new DataView(buf3);
for (let i = 0; i < 32; i++) dv3.setUint8(i, 2);
try {
  sumU8(dv3, 16, (i) => { if (i === 4) (buf3 as any).transfer(); });
} catch (e) {
  console.log("detached", (e as Error).constructor.name);
}

// 6. Out of bounds mid-loop: RangeError from the accessor, caught outside.
try {
  console.log(sumU32(dv, 20, -1, () => {}));
} catch (e) {
  console.log("oob", (e as Error).constructor.name);
}

// 7. A throw from the hook inside the loop, caught, then the same view again.
let partial = 0;
try {
  sumU8(dv, 16, (i) => { partial = i; if (i === 9) throw new Error("stop"); });
} catch (e) {
  console.log("thrown", (e as Error).message, partial);
}
console.log("after-throw", sumU8(dv, 16, () => {}));

// 8. Replace the prototype of one view mid-loop.
const dv4 = new DataView(buf);
console.log("setproto", sumU8(dv4, 8, (i) => {
  if (i === 5) Object.setPrototypeOf(dv4, { [key]: () => 50 });
}));
