// `k in o` in a function called once: the branch the test selects runs, and
// what it writes is the function's result. The compiler used to treat the
// branch as never taken there and printed 0 for `s += 0.5`.
function frac(a: any): number {
  let s = 0;
  if (0 in a) s += 0.5;
  return s;
}
console.log(frac([1]));

function named(a: any): number {
  let s = 0;
  if ("0" in a) s += 5;
  return s;
}
console.log(named([7]));

function digest(a: any): string {
  let sum = 0;
  let holes = 0;
  for (let i = 0; i < a.length; i++) {
    if (i in a) sum += a[i];
    else holes++;
  }
  return "sum=" + sum + " holes=" + holes;
}
const arr: any[] = new Array(4);
arr[0] = 1.25;
arr[2] = 7;
console.log(digest(arr));

function onObject(o: any, k: string): number {
  let n = 0;
  if (k in o) n = n + 2.5;
  return n;
}
console.log(onObject({ x: 1 }, "x"));
