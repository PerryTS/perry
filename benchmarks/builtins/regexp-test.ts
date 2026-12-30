// sizes: 300 2400
// operation: one RegExp.test of an e-mail address, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const re = /^[a-z0-9._%+-]+@[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z]{2,}$/i;
const values = Array.from({ length: 1000 }, (_, i) => (i % 4 ? `user.${i}@mail.example.com` : `user ${i} at example`));
let sum = 0;
for (let r = 0; r < N; r++) for (const v of values) if (re.test(v)) sum++;
console.log(sum);
