// Numbers and strings only: links no object support.
function collatz(n: number): number {
  let steps = 0;
  while (n !== 1) { n = n % 2 === 0 ? n / 2 : 3 * n + 1; steps++; }
  return steps;
}
const words = "the quick brown fox";
let vowels = 0;
for (let i = 0; i < words.length; i++) {
  const c = words[i];
  if (c === "a" || c === "e" || c === "i" || c === "o" || c === "u") vowels++;
}
let row = "";
for (let i = 1; i <= 3; i++) row += String(i ** 2).padStart(3) + "|";
console.log(collatz(27), vowels, row, (255).toString(16), (2 / 3).toFixed(2));
console.log(`${words.slice(4, 9).toUpperCase()} ${words.indexOf("fox")} ${parseInt("42px") + 1}`);
