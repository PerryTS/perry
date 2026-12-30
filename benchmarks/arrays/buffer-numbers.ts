// sizes: 100 600
// operation: one number written to a Buffer and read back, 2000 per unit
const N = Number(process.argv[2] ?? 1);
const b = Buffer.alloc(16000);
let sum = 0;
for (let r = 0; r < N; r++) {
  for (let i = 0; i < 1000; i++) { b.writeUInt32BE(i * r, i * 16); b.writeDoubleLE(i / 3, i * 16 + 8); }
  for (let i = 0; i < 1000; i++) sum += b.readUInt32BE(i * 16) + b.readDoubleLE(i * 16 + 8);
}
console.log(sum);
