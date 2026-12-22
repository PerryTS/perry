// R-TA-SITE-NULLISH-VIEW (F3): a binding holds a view through a loop and is
// set to `null` / `undefined` (or another view) inside the loop body, directly
// or by a called closure. The hold refreshes after the write: the first
// access after it throws node's TypeError (or reads the other view).
function mk(n: number, seed: number): [Uint8Array, number] {
  const u8 = new Uint8Array(n + 3);
  for (let i = 0; i < u8.length; i++) u8[i] = (i * seed + 1) & 255;
  return [u8.subarray(2), 1];
}
let steps = 0;

function later(n: number, at: number, z: any): number {
  let [d, one] = mk(n, 3);
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i === at) d = z;
    s += d[i] * one;
    steps++;
  }
  return s;
}

function laterStore(n: number, at: number, z: any, out: Uint8Array): void {
  let [d] = mk(n, 5);
  for (let i = 0; i < n; i++) {
    out[i] = d[i];
    if (i === at) d = z;
    d[i] = i;
    steps++;
  }
}

function laterUpdate(n: number, at: number, z: any): number {
  let [d] = mk(n, 7);
  const first = d;
  for (let i = 0; i < n; i++) {
    if (i === at) d = z;
    d[i]++;
    d[i] += 2;
    steps++;
  }
  return first[0] + first[n - 1];
}

function laterClosure(n: number, at: number, z: any): number {
  let [d] = mk(n, 3);
  const kill = () => {
    d = z;
  };
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i === at) kill();
    s += d[i];
    steps++;
  }
  return s;
}

function laterClosureStore(n: number, at: number, z: any, out: Uint8Array): void {
  let [d] = mk(n, 5);
  const kill = () => {
    d = z;
  };
  for (let i = 0; i < n; i++) {
    out[i] = d[i];
    if (i === at) kill();
    d[i] = i;
    steps++;
  }
}

function laterMatch(n: number, at: number, z: any): number {
  let [d] = mk(n, 0);
  let m = 0;
  while (m < n && d[m] === d[m + 1]) {
    m++;
    if (m === at) d = z;
  }
  return m;
}

const show = (t: Uint8Array) => Array.from(t).join(",");
const [other] = mk(16, 11);
const zs: any[] = [null, undefined, other];
for (let zi = 0; zi < zs.length; zi++) {
  const z = zs[zi];
  for (const at of [0, 3, 7, 99]) {
    const tag = `${zi}/${at}`;
    const out = new Uint8Array(8);
    const tryIt = (name: string, f: () => unknown) => {
      steps = 0;
      try {
        console.log(name, tag, "ok", String(f()), steps);
      } catch (e: any) {
        console.log(name, tag, e instanceof TypeError, e.constructor.name, e.message, steps);
      }
    };
    tryIt("later", () => later(8, at, z));
    tryIt("laterStore", () => { out.fill(0); try { laterStore(8, at, z, out); } finally { console.log("  out", show(out)); } });
    tryIt("laterUpdate", () => laterUpdate(8, at, z));
    tryIt("laterClosure", () => later(8, at, z) + laterClosure(8, at, z));
    tryIt("laterClosureStore", () => { out.fill(0); try { laterClosureStore(8, at, z, out); } finally { console.log("  out", show(out)); } });
    tryIt("laterMatch", () => laterMatch(8, at, z));
  }
}
console.log(show(other));
