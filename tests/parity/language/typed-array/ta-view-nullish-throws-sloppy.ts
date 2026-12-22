// R-TA-SITE-NULLISH-VIEW (F2, F6): every element form on a receiver that is a
// `subarray` view, `undefined` or `null`. A view takes the inline arm; the
// other two throw node's TypeError at the access that reaches them, after
// every earlier side effect and with the operands evaluated in node's order.
let steps = 0;
const log: string[] = [];
function k(): number {
  log.push("k");
  return 1;
}
function v(): number {
  log.push("v");
  return 7;
}
function ka(): any {
  log.push("ka");
  return 2;
}
function va(): any {
  log.push("va");
  return { valueOf() { log.push("valueOf"); return 9; } };
}

function getOne(d: Uint8Array, i: number): number { steps++; return d[i]; }
function setOne(d: Uint8Array, i: number, x: number): void { steps++; d[i] = x; steps++; }
function incOne(d: Uint8Array, i: number): number { steps++; return d[i]++; }
function preDec(d: Uint8Array, i: number): number { steps++; return --d[i]; }
function addOne(d: Uint8Array, i: number, x: number): number { steps++; return (d[i] += x); }
function setStr(d: Uint8Array, i: number, x: any): void { steps++; d[i] = x; steps++; }

function loopRead(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { steps++; s += d[i]; }
  return s;
}
function loopStore(d: Uint8Array, n: number, out: Int32Array): void {
  for (let i = 0; i < n; i++) { out[i] = i + 1; d[i] = i * 3; }
}
function loopInc(d: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) { steps++; d[i]++; }
}
function loopAdd(d: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) { steps++; d[i] += i; }
}
// A u8 arithmetic store (the i32 lane) fed by a lane read.
function u8Lane(d: Uint8Array, i: number, j: number): void { steps++; d[i] = (d[j] + 200) & 255; steps++; }
function u8LaneLoop(d: Uint8Array, n: number): void {
  for (let i = 1; i < n; i++) { steps++; d[i] = (d[i - 1] + d[i]) & 255; }
}
// An i32 compare of two element reads, and the matcher loop.
function cmp(d: Uint8Array, a: number, b: number): boolean { steps++; return d[a] === d[b]; }
function cmpLt(d: Uint8Array, a: number): boolean { steps++; return d[a] < 9; }
function match(d: Uint8Array, a: number, b: number, n: number): number {
  let m = 0;
  while (m < n && d[a + m] === d[b + m]) { m++; steps++; }
  return m;
}
function i32Read(d: Uint8Array, i: number): number { steps++; return (d[i] | 0) + ((d[i + 1] << 8) | 0); }

// Evaluation order: the key and the value run before the TypeError where
// node runs them.
function setKV(d: Uint8Array): void { d[k()] = v(); }
function addKV(d: Uint8Array): void { d[k()] += v(); }
function incK(d: Uint8Array): void { d[k()]++; }
function getK(d: Uint8Array): number { return d[k()]; }
function setKVa(d: Uint8Array): void { d[ka()] = va(); }
function addKVa(d: Uint8Array): void { d[ka()] += va(); }
function incKa(d: Uint8Array): void { d[ka()]++; }
function getKa(d: Uint8Array): number { return d[ka()]; }
function loopKV(d: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) d[k() + i] = v() + i;
}

const show = (t: any) => (t ? Array.from(t as Uint8Array).join(",") : String(t));
function fresh(): Uint8Array {
  const own = new Uint8Array(12);
  for (let i = 0; i < own.length; i++) own[i] = (i * 5 + 1) & 255;
  return own.subarray(2, 10);
}
const recvs: (Uint8Array | undefined | null)[] = [fresh(), undefined, null];

function run(name: string, f: (d: Uint8Array) => unknown): void {
  for (let r = 0; r < recvs.length; r++) {
    if (r === 0) recvs[0] = fresh();
    const d = recvs[r] as Uint8Array;
    steps = 0;
    log.length = 0;
    try {
      const out = f(d);
      console.log(name, r, "ok", String(out), steps, log.join(""), show(d));
    } catch (e: any) {
      console.log(name, r, e instanceof TypeError, e.constructor.name, e.message, steps, log.join(""));
    }
  }
}

run("getOne", (d) => getOne(d, 3));
run("getOob", (d) => getOne(d, 99));
run("getFrac", (d) => getOne(d, 1.5));
run("setOne", (d) => setOne(d, 3, 77));
run("setOob", (d) => setOne(d, 99, 77));
run("incOne", (d) => incOne(d, 2));
run("preDec", (d) => preDec(d, 2));
run("addOne", (d) => addOne(d, 2, 300));
run("setStr", (d) => setStr(d, 1, "12"));
run("setObj", (d) => setStr(d, 1, va()));
run("loopRead", (d) => loopRead(d, 8));
run("loopReadOob", (d) => loopRead(d, 12));
const out = new Int32Array(8);
run("loopStore", (d) => { out.fill(0); try { loopStore(d, 8, out); } finally { console.log("  out", show(out)); } });
run("loopInc", (d) => loopInc(d, 8));
run("loopAdd", (d) => loopAdd(d, 8));
run("u8Lane", (d) => u8Lane(d, 1, 2));
run("u8LaneLoop", (d) => u8LaneLoop(d, 8));
run("cmp", (d) => cmp(d, 1, 1));
run("cmpNe", (d) => cmp(d, 1, 2));
run("cmpOob", (d) => cmp(d, 1, 50));
run("cmpLt", (d) => cmpLt(d, 0));
run("match", (d) => match(d, 0, 0, 5));
run("matchOob", (d) => match(d, 4, 4, 9));
run("i32Read", (d) => i32Read(d, 2));
run("setKV", setKV);
run("addKV", addKV);
run("incK", incK);
run("getK", getK);
run("setKVa", setKVa);
run("addKVa", addKVa);
run("incKa", incKa);
run("getKa", getKa);
run("loopKV", (d) => loopKV(d, 3));
console.log("sloppy", (function (this: any) { return this !== undefined; })());
