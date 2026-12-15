// A byte or element access in a loop reuses the storage address it resolved
// for an earlier iteration. Calls between two accesses may collect, detach,
// resize or rebind the receiver; every access must see the current storage.

// The old owner is unreachable once its view is replaced, so a collection may
// free it and these allocations may reuse its memory.
let sink: unknown[] = [];
function churn(seed: number): void {
  sink = [];
  for (let i = 0; i < 400; i++) {
    sink.push({ seed, i, text: "filler-" + seed + "-" + i });
    if (i % 40 === 0) sink.push(new Uint8Array(512).fill(0xee));
  }
}

function filled(length: number, seed: number): Uint8Array {
  const bytes = new Uint8Array(length);
  for (let i = 0; i < length; i++) bytes[i] = (seed + i * 7) & 255;
  return bytes;
}

// Collections between reads of one parameter.
function sumWithChurn(bytes: Uint8Array): number {
  let sum = 0;
  for (let i = 0; i < bytes.length; i++) {
    sum += bytes[i];
    if (i % 8 === 0) churn(i);
    sum += bytes[i];
  }
  return sum;
}
console.log("churn:", sumWithChurn(filled(64, 3)), sumWithChurn(filled(700, 5)));

// The only reference to a view's buffer is the view itself.
function viewOnly(): Uint8Array {
  const buffer = new ArrayBuffer(96);
  new Uint8Array(buffer).set(filled(96, 11));
  return new Uint8Array(buffer, 16, 64);
}
console.log("view keeps its buffer:", sumWithChurn(viewOnly()));

// The receiver is rebound mid-loop, dropping the previous storage.
{
  let current = filled(32, 1);
  const rebind = (round: number) => {
    current = round % 2 === 0 ? filled(32, round) : new Uint8Array(filled(48, round).buffer, 8, 32);
    churn(round);
  };
  let sum = 0;
  for (let round = 0; round < 24; round++) {
    for (let i = 0; i < 32; i++) sum = (sum * 31 + current[i]) | 0;
    rebind(round);
    for (let i = 0; i < 32; i++) sum = (sum * 31 + current[i]) | 0;
  }
  console.log("rebound:", sum);
}

// A callback detaches or resizes the storage between two accesses.
function aroundCallback(bytes: Uint8Array, rounds: number, step: (i: number) => void): unknown[] {
  const seen: unknown[] = [];
  for (let i = 0; i < rounds; i++) {
    seen.push(bytes[i]);
    step(i);
    seen.push(bytes[i]);
    bytes[i] = 100 + i;
    seen.push(bytes[i]);
  }
  return seen;
}
{
  const buffer = new ArrayBuffer(16);
  const bytes = new Uint8Array(buffer).fill(9);
  const moved: ArrayBuffer[] = [];
  const seen = aroundCallback(bytes, 4, (i) => {
    if (i === 1) moved.push(buffer.transfer());
    churn(i);
  });
  console.log("detached:", seen, bytes.length, new Uint8Array(moved[0]).join());

  const growable = new ArrayBuffer(4, { maxByteLength: 64 });
  const tracking = new Uint8Array(growable);
  const resized = aroundCallback(tracking, 6, (i) => {
    growable.resize(i === 4 ? 2 : 4 + i * 4);
    churn(i);
  });
  console.log("resized:", resized, tracking.length);
}

// The detached storage is dropped, so a stale address would read whatever was
// allocated over it and a stale write would corrupt that allocation.
function dropStorage(bytes: Float64Array, buffer: ArrayBuffer): string {
  const seen: unknown[] = [];
  let guards: Float64Array[] = [];
  for (let i = 0; i < 12; i++) {
    seen.push(bytes[i]);
    if (i === 3) {
      buffer.transfer(0);
      for (let k = 0; k < 64; k++) guards.push(new Float64Array(bytes.length + 4096).fill(k));
      churn(i);
    }
    bytes[i] = -1;
    seen.push(bytes[i]);
  }
  const clean = guards.every((guard, k) => guard.every((value) => value === k));
  return seen.join() + " guards " + clean;
}
{
  const buffer = new ArrayBuffer(4096 * 8);
  const values = new Float64Array(buffer);
  for (let i = 0; i < values.length; i++) values[i] = i + 0.25;
  console.log("dropped:", dropStorage(values, buffer));
}

// The same for DataView accessors, which read the owner as well.
function viewAroundDetach(view: DataView, buffer: ArrayBuffer): string[] {
  const seen: string[] = [];
  for (let i = 0; i < 4; i++) {
    try {
      const before = view.getInt32(i * 4, true);
      if (i === 2) buffer.transfer();
      churn(i);
      seen.push(before + "/" + view.getInt32(i * 4, true) + "/" + view.byteLength);
    } catch (error) {
      seen.push((error as Error).name);
    }
  }
  return seen;
}
{
  const buffer = filled(16, 70).buffer as ArrayBuffer;
  console.log("data view:", viewAroundDetach(new DataView(buffer), buffer));
}

// Coercing the stored value runs user code after the receiver is evaluated.
{
  const target = filled(8, 0);
  for (let i = 0; i < 8; i++) {
    const value = {
      valueOf() {
        churn(i);
        return i * 3;
      },
    };
    target[i] = value as unknown as number;
  }
  console.log("coerced:", target.join());
}

// Other element kinds and DataView, whose proofs admit other cells.
function elements(values: Float64Array, ints: Int32Array, view: DataView): number {
  let sum = 0;
  for (let i = 0; i < values.length; i++) {
    sum += values[i] + ints[i];
    churn(i);
    values[i] = values[i] + 0.5;
    ints[i] = ints[i] ^ i;
    sum += values[i] + ints[i] + view.getUint16(i * 2, true);
    view.setUint16(i * 2, i * 257, false);
    churn(i);
    sum += view.getUint16(i * 2, true);
  }
  return sum;
}
{
  const values = new Float64Array(16);
  const ints = new Int32Array(16);
  for (let i = 0; i < 16; i++) {
    values[i] = i / 4;
    ints[i] = i * 1000 - 7;
  }
  const view = new DataView(filled(40, 21).buffer, 4, 32);
  console.log("kinds:", elements(values, ints, view));
}

// Throwing out of a loop and reading the same receiver afterwards.
{
  const bytes = filled(16, 40);
  let sum = 0;
  for (let round = 0; round < 6; round++) {
    try {
      for (let i = 0; i < 16; i++) {
        sum += bytes[i];
        if (i === round) {
          churn(round);
          throw new Error("stop");
        }
      }
    } catch {
      churn(round);
      sum += bytes[round];
    }
  }
  console.log("thrown:", sum);
}
