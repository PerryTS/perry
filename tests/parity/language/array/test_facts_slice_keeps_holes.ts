// `slice` skips an absent index (ECMA-262 23.1.3.28 step 15.c), so its result
// has the receiver's holes: the whole-program facts must not call it dense.
function count(xs: any[]): string {
  let holes = 0;
  let sum = 0;
  for (const v of xs) {
    if (v === undefined) holes++;
    else sum += v;
  }
  return holes + "/" + sum + "/" + xs.length;
}
const a: number[] = new Array(3);
a[0] = 1;
a[2] = 3;
let direct = 0;
for (const v of a.slice()) if (v === undefined) direct++;
let twice = 0;
for (const v of a.slice().slice()) if (v === undefined) twice++;
let mapped = 0;
for (const v of a.map((x) => x + 1).slice()) if (v === undefined) mapped++;
console.log(direct, twice, mapped, 1 in a.slice(), count(a.slice()));

function copy(xs: number[]): number[] {
  return xs.slice();
}
let total = 0;
for (const v of copy([1, 2, 3])) total += v;
let shared = 0;
for (const v of copy(a)) if (v === undefined) shared++;
console.log(total, shared);

const removed: any[] = [1, 2, 3];
delete removed[1];
console.log(count(removed.slice()));
const dense = [1, 2, 3];
dense.push(4);
console.log(count(dense.slice()));
