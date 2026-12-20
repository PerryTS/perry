// Number cells updated while the collector runs and moves objects.
function make(seed: number) {
  let a = seed, b = seed * 2;
  const keep: number[][] = [];
  const step = () => {
    a++;
    b -= 0.5;
    keep.push([a, b, a * b]);
    if (keep.length > 64) keep.shift();
    return a + b;
  };
  return { step, get: () => [a, b, keep.length] };
}
const cs = [make(1), make(7), make(100)];
let acc = 0;
for (let i = 0; i < 20000; i++) {
  for (const c of cs) acc += c.step();
  if (i % 1000 === 0) { const junk = new Array(1000).fill(i); acc += junk.length * 0; }
}
console.log(acc, cs.map(c => c.get().join(":")).join(" "));
