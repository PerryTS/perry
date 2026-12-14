// BARRIER1 GC test: OLD holders whose object-only field (`child`, always a Kid)
// is set to YOUNG Kids, then read back after several minor collections (and
// while full cycles open, `keep` grows the old generation). The store is the
// proven class-field store with no value test (object-only kind); the barrier's
// remembered-set and SATB work must still run, or a minor frees a live Kid and
// the nursery reuses its memory before the read.
class Kid {
  v: number; w: number;
  constructor(v: number) { this.v = v; this.w = v ^ 0x3c3c; }
}
class Holder {
  child: Kid;
  constructor(v: number) { this.child = new Kid(v); }
  put(k: Kid): void { this.child = k; }
}
class Junk { a = 0; b = 0; c = 0; next: Junk | null = null; }
const H = Number(process.env.HOLDERS || "3000");
const ROUNDS = Number(process.env.ROUNDS || "48");
const holders: Holder[] = [];
for (let i = 0; i < H; i++) holders.push(new Holder(i));
let keep: Junk | null = null;
// Age the holders into the old generation.
for (let r = 0; r < 60; r++) {
  for (let i = 0; i < 20000; i++) { const j = new Junk(); j.a = i; if ((i & 63) === 0) { j.next = keep; keep = j; } }
}
let bad = 0;
let sink = 0;
let tag = 0;
for (let round = 0; round < ROUNDS; round++) {
  if ((round & 3) === 0) {
    tag = round * 100000;
    for (let i = 0; i < H; i++) holders[i].put(new Kid(tag + i));
  }
  // Enough garbage for several minors; the nursery is reused before the read.
  for (let i = 0; i < 300000; i++) { const j = new Junk(); j.a = i; j.b = round; j.c = -i; if ((i & 511) === 0) { j.next = keep; keep = j; } sink += j.a & 1; }
  for (let i = 0; i < H; i++) {
    const k = holders[i].child;
    if (k.v !== tag + i || k.w !== ((tag + i) ^ 0x3c3c)) bad++;
  }
  if ((round & 15) === 15) keep = null;
}
console.log("done bad=" + bad + " sink=" + (sink & 0xffff));
