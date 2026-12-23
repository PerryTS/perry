// A direct eval runs a runtime source of any length: strings of up to five
// ASCII bytes are stored inline, not on the heap.
function run(source: string) {
  const y = 7;
  return eval(source);
}
for (const source of ["y", "y;", "[y]", "1+1", "'q'", "y + 1", " y", "(y+1)", "y + y + y", ""]) {
  const value: any = run(source);
  console.log(JSON.stringify(source), typeof value, String(value));
}
function receiver(this: any, source: string) {
  return eval(source) === this;
}
console.log(receiver.call({ value: 1 }, process.argv[2] || "this"));
console.log(eval(5 as any), eval(true as any));
