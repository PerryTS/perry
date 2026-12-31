// Young collections that promote survivors while a full collection is open.
// Half of the fresh objects survive, survivors age into the old generation,
// old batches die, and `out` grows as a young large array. A cell freed while
// something still names it shows as `bad` > 0 or as a crash.
// N, H and ROUNDS size the run; the defaults finish in a few seconds.
class N { a = 0; b = 0; c = 0; d = 0; next: N | null = null; }
function mk(i: number): N { const o = new N(); o.a = i; o.b = i ^ 0x5a5a; return o; }
function sleep(ms: number): Promise<void> { return new Promise<void>((r) => setTimeout(r, ms)); }
const held: (N | null)[] = []; for (let i = 0; i < 200; i++) held.push(null);
let sink = 0;
let bad = 0;
function burst(n: number, base: number, slot: number): void {
  const out: N[] = [];
  let head: N | null = null;
  for (let i = 0; i < n; i++) {
    const keep = mk(base + i);
    const dead = mk(i);
    sink += dead.a & 1;
    keep.next = head; head = keep;
    if ((i & 3) === 0) out.push(keep);
  }
  for (let j = 0; j < out.length; j++) { const o = out[j]; if (o.a !== base + j * 4 || o.b !== ((base + j * 4) ^ 0x5a5a)) bad++; }
  let k = n - 1;
  for (let p: N | null = head; p !== null; p = p.next) { if (p.a !== base + k) bad++; k--; }
  held[slot] = head;
}
async function main(): Promise<void> {
  const rounds = Number(process.env.ROUNDS || "12");
  const n = Number(process.env.N || "400000");
  const slots = Number(process.env.H || "3");
  for (let r = 0; r < rounds; r++) { burst(n + r * 1000, r * 1003, r % slots); await sleep(1 + r % 3); }
  console.log("done bad=" + bad + " sink=" + (sink & 0xffff));
}
main();
