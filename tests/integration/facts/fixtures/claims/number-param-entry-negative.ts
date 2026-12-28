// A parameter the body writes is a Number binding only while every argument
// is a Number. One call of `walk` passes a String. Under
// PERRY_FACTS_SABOTAGE=numinput the facts claim every binding that may hold a
// Number: the witness at the entry must report the String.
const starts: any[] = [1, 2.5, "7", 4];
function walk(pos: any, stop: number): any {
  while (pos < stop) pos++;
  pos = pos + 1;
  return pos;
}
let out = "";
for (let i = 0; i < starts.length; i++) out += walk(starts[i], 6) + " ";
console.log(out);
