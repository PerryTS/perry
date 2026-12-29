// `join(separator)` runs ToString(separator), so a Symbol separator is a
// TypeError on every typed array, the Uint8Array and Buffer path included,
// also when the array is empty (test262 TypedArray/prototype/join/
// return-abrupt-from-separator-symbol).
const views: any[] = [
  new Uint8Array(2),
  new Uint8Array(0),
  new Int16Array(2),
  new Float64Array(0),
  Buffer.from([1, 2]),
];
for (const view of views) {
  try {
    console.log("joined", view.join(Symbol("s") as any));
  } catch (e) {
    console.log(view.constructor.name, view.length, (e as Error).constructor.name);
  }
}
console.log(new Uint8Array([1, 2]).join("-"), Buffer.from([3, 4]).join());
// One call site that sees several kinds of receiver.
for (const view of views) {
  for (const separator of ["-", Symbol("s"), undefined] as any[]) {
    try {
      console.log(view.join(separator));
    } catch (e) {
      console.log((e as Error).name, (e as Error).message);
    }
  }
}
