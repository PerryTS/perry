// R-LANE-UPDATE / R-TOINT32-LOCAL parity fixture, part 2: integer keys at
// 2^31 and 2^32-1, missed reads in the key, buffers detached or resized
// between updates, valueOf through `any`, updates inside ?: arms and on the
// right side of && / ||, bindings in their dead zone. Every line must match node.
const out: string[] = [];
function log(...xs: unknown[]): void {
  out.push(xs.map((x) => (typeof x === "number" && Object.is(x, -0) ? "-0" : String(x))).join(" "));
}
function sum(a: ArrayLike<number>): string {
  let s = 0;
  let nz = 0;
  for (let i = 0; i < a.length; i++) { s += a[i] * (i + 1); if (a[i] !== 0) nz++; }
  return s + "/" + nz;
}
function own(a: any): string {
  return Object.keys(a).filter((k) => !/^[0-9]+$/.test(k)).map((k) => k + "=" + a[k]).join(",");
}
function attempt(name: string, f: () => unknown): void {
  try { log(name, f()); } catch (e) { log(name, "threw", (e as Error).name); }
}

// Keys at and past 2^31, at 2^32-1 and 2^32: never an element, never a store.
function wideKeys(h: Uint32Array, w: Uint32Array, n: number, base: number): void {
  const r: unknown[] = [];
  for (let i = 0; i < n; i++) {
    r.push(h[w[i]]++);
    r.push(++h[w[i] - 4294967290]);
    r.push(h[base + i]++);
    r.push(h[(base + i) | 0]--);
    r.push(h[(base + i) >>> 0]++);
    r.push(h[w[i] >>> 1]++);
    r.push(h[w[i] & 7]++);
  }
  log("wide", r.join(","), sum(h), own(h));
}

// A read in the key that misses: `undefined` as the key, NaN after an operator.
function missKeys(h: Uint16Array, buf: Uint8Array, n: number): void {
  const r: unknown[] = [];
  for (let i = 0; i < n; i++) {
    r.push(h[buf[i]]++);
    r.push(h[buf[i] + 1]++);
    r.push(--h[buf[i] - buf[i + 1]]);
    r.push(h[buf[i] & 15]++);
    r.push(h[(buf[i] | 0) + 2]--);
    r.push(h[Math.abs(buf[i] - 300)]++);
  }
  log("miss", r.join(","), sum(h), own(h));
}

// Each update re-reads the buffer: detached or shrunk between two updates.
function detachMidway(): void {
  const ab: any = new ArrayBuffer(32);
  const buf = new Uint8Array(ab);
  for (let i = 0; i < 32; i++) buf[i] = i * 7;
  const h = new Uint32Array(256);
  const r: unknown[] = [];
  for (let i = 0; i < 20; i++) {
    if (i === 10 && typeof ab.transfer === "function") ab.transfer();
    r.push(h[buf[i]]++, h[buf[i] + 1]++);
  }
  log("detachKey", r.join(","), sum(h), own(h));
  const tab: any = new ArrayBuffer(1024);
  const target = new Uint32Array(tab);
  const keys = new Uint8Array([1, 2, 3, 250, 255, 0]);
  const t: unknown[] = [];
  for (let i = 0; i < 6; i++) {
    if (i === 3 && typeof tab.transfer === "function") tab.transfer();
    t.push(target[keys[i]]++, ++target[keys[i] + 1]);
  }
  log("detachTarget", t.join(","), target.length, own(target));
  const AB: any = ArrayBuffer;
  let rb: any = null;
  try { rb = new AB(64, { maxByteLength: 256 }); } catch (err) { rb = null; }
  if (rb !== null && typeof rb.resize === "function") {
    const tracking = new Uint8Array(rb);
    const hh = new Uint16Array(rb);
    for (let i = 0; i < 64; i++) tracking[i] = (i * 13) & 31;
    const s: unknown[] = [];
    for (let i = 0; i < 40; i++) {
      if (i === 12) rb.resize(20);
      if (i === 25) rb.resize(200);
      s.push(hh[tracking[i]]++, hh[tracking[i] + 60]++);
    }
    log("resize", s.join(","), tracking.length, hh.length, sum(hh));
  }
}

