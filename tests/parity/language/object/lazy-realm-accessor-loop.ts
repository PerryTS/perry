// Accessor globals read by name in a loop, before anything holds the global
// object: each read calls the slot's getter on the realm's core, and every
// read answers the same object. Also `typeof` and bare reads inside functions.
let same = 0;
let first: any = performance;
const nav0 = navigator;
const cr0 = crypto;
for (let i = 0; i < 1000; i++) {
  if (performance === first) same++;
  if (navigator === nav0) same++;
  if (crypto === cr0) same++;
}
console.log(same);
console.log(typeof performance, typeof navigator, typeof crypto);
console.log(typeof performance.now(), performance.now() >= 0);
console.log(typeof crypto.getRandomValues, typeof crypto.subtle);
console.log(typeof navigator.hardwareConcurrency);

function readPerf(): any {
  return performance;
}
function typeofNav(): string {
  return typeof navigator;
}
function nowPositive(): boolean {
  return performance.now() > 0;
}
console.log(readPerf() === first, typeofNav(), nowPositive());
let n = 0;
for (let i = 0; i < 500; i++) if (typeof crypto === "object" && readPerf() === first) n++;
console.log(n);
