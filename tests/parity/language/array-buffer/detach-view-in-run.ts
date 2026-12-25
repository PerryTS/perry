// A typed array born in a function that runs per call site, detached through
// a view of it (`subarray().buffer.transfer()`, a transfer list): every later
// read of the typed array sees the detach (length 0, `undefined` elements),
// whatever calls the function (an async arrow, a plain arrow, a `then`
// callback, a generator, an event listener, a method, the top level), and
// whatever view reaches the buffer (subarray, a subarray of a subarray, one
// called through `call`, the `buffer` getter called as a value, a DataView, a
// species subclass).
import { EventEmitter } from "node:events";

function read(ta: Uint8Array, tag: string): void {
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  console.log(tag, ta.length, sum, undef);
}

function born(): Uint8Array {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  return ta;
}

function viaSubarray(tag: string): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  (ta.subarray(1, 3).buffer as any).transfer();
  read(ta, tag);
}

function viaNestedSubarray(tag: string): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  (ta.subarray(1, 9).subarray(1, 3).buffer as any).transfer();
  read(ta, tag);
}

function viaTransferList(tag: string): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  structuredClone(0, { transfer: [ta.subarray(1, 3).buffer] });
  read(ta, tag);
}

function viaParameter(ta: Uint8Array, tag: string): void {
  (ta.subarray(1, 3).buffer as any).transfer();
  read(ta, tag);
}

function viaSubarrayCall(tag: string): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  (Uint8Array.prototype.subarray.call(ta, 1, 3).buffer as any).transfer();
  read(ta, tag);
}

function viaBufferGetter(tag: string): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const get = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "buffer")!.get!;
  (get.call(ta.subarray(1, 3)) as any).transfer();
  read(ta, tag);
}

function viaDataView(tag: string): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  (new DataView(ta.subarray(1, 9).buffer, 1, 2).buffer as any).transfer();
  read(ta, tag);
}

class Sub extends Uint8Array {}
function viaSpecies(tag: string): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  (ta as any).constructor = Sub;
  (ta.subarray(1, 3).buffer as any).transfer();
  read(ta, tag);
}

function kept(tag: string): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  ta.subarray(1, 3);
  read(ta, tag);
}

const all = (w: string) => {
  viaSubarray(w + " subarray");
  viaNestedSubarray(w + " nested");
  viaTransferList(w + " transfer-list");
  viaParameter(born(), w + " parameter");
  viaSubarrayCall(w + " subarray-call");
  viaBufferGetter(w + " buffer-getter");
  viaDataView(w + " dataview");
  viaSpecies(w + " species");
  kept(w + " kept");
};

all("top");
const sync = () => {
  all("arrow");
};
sync();
class C {
  m(): void {
    all("method");
  }
}
new C().m();
function* gen() {
  all("generator");
  yield 1;
}
for (const _ of gen()) {
}
const e = new EventEmitter();
e.on("x", () => all("event"));
e.emit("x");
const run = async () => {
  all("async");
};
run().then(() => {
  Promise.resolve(1).then(() => all("then"));
});
