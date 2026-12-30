// sizes: 1000 6000
// operation: one text made from a template, 1000 per unit
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) sum += `<li id="${i}" class="row-${r}">item ${i * 2}</li>`.length;
console.log(sum);
