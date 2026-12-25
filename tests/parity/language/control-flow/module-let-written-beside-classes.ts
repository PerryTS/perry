// A function writes a module variable, in a module that also has a class and
// functions that make objects: the top-level code sees the new value and type.
class Box {
  v = 1;
  add(n: number): number {
    this.v += n;
    return this.v;
  }
}
new Box().add(2);
type P = { x: number; y: number };
function made(n: number): P {
  const q: any = { x: n, y: 3.5 };
  return q;
}
made(1);

let word = 1;
function setWord(x: any): void {
  for (let i = 0; i < 1; i++) word = x;
}
setWord("text");
console.log(word + 1, typeof word);
setWord("7");
console.log(word + 1, word > 5);

let big: any = 1;
function setBig(x: any): void {
  for (let i = 0; i < 1; i++) big = x;
}
setBig(5n);
console.log(String(big * big), typeof big);

let step = 1;
function setStep(x: any): void {
  for (let i = 0; i < 1; i++) step = x;
}
let all: any = 0;
for (let i = 0; i < 4; i++) {
  all = all + step;
  if (i === 1) setStep("t");
}
console.log(all);

let label: any = 1;
function setLabel(n: number): void {
  for (let i = 0; i < 1; i++) label = "label " + n + " of many";
}
let point: any = 2;
function setPoint(n: number): void {
  for (let i = 0; i < 1; i++) point = made(n);
}
setLabel(process.argv.length > 0 ? 7 : 8);
setPoint(9);
let kept: unknown[] = [];
for (let i = 0; i < 300_000; i++) {
  kept.push({ i, text: "x" + i });
  if (kept.length > 1000) kept = [];
}
console.log(label + "!", point.x + 1, JSON.stringify(point));
