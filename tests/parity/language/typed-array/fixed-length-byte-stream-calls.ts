// A byte stream takes the memory of an array handed to it: the array is empty
// from then on, however the call is made. Each way has a reader of its own, so
// that no other way decides what is known about its array.
let controller!: ReadableByteStreamController;
new ReadableStream({ type: "bytes", start(c) { controller = c; } });
function hand(a: Uint32Array, how: (a: Uint32Array) => void): void { how(a); }
function reader(): ReadableStreamBYOBReader {
  const source = new ReadableStream({ type: "bytes", start(c) { c.enqueue(new Uint8Array(6000)); } });
  return source.getReader({ mode: "byob" });
}
async function answer(a: Uint32Array, how: (request: ReadableStreamBYOBRequest, view: Uint8Array) => void): Promise<void> {
  const source = new ReadableStream({
    type: "bytes",
    pull(c) {
      const request = (c as ReadableByteStreamController).byobRequest!;
      const view = request.view!;
      how(request, new Uint8Array(view.buffer as ArrayBuffer, view.byteOffset, 4));
    },
  });
  await source.getReader({ mode: "byob" }).read(a);
}
function show(label: string, before: number, after: number, length: number, sum: number): void {
  console.log(label, before, after, length, sum);
}

function getKept(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumKept(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function kept(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getKept(a, 3) + sumKept(a, 9);
  a[4] = 7;
  show("kept", before, getKept(a, 3), a.length, sumKept(a, 9));
}

function getEnqueued(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumEnqueued(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function enqueued(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getEnqueued(a, 3) + sumEnqueued(a, 9);
  controller.enqueue(a);
  a[4] = 7;
  show("enqueued", before, getEnqueued(a, 3), a.length, sumEnqueued(a, 9));
}

function getBound(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumBound(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function bound(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getBound(a, 3) + sumBound(a, 9);
  const f = controller.enqueue.bind(controller); f(a);
  a[4] = 7;
  show("bound", before, getBound(a, 3), a.length, sumBound(a, 9));
}

function getCalled(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumCalled(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function called(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getCalled(a, 3) + sumCalled(a, 9);
  controller.enqueue.call(controller, a);
  a[4] = 7;
  show("called", before, getCalled(a, 3), a.length, sumCalled(a, 9));
}

function getApplied(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumApplied(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function applied(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getApplied(a, 3) + sumApplied(a, 9);
  controller.enqueue.apply(controller, [a]);
  a[4] = 7;
  show("applied", before, getApplied(a, 3), a.length, sumApplied(a, 9));
}

function getReflected(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumReflected(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function reflected(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getReflected(a, 3) + sumReflected(a, 9);
  Reflect.apply(controller.enqueue, controller, [a]);
  a[4] = 7;
  show("reflected", before, getReflected(a, 3), a.length, sumReflected(a, 9));
}

function getMapped(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumMapped(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function mapped(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getMapped(a, 3) + sumMapped(a, 9);
  [a].forEach(controller.enqueue as (chunk: Uint32Array) => void, controller);
  a[4] = 7;
  show("mapped", before, getMapped(a, 3), a.length, sumMapped(a, 9));
}

function getTaken(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumTaken(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function taken(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getTaken(a, 3) + sumTaken(a, 9);
  const { enqueue } = controller; enqueue.call(controller, a);
  a[4] = 7;
  show("taken", before, getTaken(a, 3), a.length, sumTaken(a, 9));
}

function getListed(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumListed(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function listed(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getListed(a, 3) + sumListed(a, 9);
  const list = [(x: Uint32Array) => controller.enqueue(x)]; list[0](a);
  a[4] = 7;
  show("listed", before, getListed(a, 3), a.length, sumListed(a, 9));
}

function getHelped(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumHelped(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function helped(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getHelped(a, 3) + sumHelped(a, 9);
  hand(a, (x) => controller.enqueue(x));
  a[4] = 7;
  show("helped", before, getHelped(a, 3), a.length, sumHelped(a, 9));
}

function getKeyed(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumKeyed(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function keyed(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getKeyed(a, 3) + sumKeyed(a, 9);
  controller[["en", "queue"].join("") as "enqueue"](a);
  a[4] = 7;
  show("keyed", before, getKeyed(a, 3), a.length, sumKeyed(a, 9));
}

function getProxied(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumProxied(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function proxied(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getProxied(a, 3) + sumProxied(a, 9);
  new Proxy(controller.enqueue.bind(controller), {})(a);
  a[4] = 7;
  show("proxied", before, getProxied(a, 3), a.length, sumProxied(a, 9));
}

function getOptional(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumOptional(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function optional(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getOptional(a, 3) + sumOptional(a, 9);
  controller?.enqueue?.(a);
  a[4] = 7;
  show("optional", before, getOptional(a, 3), a.length, sumOptional(a, 9));
}

function getSpread(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumSpread(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function spread(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getSpread(a, 3) + sumSpread(a, 9);
  controller.enqueue(...([a] as [Uint32Array]));
  a[4] = 7;
  show("spread", before, getSpread(a, 3), a.length, sumSpread(a, 9));
}

function getStarted(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumStarted(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function started(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getStarted(a, 3) + sumStarted(a, 9);
  new ReadableStream({ type: "bytes", start(c) { c.enqueue(a); } });
  a[4] = 7;
  show("started", before, getStarted(a, 3), a.length, sumStarted(a, 9));
}

function getPulled(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumPulled(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function pulled(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getPulled(a, 3) + sumPulled(a, 9);
  await new ReadableStream({ type: "bytes", pull(c) { c.enqueue(a); } }).getReader().read();
  a[4] = 7;
  show("pulled", before, getPulled(a, 3), a.length, sumPulled(a, 9));
}

function getRead(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumRead(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function read(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getRead(a, 3) + sumRead(a, 9);
  await reader().read(a);
  a[4] = 7;
  show("read", before, getRead(a, 3), a.length, sumRead(a, 9));
}

function getReadBound(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumReadBound(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function readBound(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getReadBound(a, 3) + sumReadBound(a, 9);
  const r = reader(); const f = r.read.bind(r); await f(a);
  a[4] = 7;
  show("readBound", before, getReadBound(a, 3), a.length, sumReadBound(a, 9));
}

function getReadApplied(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumReadApplied(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function readApplied(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getReadApplied(a, 3) + sumReadApplied(a, 9);
  const r = reader(); await Reflect.apply(r.read, r, [a]);
  a[4] = 7;
  show("readApplied", before, getReadApplied(a, 3), a.length, sumReadApplied(a, 9));
}

function getReadLater(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumReadLater(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function readLater(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getReadLater(a, 3) + sumReadLater(a, 9);
  const r = reader(); const f = async (into: Uint32Array) => r.read(into); await f(a);
  a[4] = 7;
  show("readLater", before, getReadLater(a, 3), a.length, sumReadLater(a, 9));
}

function getAnswered(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumAnswered(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function answered(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getAnswered(a, 3) + sumAnswered(a, 9);
  await answer(a, (request, view) => request.respondWithNewView(view));
  a[4] = 7;
  show("answered", before, getAnswered(a, 3), a.length, sumAnswered(a, 9));
}

function getAnsweredBound(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumAnsweredBound(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function answeredBound(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getAnsweredBound(a, 3) + sumAnsweredBound(a, 9);
  await answer(a, (request, view) => { const f = request.respondWithNewView.bind(request); f(view); });
  a[4] = 7;
  show("answeredBound", before, getAnsweredBound(a, 3), a.length, sumAnsweredBound(a, 9));
}

function getReadKeyed(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumReadKeyed(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function readKeyed(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getReadKeyed(a, 3) + sumReadKeyed(a, 9);
  const r = reader(); await r[["re", "ad"].join("") as "read"](a);
  a[4] = 7;
  show("readKeyed", before, getReadKeyed(a, 3), a.length, sumReadKeyed(a, 9));
}

function getAnsweredKeyed(a: Uint32Array, i: number): number { return a[i] + 1; }
function sumAnsweredKeyed(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
async function answeredKeyed(): Promise<void> {
  const a = new Uint32Array(1500);
  a[3] = 41;
  const before = getAnsweredKeyed(a, 3) + sumAnsweredKeyed(a, 9);
  await answer(a, (request, view) => { request[["respondWith", "NewView"].join("") as "respondWithNewView"](view); });
  a[4] = 7;
  show("answeredKeyed", before, getAnsweredKeyed(a, 3), a.length, sumAnsweredKeyed(a, 9));
}

for (const way of [kept, enqueued, bound, called, applied, reflected, mapped, taken, listed, helped, keyed, proxied, optional, spread, started, pulled, read, readBound, readApplied, readLater, answered, answeredBound, readKeyed, answeredKeyed]) await way();
