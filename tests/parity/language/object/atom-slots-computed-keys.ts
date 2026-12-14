// SEEDLINK S1: the first agent's atom table starts in the driver's slot image
// and takes run-time atoms there; far more computed keys than the image was
// sized for move it to the heap. Every key keeps one identity throughout:
// program literals ("length", "name"), computed spellings of them, and fresh
// computed names, across garbage that lets collections run.
const N = 20000;
const o: Record<string, number> = {};
for (let i = 0; i < N; i++) {
    o["ck_" + i] = i;
    if (i % 1000 === 0) {
        const junk: number[][] = [];
        for (let j = 0; j < 200; j++) junk.push(new Array(64).fill(j));
    }
}
let sum = 0;
for (let i = 0; i < N; i += 7) sum += o["ck_" + i];
const keys = Object.keys(o);
console.log("keys", keys.length, keys[0], keys[N - 1], "sum", sum);
const lit = { length: 1, name: "n", constructorish: 2 };
const dyn: Record<string, unknown> = {};
for (const k of ["len" + "gth", "na" + "me", "constructor" + "ish"]) dyn[k] = (lit as any)[k];
console.log(JSON.stringify(dyn), Object.keys(dyn).join(","));
for (let i = 0; i < N; i += 2) delete o["ck_" + i];
console.log("after delete", Object.keys(o).length, o["ck_1"], o["ck_2"], "ck_19999" in o);
const again: Record<string, number> = {};
for (let i = N - 1; i >= 0; i -= 3) again["ck_" + i] = -i;
console.log("again", Object.keys(again).length, again["ck_19999"], again["ck_1"]);
