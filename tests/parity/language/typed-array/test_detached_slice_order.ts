// Validation precedes index conversion and species lookup. Only a
// non-empty slice needs to revalidate after the constructor runs.
function test(a: Uint8Array | Int16Array, count: number, detachFirst: boolean) {
  const owner = a.buffer;
  const calls: string[] = [];
  if (detachFirst) owner.transfer();
  Object.defineProperty(a, "constructor", {
    get() {
      calls.push("constructor");
      if (!detachFirst) owner.transfer();
      return undefined;
    }
  });
  const start = { valueOf() { calls.push("start"); return 0; } };
  try {
    console.log("slice", a.slice(start as any, count).length, calls.join(","));
  } catch (e) {
    console.log("slice", (e as Error).name, calls.join(","));
  }
}

test(new Uint8Array(2), 1, true);
test(new Int16Array(2), 1, true);
test(new Uint8Array(2), 1, false);
test(new Int16Array(2), 1, false);
test(new Uint8Array(2), 0, false);
test(new Int16Array(2), 0, false);

const rab = new ArrayBuffer(16, { maxByteLength: 32 });
const fixed = new Uint8Array(rab, 4, 8);
rab.resize(6);
console.log("out of bounds", fixed.length, fixed.byteOffset, fixed.byteLength);
try {
  fixed.slice();
} catch (e) {
  console.log("out of bounds", (e as Error).name);
}
rab.resize(16);
console.log("restored", fixed.slice().length);

const shrinking = new ArrayBuffer(8, { maxByteLength: 16 });
const tracking = new Uint8Array(shrinking);
tracking.fill(7);
const resize = { valueOf() { shrinking.resize(3); return 1; } };
console.log("shrunk", tracking.slice(resize as any, 5).join(","));
