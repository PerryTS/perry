// sizes: 1000 8000
// operation: 1000 words made unique with a Set
const N = Number(process.argv[2] ?? 1);
const words: string[] = [];
for (let i = 0; i < 1000; i++) words.push("w" + ((i * 31) % 300));
let sum = 0;
for (let r = 0; r < N; r++) sum += [...new Set(words)].length;
console.log(sum);
