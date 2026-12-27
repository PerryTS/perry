// An object marked Symbol.isConcatSpreadable is spread, whatever object it is.
const bytes: any = new Uint8Array([7, 8]);
const words: any = new Float64Array([1.5, 2.5]);
const buffer: any = Buffer.from([9, 10]);
const fn: any = function (a: number, b: number) { return a + b };
const map: any = new Map([[1, 2]]);
const date: any = new Date(0);
const like: any = { length: 2, 0: "a", 1: "b" };
const list: any = [1, 2];
const row = (v: any) => [([] as any[]).concat(v).length, ([0] as any[]).concat(v, 3).length].join();
const all: [string, any][] = [["bytes", bytes], ["words", words], ["buffer", buffer], ["function", fn], ["map", map], ["date", date], ["like", like], ["list", list]];
for (const [name, v] of all) console.log("unmarked", name, row(v));
for (const [name, v] of all) { v[Symbol.isConcatSpreadable] = true; console.log("marked", name, row(v)); }
console.log(([0] as any[]).concat(bytes, words, like, 3).join());
for (const [name, v] of all) { v[Symbol.isConcatSpreadable] = false; console.log("refused", name, row(v)); }
