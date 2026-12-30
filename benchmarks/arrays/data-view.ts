// sizes: 500 5000
// operation: one number written to a DataView and read back, 2000 per unit
const N = Number(process.argv[2] ?? 1);
const view = new DataView(new ArrayBuffer(16000));
let sum = 0;
for (let r = 0; r < N; r++) {
  for (let i = 0; i < 1000; i++) { view.setUint32(i * 16, i * r, true); view.setFloat64(i * 16 + 8, i / 3); }
  for (let i = 0; i < 1000; i++) sum += view.getUint32(i * 16, true) + view.getFloat64(i * 16 + 8);
}
console.log(sum);
