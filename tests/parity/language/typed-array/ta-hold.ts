// R-TA-HOLD: a proven typed-array binding keeps its length and element base
// in slots while a loop runs; they are recomputed after every call. Each loop
// here reads and writes the receiver on every iteration, and at i == 10 a
// valueOf (a runtime call, so the loop stays held) detaches the receiver's
// buffer, replaces the module global, or allocates. Functions, methods,
// closures and a generator (never held) must all agree with node.
let G: Uint8Array = new Uint8Array(64);
let fired = 0;
const keep: any[] = [];
function reset(): void {
  fired = 0;
  G = new Uint8Array(64);
  for (let q = 0; q < 64; q++) G[q] = (q * 7 + 3) & 255;
}
function detach(): void { if (fired) return; fired = 1; G.buffer.transfer(); }
function replace(): void { if (fired) return; fired = 1; G = new Uint8Array(16); G.fill(9); }
function churn(): void { for (let q = 0; q < 2000; q++) keep[q & 1023] = [q, 'x' + q]; }
const viaDetach: any = { valueOf() { detach(); return 1; } };
const viaReplace: any = { valueOf() { replace(); return 1; } };
const viaChurn: any = { valueOf() { churn(); return 1; } };

function onGlobal(n: number, o: any): string {
  let s = 0; let u = 0; let i = 0;
  while (i < n) {
    const v = G[i];
    if (v === undefined) u++; else s += v;
    if (i === 10) s = s + o;
    G[i] = s & 127;
    i++;
  }
  return s + '|' + u + '|' + G.length + '|' + G[3];
}
function onParam(a: Uint8Array, n: number, o: any): string {
  let s = 0; let u = 0; let i = 0;
  while (i < n) {
    const v = a[i];
    if (v === undefined) u++; else s += v;
    if (i === 10) s = s + o;
    a[i] = s & 127;
    i++;
  }
  return s + '|' + u + '|' + a.length + '|' + a[3];
}
class Scanner {
  k = 3;
  scan(a: Uint8Array, n: number, o: any): string {
    let s = 0; let u = 0; let i = 0;
    while (i < n) {
      const v = a[i];
      if (v === undefined) u++; else s += v * this.k;
      if (i === 10) s = s + o;
      a[i] = s & 127;
      i++;
    }
    return s + '|' + u + '|' + a.length;
  }
}
const scanClosure = (a: Uint8Array, n: number, o: any): string => {
  let s = 0; let u = 0; let i = 0;
  do {
    const v = a[i];
    if (v === undefined) u++; else s += v;
    if (i === 10) s = s + o;
    a[i] = s & 127;
    i++;
  } while (i < n);
  return s + '|' + u + '|' + a.length;
};
function* walk(a: Uint8Array, n: number): Generator<number> {
  let i = 0;
  while (i < n) {
    const v = a[i];
    a[i] = (v === undefined ? 1 : v + 1) & 255;
    yield v === undefined ? -1 : v + a[i];
    i++;
  }
}

const out: string[] = [];
for (const [name, o] of [['detach', viaDetach], ['replace', viaReplace], ['churn', viaChurn]] as [string, any][]) {
  reset(); out.push(name + ' global ' + onGlobal(40, o));
  reset(); out.push(name + ' param ' + onParam(G, 40, o));
  reset(); out.push(name + ' method ' + new Scanner().scan(G, 40, o));
  reset(); out.push(name + ' closure ' + scanClosure(G, 40, o));
}
reset();
const g = walk(G, 20);
const seen: number[] = [];
for (let q = 0; q < 20; q++) {
  if (q === 5) detach();
  const r = g.next();
  seen.push(r.done ? -2 : (r.value as number));
}
out.push('generator ' + seen.join(','));
for (const line of out) console.log(line);
