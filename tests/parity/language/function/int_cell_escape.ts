// R-INT-CELL: closures over int cells escape into an array and run later
// through `arr[i]()`; every closure shares its cell.
const fns: (() => number)[] = [];
for (let i = 0; i < 8; i++) {
  let c = i;
  fns.push(() => {
    c = (c * 5 + 1) & 4095;
    return c;
  });
  fns.push(() => c);
}
let acc = 0;
for (let r = 0; r < 1000; r++) {
  for (let j = 0; j < fns.length; j++) acc = (acc * 31 + fns[j]()) | 0;
}
console.log(acc, fns.map((f) => f()).join(","));
