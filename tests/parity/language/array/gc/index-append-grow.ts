// R-APPEND-GROW under a moving collection: every append below fills a full
// array (capacity 0, 16, 32, ...) right after allocating the stored value, so
// a scheduled collection at that allocation or at a loop poll moves the array
// between its growth and the next store. Reads of earlier elements after each
// growth must see the copied storage, never the forwarded original.

interface Cell { v: number; }

function build(n: number, seed: number): Cell[] {
  const out: Cell[] = [];
  for (let i = 0; i < n; i++) {
    out[i] = { v: seed + i };
    if (i > 0) out[i].v += out[i - 1].v & 7;
  }
  return out;
}

let total = 0;
const keep: Cell[][] = [];
for (let r = 0; r < 3000; r++) {
  const a = build(1 + (r % 40), r);
  const b: Cell[] = [];
  for (let j = 0; j < a.length; j++) b[b.length] = a[a.length - 1 - j];
  if (r % 100 === 0) keep.push(a);
  for (let j = 0; j < b.length; j++) total = (total + b[j].v * (j + 1)) % 1000000007;
}
for (const a of keep) total = (total + a.length + a[a.length - 1].v) % 1000000007;
console.log(total);
