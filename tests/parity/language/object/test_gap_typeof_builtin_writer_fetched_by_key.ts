// `Object.defineProperty` is read under a run-time key and called later, on
// a constructor that is reached without its name.
const key: string = process.argv[7] ?? "defineProperty";
const C: any = (0 as any)[process.argv[8] ?? "constructor"];
function pick(o: any, k: string) {
  return o[k];
}
const f: any = pick(Object, key);
f(C, "isInteger", { value: 5, configurable: true, writable: true });
console.log(typeof Number.isInteger);
