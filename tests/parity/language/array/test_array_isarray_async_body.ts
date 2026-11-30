// Array.isArray inside an async function body answers as it does in a synchronous one.
class M extends Array {}
function sync(values: any[], ...rest: any[]): string {
  return [values.map((v) => Array.isArray(v)).join(), Array.isArray(rest), Array.isArray(values[0])].join(" ");
}
async function inAsync(values: any[], ...rest: any[]): Promise<string> {
  const out: boolean[] = [];
  for (const v of values) out.push(Array.isArray(v));
  return [out.join(), Array.isArray(rest), Array.isArray(await Promise.resolve(values[0]))].join(" ");
}
async function direct(o: any): Promise<void> {
  await 0;
  console.log(Array.isArray([1]));
  const r = Array.isArray({});
  console.log(r, typeof r, Array.isArray(o) === true, !Array.isArray(o));
  console.log(Array.isArray(undefined), Array.isArray(null), Array.isArray("ab"), Array.isArray(1));
  if (Array.isArray(o)) console.log("array"); else console.log("not an array");
}
const samples: any[] = [
  [], [1, 2], new Array(3), new M(), new Uint8Array(2), new Float64Array(1), new ArrayBuffer(1),
  { length: 0 }, "ab", 1, true, null, undefined, () => 1, new Map(),
];
const expected = sync(samples, 1);
console.log(expected);
inAsync(samples, 1).then(async (v) => {
  console.log(v, v === expected);
  await direct([1]);
  await direct({ length: 1 });
});
