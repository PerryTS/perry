// SATBSTATIC1 GC smoke: a store whose VALUE is no heap pointer (null, a String
// literal, a number) still drops the slot's old word, and while a full cycle
// marks that word must be logged (SATB). Old holders own old Items; each Item
// is moved out of its holder (`x = h.next`), the slot is overwritten with a
// non-pointer (the compiled SATB-only arm runs while full cycles open), and x
// is stored into an old array. Whether a cycle's mark passes between the two
// stores is up to the collector's pacing, so this run is a smoke test of the
// emitted arm, not a deterministic witness: that one is the runtime test
// gc/tests/satb_nonpointer_store.rs (its unbarriered twin loses the object).
class Item {
  v: number; w: number;
  constructor(v: number) { this.v = v; this.w = v ^ 0x5a5a; }
}
class Holder {
  next: any = null;
  constructor(v: number) { this.next = new Item(v); }
  put(it: Item): void { this.next = it; }
  clear(): void { this.next = null; }
  lit(): void { this.next = "gone"; }
  num(x: number): void { this.next = x + 1; }
}
class Junk { a = 0; b = 0; c = 0; next: Junk | null = null; }
const H = Number(process.env.HOLDERS || "4000");
const ROUNDS = Number(process.env.ROUNDS || "24");
const KEEPMASK = Number(process.env.KEEPMASK || "7");
const holders: Holder[] = [];
const saved: any[] = [];
for (let i = 0; i < H; i++) { holders.push(new Holder(i)); saved.push(null); }
let keep: Junk | null = null;
let sink = 0;
function churn(n: number, round: number): void {
  for (let i = 0; i < n; i++) {
    const j = new Junk(); j.a = i; j.b = round; j.c = -i;
    if ((i & KEEPMASK) === 0) { j.next = keep; keep = j; }
    sink += j.a & 1;
  }
}
// Age the holders and the saved array into the old generation.
for (let r = 0; r < 40; r++) churn(20000, r);
let bad = 0;
for (let round = 0; round < ROUNDS; round++) {
  const tag = (round + 1) * 100000;
  for (let i = 0; i < H; i++) holders[i].put(new Item(tag + i));
  // Promote the new Items (several minors) while the old generation grows.
  churn(400000, round);
  // Move each Item out under a non-pointer overwrite, with allocation in
  // between so a cycle's marking steps interleave with the moves.
  for (let i = 0; i < H; i++) {
    const h = holders[i];
    const x = h.next;
    const mode = (i + round) % 4;
    if (mode === 0) h.clear();
    else if (mode === 1) h.lit();
    else if (mode === 2) h.num(i);
    else h.next = null;
    saved[i] = x;
    churn(40, round);
  }
  // Finish whatever cycle is open; the nursery and freed old cells are reused.
  churn(600000, round);
  for (let i = 0; i < H; i++) {
    const x = saved[i];
    if (x === null || x.v !== tag + i || x.w !== ((tag + i) ^ 0x5a5a)) bad++;
    saved[i] = null;
  }
  if ((round & 7) === 7) keep = null;
}
console.log("done bad=" + bad + " sink=" + (sink & 0xffff));
