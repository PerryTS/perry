// One deterministic program that drives the collector the ways real programs
// do: churn, a growing live set, old objects written with young ones, holes,
// large arrays, byte buffers, keyed tables, values held only by a stack frame,
// and work spread over timers. Every phase checks what it built and prints one
// checksum line; the output is the same on every engine and every run.
// GCSTRESS_SCALE (default 4) scales the sizes.
const SCALE = Number(process.env.GCSTRESS_SCALE || "4");
let bad = 0;

class Cell { id = 0; tag = 0; next: Cell | null = null; peer: Cell | null = null; }
class Wide { id = 0; a = 0; b = 0; c = 0; d = 0; e = 0; f = 0; name = ""; kids: Cell[] = []; }

function cell(id: number): Cell { const c = new Cell(); c.id = id; c.tag = (id * 31) ^ 0x2b2b; return c; }
function ok(c: Cell | null, id: number): number {
  if (c === null || c.id !== id || c.tag !== ((id * 31) ^ 0x2b2b)) { bad++; return 0; }
  return id & 0xff;
}
function mix(h: number, v: number): number { return ((h * 33) ^ v) >>> 0; }
function sleep(ms: number): Promise<void> { return new Promise<void>((r) => setTimeout(r, ms)); }
function line(phase: string, h: number): void { console.log(phase + " " + (h >>> 0).toString(16)); }

// Short-lived objects; one in 64 is kept in a ring that is old long before it is written.
function churn(): number {
  const ring: (Cell | null)[] = [];
  for (let i = 0; i < 512; i++) ring.push(null);
  let h = 7;
  const n = 300000 * SCALE;
  for (let i = 0; i < n; i++) {
    const c = cell(i);
    const dead = cell(i + 1);
    h = mix(h, dead.tag & 3);
    if ((i & 63) === 0) {
      const slot = (i >> 6) & 511;
      const before = ring[slot];
      if (before !== null) h = mix(h, ok(before, i - 512 * 64));
      ring[slot] = c;
    }
  }
  return h;
}

// A live set that grows, is checked, and stays.
function ramp(): Wide[] {
  const live: Wide[] = [];
  const n = 20000 * SCALE;
  for (let i = 0; i < n; i++) {
    const w = new Wide();
    w.id = i; w.a = i + 1; w.f = i ^ 0x77; w.name = "w" + i;
    for (let k = 0; k < 3; k++) w.kids.push(cell(i * 3 + k));
    live.push(w);
  }
  return live;
}
function checkLive(live: Wide[]): number {
  let h = 11;
  for (let i = 0; i < live.length; i++) {
    const w = live[i];
    if (w.id !== i || w.a !== i + 1 || w.f !== (i ^ 0x77) || w.name !== "w" + i || w.kids.length !== 3) bad++;
    for (let k = 0; k < w.kids.length; k++) h = mix(h, ok(w.kids[k], w.kids[k].id));
  }
  return h;
}

// Old objects are written with fresh ones, round after round; only the old
// object names the fresh one when the next young collection runs.
function crossWrites(live: Wide[]): number {
  let h = 13;
  const rounds = 40;
  for (let r = 0; r < rounds; r++) {
    for (let i = r & 7; i < live.length; i += 8) {
      const w = live[i];
      const fresh = cell(i * 7 + r);
      fresh.peer = cell(i * 7 + r + 1);
      w.kids[r % 3] = fresh;
      const dead = cell(r);
      h = mix(h, dead.id & 1);
    }
    for (let i = r & 7; i < live.length; i += 8) {
      const c = live[i].kids[r % 3];
      h = mix(h, ok(c, i * 7 + r));
      h = mix(h, ok(c.peer, i * 7 + r + 1));
    }
  }
  return h;
}

// Every other object dies, then cells of other sizes fill the holes.
function fragment(live: Wide[]): number {
  let h = 17;
  for (let i = 0; i < live.length; i += 2) live[i].kids = [];
  const strings: string[] = [];
  const arrays: number[][] = [];
  const n = 15000 * SCALE;
  for (let i = 0; i < n; i++) {
    strings.push("s" + i + ":" + (i * 2654435761 >>> 0).toString(36));
    const a: number[] = [];
    for (let k = 0; k < (i & 15); k++) a.push(i + k);
    arrays.push(a);
  }
  for (let i = 0; i < n; i++) {
    if (strings[i] !== "s" + i + ":" + (i * 2654435761 >>> 0).toString(36)) bad++;
    const a = arrays[i];
    if (a.length !== (i & 15)) bad++;
    for (let k = 0; k < a.length; k++) h = mix(h, a[k] & 0xff);
    h = mix(h, strings[i].length);
  }
  return h;
}

