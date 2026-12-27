// The conversion of an operand of `s = s + a + b` allocates in a loop. A
// collection there moves the string on the left and the operands that are
// converted already.
const count = Number("40");
let kept: any[] = [];
const allocates = (name: string): any => ({
  valueOf() {
    kept = [];
    for (let i = 0; i < count; i++) kept.push({ i, text: name + i });
    return `${name}-value-${kept.length}`;
  },
});

// No operand can observe the conversion of the one before it.
function locals(a: any, b: any, rounds: number): string {
  let s = "a string on the heap";
  for (let i = 0; i < rounds; i++) s = s + a + b;
  return s;
}

// `last` is a module binding, which the conversions could write.
let last: any = "|";
function observed(a: any, b: any, rounds: number): string {
  let s = "a string on the heap";
  for (let i = 0; i < rounds; i++) s = s + a + b + last;
  return s;
}

// A heap string that no variable holds is in front of the operand that is
// converted.
const names = Array.from({ length: 30 }, (_, i) => `a name on the heap ${i}`);
function behindText(a: any, rounds: number): string {
  let s = "a string on the heap";
  for (let i = 0; i < rounds; i++) s = s + names[i].slice(1) + a + last;
  return s;
}
const behind = names.map((name) => `${name.slice(1)}first-value-40|`).join("");

const pair = "first-value-40second-value-40";
let wrong = 0;
for (let i = 0; i < 20; i++) {
  const a = allocates("first");
  const b = allocates("second");
  if (locals(a, b, 30) !== "a string on the heap" + pair.repeat(30)) wrong++;
  if (behindText(a, 30) !== "a string on the heap" + behind) wrong++;
  if (observed(a, b, 30) !== "a string on the heap" + (pair + "|").repeat(30)) wrong++;
}
console.log("wrong strings", wrong);
