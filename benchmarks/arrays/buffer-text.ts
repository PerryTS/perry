// sizes: 1000 8000
// operation: 100 texts joined in a Buffer, to base64 and back
const N = Number(process.argv[2] ?? 1);
const parts: string[] = [];
for (let i = 0; i < 100; i++) parts.push("chunk number " + i + " with some text;");
let sum = 0;
for (let r = 0; r < N; r++) {
  const b = Buffer.concat(parts.map((x) => Buffer.from(x)));
  const e = b.toString("base64");
  sum += e.length + Buffer.from(e, "base64").toString("utf8").length + b.subarray(10, 200).toString("hex").length;
}
console.log(sum);
