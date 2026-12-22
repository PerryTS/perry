// R-INT-CELL under collection: every cell update is next to an allocation,
// so minors (and evacuation) move the scope object between updates.
function make(seed: number) {
  let a = seed & 1023, b = 0;
  const keep: number[][] = [];
  const step = () => {
    keep.push([a, b]);
    a = (a + 3) & 1023;
    keep.push(new Array(8).fill(a));
    b = (b + a) | 0;
    if (keep.length > 64) keep.splice(0, 32);
    return a ^ b;
  };
  return { step, get: () => [a, b, keep.length] };
}
const cs = [make(1), make(7), make(100)];
let acc = 0;
for (let i = 0; i < 30000; i++) {
  for (const c of cs) acc = (acc + c.step()) | 0;
  if (i % 500 === 0) {
    const junk: string[] = [];
    for (let j = 0; j < 200; j++) junk.push("x" + j);
    acc = (acc + junk.length) | 0;
  }
}
console.log(acc, cs.map((c) => c.get().join(":")).join(" "));
