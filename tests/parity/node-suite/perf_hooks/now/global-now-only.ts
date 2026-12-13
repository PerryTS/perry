// The global performance.now() with no other use of performance: the program
// needs only the clock, and the readings still behave like Node's.
const a = performance.now();
let spin = 0;
for (let i = 0; i < 100000; i++) spin += i;
const b = performance.now();
console.log("type:", typeof a, typeof b);
console.log("non-negative:", a >= 0);
console.log("monotonic:", b >= a);
console.log("process relative:", b < 60 * 60 * 1000);
const clock = () => performance.now() - a;
console.log("closure:", clock() >= 0, spin > 0);
