// A byte stream takes the memory of an array handed to it: the array is empty
// from then on, also where nothing else in the program could change its length.
const kept = new Uint32Array(2048).fill(3);
const queued = new Uint32Array(2048).fill(3);
const small = new Uint16Array(16).fill(3);
const target = new Uint8Array(8192).fill(3);
const viewed = new Float64Array(1024).fill(3);

function sum(a: Uint32Array | Uint16Array | Uint8Array | Float64Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[i & 1023] ?? 1000;
  return s;
}
function sumQueued(n: number): number { let s = 0; for (let i = 0; i < n; i++) s += queued[i] ?? 1000; return s; }
function sumSmall(n: number): number { let s = 0; for (let i = 0; i < n; i++) s += small[i & 15] ?? 1000; return s; }
function sumTarget(n: number): number { let s = 0; for (let i = 0; i < n; i++) s += target[i] ?? 1000; return s; }
function sumViewed(n: number): number { let s = 0; for (let i = 0; i < n; i++) s += viewed[i] ?? 1000; return s; }
function sumKept(n: number): number { let s = 0; for (let i = 0; i < n; i++) s += kept[i] ?? 1000; return s; }
function report(label: string): void {
  console.log(label, sumKept(9), sumQueued(9), sumSmall(9), sumTarget(9), sumViewed(9));
  console.log(" ", kept.length, queued.length, small.length, target.length, viewed.length);
}

let controller: ReadableByteStreamController | undefined;
const source = new ReadableStream({
  type: "bytes",
  start(c: ReadableByteStreamController) { controller = c; },
});
report("before");
controller!.enqueue(queued);
report("queued");
controller!.enqueue(small);
queued[1] = 9;
small[1] = 9;
report("small");
const reader = source.getReader({ mode: "byob" });
const first = reader.read(target);
target[1] = 9;
report("read");
const got = await first;
console.log("got", got.value!.length, got.value![0], got.value![1]);
const waiting = reader.read(new Uint8Array(8192));
await waiting;
const last = reader.read(new Uint8Array(16));
controller!.enqueue(viewed);
report("viewed");
await last;
console.log(sum(kept, 5), sum(queued, 5), sum(small, 5), sum(target, 5), sum(viewed, 5));
await reader.cancel();