// valueOf / toString of a key through `any`, and a key tree beside it.
function viaAny(): void {
  let order = "";
  const h = new Int32Array(16);
  const buf = new Uint8Array([3, 4, 5]);
  const k: any = { valueOf() { order += "v"; return 2; }, toString() { order += "t"; return "6"; } };
  const n: any = { valueOf() { order += "n"; return 1; } };
  const r: unknown[] = [];
  r.push(h[k]++, h[buf[0] + k]++, h[buf[1] - n]++, h[(buf[2] as any) + "1"]++, h[buf[0] | k]++);
  const hx: any = h;
  r.push(hx[buf[0]]++, hx[k]--);
  log("any", r.join(","), order, Array.from(h).join(","), own(h));
}

// Updates inside ?: arms and on the right side of && / ||: only the taken
// side runs; its receiver may be undefined or a getter when not taken.
function arms(n: number, o: any, p: any): void {
  const h = new Uint32Array(64);
  const g = new Int16Array(64);
  const buf = new Uint8Array([1, 9, 17, 25, 33, 41, 49, 57]);
  const r: unknown[] = [];
  for (let i = 0; i < n; i++) {
    r.push(i & 1 ? h[buf[i]]++ : g[buf[i] + 1]--);
    r.push(i < 4 ? o.f[buf[i] & 7]++ : 0);
    r.push(i >= 4 && p.f[buf[i] & 7]++);
    r.push(i < 4 || p.f[buf[i] & 7]--);
    r.push((i & 2) === 0 ? ++h[buf[i] + 2] : --h[buf[i] + 3]);
    r.push(i > 100 && h[buf[i] & 3]++);
  }
  log("arms", r.join(","), sum(h), sum(g));
}

// A binding in its dead zone in the key, in an untaken arm, and a const of
// one switch clause read in another clause.
function deadZone(sel: number): void {
  const h = new Uint32Array(16);
  const buf = new Uint8Array([2, 3]);
  attempt("tdzKey", () => {
    const f = () => h[buf[k]]++;
    const r = f();
    let k = 0;
    return r + k;
  });
  attempt("tdzArm", () => {
    const f = (c: boolean) => (c ? h[buf[j] & 7]++ : 5);
    const r = f(false);
    let j = 1;
    return r + "," + f(true) + "," + j;
  });
  attempt("tdzOr", () => {
    const f = (c: boolean) => c || h[buf[m] + 1]++;
    const r = f(true);
    const m = 0;
    return r + "," + f(false) + "," + m;
  });
  attempt("switch", () => {
    let r = 0;
    switch (sel) {
      case 0:
        const low = buf[1];
        r = (low | 0) + (low << 2);
        break;
      case 1:
        r = low & 1;
        break;
    }
    return r;
  });
  attempt("hoisted", () => {
    function g(): number { return low2 ^ 1; }
    const r = g();
    const low2 = buf[0];
    return r + low2;
  });
}

// ToInt32 locals at the int32 edges, and one read that misses.
function toint32Edges(a: Uint32Array, b: Int32Array, i: number): void {
  const x = a[i];
  const y = b[i];
  log("edges", x | 0, x >>> 0, x >> 31, x & 0xffff, x ^ 0x80000000, y >>> 0, y << 1, y >> 1, (x | 0) + (y | 0), 1 << x, y >>> x);
}

const w = new Uint32Array([4294967295, 2147483648, 2147483647, 4294967294, 0, 1, 7, 4294967296 % 7]);
wideKeys(new Uint32Array(16), w, 8, 2147483646);
wideKeys(new Uint32Array(16), w, 8, 4294967293);
wideKeys(new Uint32Array(16), w, 8, -3);
const mb = new Uint8Array([0, 5, 250, 255, 9, 1]);
missKeys(new Uint16Array(300), mb, 8);
missKeys(new Uint16Array(300), mb.subarray(4), 4);
detachMidway();
viaAny();
arms(8, { f: new Uint8Array(8) }, { f: new Uint32Array(8) });
arms(4, { f: new Uint8Array(8) }, undefined);
arms(8, { f: new Uint8Array(8) }, { get f() { log("getter"); return new Uint16Array(8); } });
attempt("armsUndef", () => { arms(6, undefined, undefined); return "ok"; });
deadZone(0);
deadZone(1);
{
  const a = new Uint32Array([4294967295, 2147483648, 2147483647, 0]);
  const b = new Int32Array([-2147483648, 2147483647, -1, 0]);
  for (const i of [0, 1, 2, 3, 4, -1]) toint32Edges(a, b, i);
}
console.log(out.join("\n"));
