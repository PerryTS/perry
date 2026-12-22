// An integer subtraction reduction over a typed array. LoopUnroll splits it
// into parallel accumulators; LLVM 22 recombined them with the wrong sign
// (n = 64 printed -32 instead of -2080). Fixed in LLVM 23 (llvm/llvm-project#210957).
const u = new Uint32Array(64);
for (let i = 0; i < 64; i++) u[i] = i + 1;

function subSum(n: number): number {
    let s = 0;
    for (let i = 0; i < n; i++) s = (s - u[i & 63]) | 0;
    return s;
}

function addSum(n: number): number {
    let s = 0;
    for (let i = 0; i < n; i++) s = (s + u[i & 63]) | 0;
    return s;
}

// A closure in the module, as in the program that found it.
let calls = 0;
const bump = () => ++calls;
for (const n of [1, 7, 63, 64, 65, 127, 128, 1000, 4096, 100003]) {
    bump();
    console.log(n, subSum(n), addSum(n));
}
console.log("calls", calls);
