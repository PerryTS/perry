// An indirect eval runs a runtime source of any length: strings of up to five
// ASCII bytes are stored inline, not on the heap.
const indirect: any = eval;
const local = "hidden";
for (const source of ["1+1", "'q'", "[1]", " 7", "this", "3 * 14", "typeof local"]) {
  const value: any = (0, eval)(source);
  console.log(JSON.stringify(source), typeof value, value === globalThis ? "global" : String(value));
}
const short = process.argv[2] || "2*4";
console.log(indirect(short), globalThis.eval(short), indirect.call(null, short));
console.log(indirect(5), indirect(true), indirect(""), local);
export {};