// Large arrays grown by push, holding young objects.
function bigArrays(): number {
  let h = 19;
  for (let round = 0; round < 6; round++) {
    const big: Cell[] = [];
    const n = 30000 * SCALE;
    for (let i = 0; i < n; i++) big.push(cell(round * n + i));
    for (let i = 0; i < n; i += 97) h = mix(h, ok(big[i], round * n + i));
    h = mix(h, big.length);
  }
  return h;
}

// Byte buffers of many sizes, with their content checked.
function buffers(): number {
  let h = 23;
  const keep: Uint8Array[] = [];
  for (let i = 0; i < 4000 * SCALE; i++) {
    const len = 16 + ((i * 37) & 2047);
    const u = new Uint8Array(len);
    for (let k = 0; k < len; k += 13) u[k] = (i + k) & 0xff;
    if ((i & 7) === 0) keep.push(u);
    if (keep.length > 256) keep.shift();
  }
  for (let j = 0; j < keep.length; j++) {
    const u = keep[j];
    for (let k = 0; k < u.length; k += 13) h = mix(h, u[k]);
  }
  const f = new Float64Array(5000 * SCALE);
  for (let i = 0; i < f.length; i++) f[i] = i * 0.5;
  for (let i = 0; i < f.length; i += 101) h = mix(h, f[i] | 0);
  return h;
}

// Maps and sets keyed by objects and by built strings; half the entries are deleted.
function tables(): number {
  let h = 29;
  const byKey = new Map<string, Cell>();
  const byObj = new Map<Cell, number>();
  const seen = new Set<Cell>();
  const keys: Cell[] = [];
  const n = 20000 * SCALE;
  for (let i = 0; i < n; i++) {
    const c = cell(i);
    byKey.set("k" + i, c);
    byObj.set(c, i);
    seen.add(c);
    keys.push(c);
  }
  for (let i = 0; i < n; i += 2) { byKey.delete("k" + i); byObj.delete(keys[i]); seen.delete(keys[i]); }
  for (let i = 0; i < n; i++) cell(i);
  for (let i = 1; i < n; i += 2) {
    h = mix(h, ok(byKey.get("k" + i) || null, i));
    if (byObj.get(keys[i]) !== i || !seen.has(keys[i])) bad++;
  }
  if (byKey.size !== n >> 1 || byObj.size !== n >> 1 || seen.size !== n >> 1) bad++;
  const rec: Record<string, number> = {};
  for (let i = 0; i < 2000; i++) rec["p" + (i % 500)] = i;
  for (let i = 0; i < 500; i++) h = mix(h, rec["p" + i]);
  return h;
}

// Values that only a stack frame names while deeper frames allocate.
function deep(depth: number, id: number): number {
  const mine = cell(id);
  const pair = [cell(id + 1), cell(id + 2)];
  let h = 31;
  if (depth > 0) h = mix(h, deep(depth - 1, id + 3));
  else for (let i = 0; i < 20000; i++) h = mix(h, cell(i).tag & 1);
  h = mix(h, ok(mine, id));
  h = mix(h, ok(pair[0], id + 1));
  h = mix(h, ok(pair[1], id + 2));
  return h;
}
function stackOnly(): number {
  let h = 37;
  for (let r = 0; r < 60 * SCALE; r++) h = mix(h, deep(40, r * 1000));
  const fns: (() => number)[] = [];
  for (let i = 0; i < 2000; i++) { const c = cell(i); fns.push(() => ok(c, i)); }
  for (let i = 0; i < 100000 * SCALE; i++) cell(i);
  for (let i = 0; i < fns.length; i++) h = mix(h, fns[i]());
  return h;
}

// Work spread over timers, with live values held across each wait.
async function bursts(): Promise<number> {
  let h = 41;
  for (let r = 0; r < 12; r++) {
    const mine: Cell[] = [];
    for (let i = 0; i < 20000 * SCALE; i++) { const c = cell(r * 100000 + i); if ((i & 15) === 0) mine.push(c); }
    await sleep(1 + (r % 3));
    for (let i = 0; i < 20000 * SCALE; i++) cell(i);
    for (let j = 0; j < mine.length; j++) h = mix(h, ok(mine[j], r * 100000 + j * 16));
  }
  return h;
}

async function main(): Promise<void> {
  line("churn", churn());
  const live = ramp();
  line("ramp", checkLive(live));
  line("cross", crossWrites(live));
  line("fragment", fragment(live));
  line("bigarrays", bigArrays());
  line("buffers", buffers());
  line("tables", tables());
  line("stack", stackOnly());
  line("bursts", await bursts());
  let h = 43;
  for (let i = 1; i < live.length; i += 2) for (let k = 0; k < 3; k++) h = mix(h, live[i].kids[k].id & 0xff);
  line("live", h);
  console.log("done bad=" + bad);
}
main();
