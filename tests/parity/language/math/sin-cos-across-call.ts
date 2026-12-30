// The sine and the cosine of one operand, with a call between them: the sine
// is kept across the call.
const x = Number(process.argv[2] ?? "0.5");
const seen = new Map<any, any>();
const o: any = {};
console.log(Math.sin(x) + (console.log("between"), Math.cos(x)));
console.log(Math.cos(x) - (o.made = [String(x)], Math.sin(x)), o);
console.log(Math.max(Math.sin(x), (seen.set(x, "x"), Math.cos(x))), seen.size);
console.log(Math.fround(Math.sin(x)) + (console.log("f32"), Math.fround(Math.cos(x))));
console.log(Math.tan(x) + Math.sin(x) + (console.log("tan"), Math.cos(x)) + Math.tan(x));
function both(v: number): any {
  const kept: any = Math.sin(v);
  seen.set(v, kept);
  return [kept, Math.cos(v), Math.sin(v) * (seen.set(kept, v), Math.cos(v))];
}
let sum = 0;
for (let i = 0; i < 50; i++) sum += both(x + i / 10)[2];
console.log(both(x), sum.toFixed(9), seen.size);
try {
  console.log(Math.sin(x) + (JSON.parse(process.argv[3] ?? "{"), Math.cos(x)));
} catch (e) {
  console.log((e as Error).constructor.name, Math.cos(x));
}
