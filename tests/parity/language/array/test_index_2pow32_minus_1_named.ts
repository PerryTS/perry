// 2**32 - 1 is not an array index (ECMA-262 6.1.7: index < 2**32 - 1): a store
// under it makes a named own property and leaves `length` alone.
const n = 7;
const a: number[] = [1, 2];
a[2 ** 32 - 1] = n;
console.log(a.length, a[4294967295], Object.keys(a).join(","));
const b: any[] = [];
let k = 2 ** 32 - 1;
b[k] = n;
b[k] += 1;
b[k + 1] = 9;
console.log(b.length, b[k], Object.keys(b).join(","));
function put(arr: number[], i: number, v: number): number { arr[i] = v; return arr.length; }
console.log(put([0], 4294967295, 1), put([0], 4294967294, 1));
const c: string[] = ["x"];
c["4294967295" as any] = "s";
console.log(c.length, c[4294967295]);
