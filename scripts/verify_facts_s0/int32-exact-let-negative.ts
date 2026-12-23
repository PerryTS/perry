// `d` is the exact integer sum `i + 3000000000`, computed in i64, in a
// function body. Under PERRY_FACTS_SABOTAGE=range the facts claim it an
// int32: the slot would keep the sum's low 32 bits. The witness of the value
// that enters the slot must report it.
function f(n: number): number {
  let t = 0;
  for (let i = 0; i < n; i++) {
    const d = i + 3000000000;
    if (d === 7) t = 1;
    t = t * 2 + d * 0.5;
  }
  return t;
}
console.log(f(process.argv.length > 100 ? 5 : 4));
