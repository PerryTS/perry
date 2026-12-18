// #17148: `Uint8Array.from(source, mapFn)` reads an iterable source fully before the first callback.
const b = [1, 2];
console.log(Uint8Array.from(b, (x, i) => { if (i === 0) b[1] = 9; return x; }).join(","));
const grow = [1, 2];
console.log(Uint8Array.from(grow, (x) => { grow.push(7); return x * 2; }).join(","));
const t = { k: 3 };
console.log(Uint8Array.from([1, 2], function (this: any, x) { return x + this.k; }, t).join(","));
console.log(Uint8Array.from({ length: 2, 0: 5, 1: 6 } as any, (x: number, i) => x + i).join(","));
console.log(Uint8Array.from(new Set([300, 4]), (x) => x).join(","));
